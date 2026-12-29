//! The whole window, driven through `egui::Context::run_ui` with key events and no window.
//! Folders are temporary, with empty `.NEF` files, and photos are small synthetic ones.

mod common;

use eframe::egui::{self, Event, Key, Modifiers, PointerButton, Pos2, RawInput, Rect, Shape, Vec2};
use eframe::wgpu;
use gallra::app::{App, Exporter};
use gallra::cull::Place;
use gallra::decode::{RawPhoto, Shot};
use gallra::ratings;

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::thread;
use std::time::{Duration, Instant, SystemTime};

const XYZ_TO_SRGB: [[f32; 3]; 3] = [
    [3.2404542, -1.5371385, -0.4985314],
    [-0.969266, 1.8760108, 0.041556],
    [0.0556434, -0.2040259, 1.0572252],
];

fn synthetic() -> RawPhoto {
    RawPhoto {
        width: 4,
        height: 4,
        cfa: vec![1000; 16],
        black: [0.0; 4],
        white: 65535.0,
        wb: [1.0; 3],
        xyz_to_cam: XYZ_TO_SRGB,
        baseline_ev: 0.0,
        orientation: 1,
        shot: Default::default(),
    }
}

/// Every file the app opened, so that a test can count the reads of one photo. A file that
/// starts with `BAD` cannot be read.
static OPENED: Mutex<Vec<PathBuf>> = Mutex::new(Vec::new());

/// A photo that `open` does not return from while it is set, so a test can see the time it is
/// still loading.
static HELD: Mutex<Option<PathBuf>> = Mutex::new(None);

fn open(path: &Path) -> anyhow::Result<RawPhoto> {
    OPENED.lock().unwrap().push(path.to_path_buf());
    if fs::read(path)?.starts_with(b"BAD") {
        anyhow::bail!("not a NEF");
    }
    let until = Instant::now() + Duration::from_secs(30);
    while HELD.lock().unwrap().as_deref() == Some(path) && Instant::now() < until {
        thread::sleep(Duration::from_millis(5));
    }
    // ISO is 100 more than the number in the name, so each photo's line tells it apart.
    let number = path
        .file_stem()
        .and_then(|s| s.to_str())
        .and_then(|s| s.strip_prefix("DSC_"))
        .and_then(|n| n.parse::<u32>().ok());
    let shot = Shot {
        iso: number.map(|n| n + 100),
        ..Shot::default()
    };
    Ok(RawPhoto {
        shot,
        ..synthetic()
    })
}

fn opened(path: &Path) -> usize {
    OPENED
        .lock()
        .unwrap()
        .iter()
        .filter(|p| p.as_path() == path)
        .count()
}

/// A folder with `n` empty NEFs, `DSC_0000.NEF` and so on.
fn folder(n: usize) -> tempfile::TempDir {
    // Under the target folder: the tree skips hidden folders, and the system's temporary
    // folder is not one it shows on every system.
    let root = tempfile::Builder::new()
        .prefix("app-test-")
        .tempdir_in(env!("CARGO_TARGET_TMPDIR"))
        .unwrap();
    for i in 0..n {
        fs::write(root.path().join(nef(i)), b"").unwrap();
    }
    root
}

fn nef(i: usize) -> String {
    format!("DSC_{i:04}.NEF")
}

fn xmp(dir: &Path, i: usize) -> PathBuf {
    dir.join(format!("DSC_{i:04}.xmp"))
}

/// The number of files directly in `dir` with `extension`, case ignored.
fn count(dir: &Path, extension: &str) -> usize {
    fs::read_dir(dir)
        .map(|entries| {
            entries
                .flatten()
                .filter(|e| {
                    e.path()
                        .extension()
                        .is_some_and(|x| x.eq_ignore_ascii_case(extension))
                })
                .count()
        })
        .unwrap_or(0)
}

/// One text drawn in the last frame, and where its centre is.
struct Drawn {
    text: String,
    centre: Pos2,
}

struct Harness {
    ctx: egui::Context,
    app: App,
    time: f64,
    texts: Vec<Drawn>,
}

impl Harness {
    fn new(start: Option<&Path>) -> Self {
        Self::with_place(start, Place::default())
    }

    /// The app opened at `start`, at `place` in that folder.
    fn with_place(start: Option<&Path>, place: Place) -> Self {
        Self::with_exporter(start, place, None)
    }

    fn with_exporter(start: Option<&Path>, place: Place, exporter: Option<Exporter>) -> Self {
        let ctx = egui::Context::default();
        let app = App::new(
            common::render_state(wgpu::TextureFormat::Rgba8Unorm),
            &ctx,
            open,
            start.map(Path::to_path_buf),
            place,
            exporter,
        );
        Self {
            ctx,
            app,
            time: 0.0,
            texts: Vec::new(),
        }
    }

    /// Runs one frame with `events`, and keeps the texts it drew.
    fn frame(&mut self, events: Vec<Event>) {
        self.time += 0.01;
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1280.0, 800.0))),
            time: Some(self.time),
            events,
            ..Default::default()
        };
        let app = &mut self.app;
        let mut output = self.ctx.run_ui(input, |ui| app.show(ui));
        // No backend here, so the texture uploads are dropped on purpose.
        output.textures_delta.clear();
        self.texts = output
            .shapes
            .iter()
            .filter_map(|clipped| match &clipped.shape {
                Shape::Text(text) => Some(Drawn {
                    text: text.galley.text().to_string(),
                    centre: text.pos + text.galley.size() / 2.0,
                }),
                _ => None,
            })
            .collect();
    }

    /// Frames until `done` holds, or fails after 30 seconds. A time limit, not a frame count, so
    /// that a slow machine with slow frames still gets there.
    fn wait_until(&mut self, what: &str, done: impl Fn(&App) -> bool) {
        let until = Instant::now() + Duration::from_secs(30);
        while Instant::now() < until {
            self.frame(Vec::new());
            if done(&self.app) {
                return;
            }
            thread::sleep(Duration::from_millis(5));
        }
        panic!("timed out after 30 seconds waiting for {what}");
    }

    /// Frames for a while, so that background work has time to finish.
    fn settle(&mut self) {
        for _ in 0..400 {
            self.frame(Vec::new());
            thread::sleep(Duration::from_millis(5));
        }
    }

    /// One key press, with `modifiers`, as the first event of a frame.
    /// A press and then the release, so that egui does not take the next press for a repeat.
    fn press(&mut self, key: Key, modifiers: Modifiers) {
        self.frame(vec![key_event(key, false, modifiers)]);
        self.frame(vec![Event::Key {
            key,
            physical_key: None,
            pressed: false,
            repeat: false,
            modifiers,
        }]);
    }

    /// Presses the mouse on the text `what`, released in the next frame.
    fn click(&mut self, what: &str) {
        let at = self
            .texts
            .iter()
            .find(|t| t.text == what)
            .unwrap_or_else(|| panic!("{what:?} is not drawn"))
            .centre;
        let button = |pressed| Event::PointerButton {
            pos: at,
            button: PointerButton::Primary,
            pressed,
            modifiers: NONE,
        };
        self.frame(vec![Event::PointerMoved(at)]);
        self.frame(vec![button(true)]);
        self.frame(vec![button(false)]);
    }

    /// Clicks a folder row once its place stops changing. The tree may draw a row for a frame at
    /// its place before it scrolls to the open folder, so a click on the first frame it shows
    /// can miss.
    fn click_folder_row(&mut self, what: &str) {
        let until = Instant::now() + Duration::from_secs(30);
        let mut last = None;
        loop {
            self.frame(Vec::new());
            let at = self.texts.iter().find(|t| t.text == what).map(|t| t.centre);
            if at.is_some() && at == last {
                break;
            }
            last = at;
            assert!(
                Instant::now() < until,
                "timed out after 30 seconds waiting for {what:?} to stop moving"
            );
            thread::sleep(Duration::from_millis(5));
        }
        self.click(what);
    }

    fn drawn(&self, what: &str) -> bool {
        self.texts.iter().any(|t| t.text.contains(what))
    }

    fn culler(&self) -> &gallra::cull::Culler {
        self.app.culler().expect("the folder is open")
    }

    /// The file name of the current photo.
    fn current(&self) -> String {
        let path = self
            .culler()
            .current()
            .expect("a photo is current")
            .path
            .clone();
        path.file_name().unwrap().to_string_lossy().into_owned()
    }

    /// Opens the folder at `dir`, and waits until its photos are listed.
    fn open(dir: &Path) -> Self {
        let mut h = Self::new(Some(dir));
        h.wait_until("the folder to open", |a| a.culler().is_some());
        h
    }
}

fn key_event(key: Key, repeat: bool, modifiers: Modifiers) -> Event {
    Event::Key {
        key,
        physical_key: None,
        pressed: true,
        repeat,
        modifiers,
    }
}

const NONE: Modifiers = Modifiers::NONE;

#[test]
fn one_then_next_then_one_rates_two_photos_and_selects_the_fourth() {
    let dir = folder(5);
    let mut h = Harness::open(dir.path());
    h.press(Key::Num1, NONE);
    h.press(Key::ArrowRight, NONE);
    h.press(Key::Num1, NONE);

    let photos = h.culler().photos();
    assert_eq!(photos[0].stars, 1);
    assert_eq!(photos[2].stars, 1);
    assert_eq!(h.current(), nef(3));
    assert_eq!(ratings::read_rating(&dir.path().join(nef(0))).unwrap(), 1);
    assert_eq!(ratings::read_rating(&dir.path().join(nef(2))).unwrap(), 1);
}

#[test]
fn holding_a_number_key_rates_only_one_photo() {
    let dir = folder(5);
    let mut h = Harness::open(dir.path());
    // The key goes down, repeats while it is held, and comes up.
    h.frame(vec![key_event(Key::Num1, false, NONE)]);
    for _ in 0..5 {
        h.frame(vec![key_event(Key::Num1, true, NONE)]);
    }
    h.frame(vec![Event::Key {
        key: Key::Num1,
        physical_key: None,
        pressed: false,
        repeat: false,
        modifiers: NONE,
    }]);
    assert_eq!(h.culler().count(1), 1, "only the first press rates");
    assert_eq!(h.current(), nef(1));
}

#[test]
fn zero_on_the_third_of_ten_in_the_star_filter_leaves_nine_and_selects_the_old_fourth() {
    let dir = folder(10);
    let mut h = Harness::open(dir.path());
    for _ in 0..10 {
        h.press(Key::Num1, NONE);
    }
    h.press(Key::Enter, NONE);
    assert_eq!(h.culler().min_stars(), 1);
    h.press(Key::ArrowRight, NONE);
    h.press(Key::ArrowRight, NONE);
    assert_eq!(h.current(), nef(2));

    h.press(Key::Num0, NONE);
    assert_eq!(h.culler().showing().len(), 9);
    assert_eq!(h.current(), nef(3));
}

#[test]
fn rating_the_last_photo_keeps_it_on_screen_and_enter_shows_only_the_starred() {
    let dir = folder(10);
    let mut h = Harness::open(dir.path());
    // Every third photo is passed over, so seven of the ten have a star.
    for i in 0..10 {
        if i % 3 == 1 {
            h.press(Key::ArrowRight, NONE);
        } else {
            h.press(Key::Num1, NONE);
        }
    }
    assert!(h.culler().pass_ended());
    assert_eq!(h.current(), nef(9), "the last photo stays on screen");
    assert_eq!(
        gallra::overlay::question_text(h.culler()),
        "That was the last photo. 7 of them have ★."
    );
    assert!(h.drawn("Go through the 7"));

    h.press(Key::Enter, NONE);
    assert_eq!(h.culler().min_stars(), 1);
    assert_eq!(h.culler().showing().len(), 7);
    assert!(h.culler().showing().iter().all(|p| p.stars >= 1));
    assert!(!h.drawn("That was the last photo"));
}

#[test]
fn ctrl_z_after_a_rating_restores_the_stars_the_photo_and_the_file() {
    let dir = folder(5);
    let mut h = Harness::open(dir.path());
    h.press(Key::ArrowRight, NONE);
    h.press(Key::Num2, NONE);
    assert_eq!(h.current(), nef(2));

    h.frame(vec![key_event(Key::Z, false, Modifiers::COMMAND)]);
    assert_eq!(h.current(), nef(1));
    assert_eq!(h.culler().photos()[1].stars, 0);
    assert_eq!(ratings::read_rating(&dir.path().join(nef(1))).unwrap(), 0);
}

#[test]
fn zoom_stays_on_for_the_next_photo() {
    let dir = folder(3);
    let mut h = Harness::open(dir.path());
    h.press(Key::Z, NONE);
    assert!(h.app.zoomed());
    h.press(Key::ArrowRight, NONE);
    assert!(h.app.zoomed(), "zoom stays on when the photo changes");
    assert_eq!(h.current(), nef(1));
}

#[test]
fn monochrome_stays_on_for_the_next_photo_and_folder_until_b_again() {
    let root = tempfile::Builder::new()
        .prefix("app-test-")
        .tempdir_in(env!("CARGO_TARGET_TMPDIR"))
        .unwrap();
    let [alpha, beta] = ["alpha", "beta"].map(|name| root.path().join(name));
    for dir in [&alpha, &beta] {
        fs::create_dir(dir).unwrap();
        for i in 0..2 {
            fs::write(dir.join(nef(i)), b"").unwrap();
        }
    }
    let mut h = Harness::open(&alpha);
    assert!(!h.app.mono());
    h.press(Key::B, NONE);
    assert!(h.app.mono());
    h.press(Key::ArrowRight, NONE);
    assert_eq!(h.current(), nef(1));
    assert!(h.app.mono(), "stays on when the photo changes");
    h.press(Key::F, NONE);
    h.wait_for_text("beta");
    h.click_folder_row("beta");
    h.wait_until("beta to open", |a| {
        a.folder() == Some(beta.as_path()) && a.culler().is_some()
    });
    assert!(h.app.mono(), "stays on in another folder");
    h.press(Key::B, NONE);
    assert!(!h.app.mono());
}

#[test]
fn moving_four_two_star_photos_moves_eight_files_and_undo_puts_them_back() {
    let dir = folder(10);
    let root = dir.path();
    let mut h = Harness::open(root);
    for _ in 0..4 {
        h.press(Key::Num2, NONE);
    }
    h.press(Key::M, NONE);
    h.press(Key::Enter, NONE);
    let picks = root.join("Picks");
    h.wait_until("the move to finish", |a| {
        a.culler().is_some_and(|c| c.photos().len() == 6)
    });
    assert_eq!(count(&picks, "NEF"), 4);
    assert_eq!(count(&picks, "xmp"), 4);
    assert_eq!(count(root, "NEF"), 6, "the other photos stay");
    assert_eq!(count(root, "xmp"), 0);

    h.frame(vec![key_event(Key::Z, false, Modifiers::COMMAND)]);
    h.wait_until("the undo to finish", |a| {
        a.culler().is_some_and(|c| c.photos().len() == 10)
    });
    assert_eq!(count(root, "NEF"), 10);
    assert_eq!(count(root, "xmp"), 4);
    assert!(!picks.exists(), "undo removes the subfolder it created");
}

#[test]
fn a_clashing_name_in_picks_moves_nothing() {
    let dir = folder(10);
    let root = dir.path();
    let picks = root.join("Picks");
    fs::create_dir(&picks).unwrap();
    fs::write(picks.join(nef(0)), b"").unwrap();
    let mut h = Harness::open(root);
    for _ in 0..4 {
        h.press(Key::Num2, NONE);
    }
    h.press(Key::M, NONE);
    h.press(Key::Enter, NONE);
    h.settle();
    assert_eq!(count(root, "NEF"), 10, "no photo moved");
    assert_eq!(count(root, "xmp"), 4, "no sidecar moved");
    assert_eq!(count(&picks, "NEF"), 1, "the clash is left as it was");
    assert!(
        h.drawn("Move picks to a subfolder"),
        "the dialog stays open"
    );
}

#[test]
fn rating_keeps_the_other_data_in_the_xmp() {
    let dir = folder(3);
    let root = dir.path();
    let sidecar = xmp(root, 0);
    fs::write(
        &sidecar,
        r#"<x:xmpmeta xmlns:x="adobe:ns:meta/"><rdf:RDF xmlns:rdf="http://www.w3.org/1999/02/22-rdf-syntax-ns#"><rdf:Description rdf:about="" xmlns:xmp="http://ns.adobe.com/xap/1.0/" xmp:Label="Red"/></rdf:RDF></x:xmpmeta>"#,
    )
    .unwrap();
    let mut h = Harness::open(root);
    h.press(Key::Num3, NONE);
    let text = fs::read_to_string(&sidecar).unwrap();
    assert!(
        text.contains(r#"xmp:Label="Red""#),
        "the label survives: {text}"
    );
    assert_eq!(ratings::read_rating(&sidecar).unwrap(), 3);
}

#[test]
fn a_rating_that_cannot_be_saved_gives_the_old_stars_back_and_says_why() {
    let dir = folder(3);
    let root = dir.path();
    let sidecar = xmp(root, 0);
    fs::write(&sidecar, b"this is not XML").unwrap();
    let mut h = Harness::open(root);
    h.press(Key::Num2, NONE);
    assert_eq!(h.culler().photos()[0].stars, 0, "the stars go back");
    assert_eq!(h.current(), nef(0), "the photo stays current");
    assert!(h.drawn("Couldn't save the rating for DSC_0000."));
    assert_eq!(
        fs::read(&sidecar).unwrap(),
        b"this is not XML",
        "the file is untouched"
    );
}

/// A key press, with `physical` as its position in the digit row when it is known.
fn key_at(key: Key, physical: Option<Key>, mods: Modifiers) -> Event {
    Event::Key {
        key,
        physical_key: physical,
        pressed: true,
        repeat: false,
        modifiers: mods,
    }
}

#[test]
fn messages_show_after_every_photo_has_moved() {
    // Fix 1: the photo area had no photo left, so it returned before drawing the message.
    let dir = folder(4);
    let root = dir.path();
    let mut h = Harness::open(root);
    for _ in 0..4 {
        h.press(Key::Num2, NONE);
    }
    h.press(Key::M, NONE);
    h.press(Key::Enter, NONE);
    h.wait_for_text("Moved 4 photos to Picks.");
    assert!(h.drawn("Undo"), "the message offers Undo");
}

#[test]
fn undo_on_the_message_never_moves_once_it_shows() {
    // The message waits while the folder is read again, so Undo appears once, where the list
    // ends, and stays there: a click meant for it cannot reach Move picks.
    let dir = folder(6);
    let mut h = Harness::open(dir.path());
    h.press(Key::Num1, NONE);
    h.press(Key::Num2, NONE);
    h.press(Key::Num2, NONE);
    h.press(Key::M, NONE);
    h.press(Key::Enter, NONE);
    h.wait_for_text("Moved 2 photos to Picks.");
    let undo_at = |h: &Harness| h.texts.iter().find(|t| t.text == "Undo").map(|t| t.centre);
    let first = undo_at(&h);
    assert!(first.is_some(), "Undo is drawn with the message");
    for frame in 0..20 {
        h.frame(Vec::new());
        assert_eq!(
            undo_at(&h),
            first,
            "Undo moved in frame {frame} after it showed"
        );
    }
}

#[test]
fn undo_on_the_message_takes_back_the_move_only_and_the_message_goes() {
    // Fix 2: the Undo on a message takes back the move it stands next to, once, and the message
    // goes at once. A later rating also removes it.
    let dir = folder(6);
    let root = dir.path();
    let mut h = Harness::open(root);
    h.press(Key::Num1, NONE);
    h.press(Key::Num2, NONE);
    h.press(Key::Num2, NONE);
    h.press(Key::M, NONE);
    h.press(Key::Enter, NONE);
    h.wait_for_text("Moved 2 photos to Picks.");
    h.click("Undo");
    // The click changes the state in its frame, and the next frame draws without the message.
    h.frame(Vec::new());
    assert!(
        !h.drawn("Moved 2 photos"),
        "the message goes when Undo is clicked"
    );
    h.wait_until("the undo to finish", |a| {
        a.culler().is_some_and(|c| c.photos().len() == 6)
    });
    assert_eq!(count(root, "NEF"), 6);
    assert!(!root.join("Picks").exists());
    assert_eq!(h.culler().photos()[0].stars, 1, "the older rating stays");

    // A move again, then a rating: the rating drops the Undo offer.
    h.press(Key::ArrowRight, NONE);
    h.press(Key::Num2, NONE);
    h.press(Key::M, NONE);
    h.press(Key::Enter, NONE);
    h.wait_for_text("Moved 3 photos to Picks.");
    // The message comes before the folder has reloaded, and keys wait for that.
    h.wait_until("the folder to reload", |a| {
        a.culler().is_some_and(|c| c.photos().len() == 3)
    });
    h.press(Key::Num1, NONE);
    assert!(
        !h.drawn("Moved 3 photos"),
        "a later rating removes the Undo message"
    );
}

#[test]
fn cancelling_the_dialog_during_a_move_still_reports_a_failure() {
    // Fix 3: Esc closes the dialog while the move runs; the failure goes in a message.
    let dir = folder(4);
    let root = dir.path();
    let picks = root.join("Picks");
    fs::create_dir(&picks).unwrap();
    fs::write(picks.join(nef(0)), b"").unwrap();
    let mut h = Harness::open(root);
    for _ in 0..4 {
        h.press(Key::Num2, NONE);
    }
    h.press(Key::M, NONE);
    h.press(Key::Enter, NONE);
    h.press(Key::Escape, NONE);
    assert!(
        !h.drawn("Move picks to a subfolder"),
        "Esc closed the dialog"
    );
    h.wait_for_text("Couldn't move the picks.");
    assert_eq!(count(root, "NEF"), 4, "nothing moved");
}

#[test]
fn ctrl_or_cmd_with_a_digit_does_nothing_on_a_mac_either() {
    // Fix 4: on a Mac, Ctrl is not `command`, so it was rating the photo.
    let dir = folder(3);
    let mut h = Harness::open(dir.path());
    let ctrl = Modifiers { ctrl: true, ..NONE };
    h.frame(vec![key_at(Key::Num1, None, ctrl)]);
    let cmd = Modifiers {
        command: true,
        mac_cmd: true,
        ..NONE
    };
    h.frame(vec![key_at(Key::Num1, None, cmd)]);
    assert_eq!(h.culler().count(1), 0);
}

#[test]
fn a_digit_on_a_shift_digit_row_rates_by_its_position() {
    // Fix 5: on a French keyboard the unshifted 1 arrives as another key, here Quote, and its
    // position in the digit row is the physical key Num1.
    let dir = folder(3);
    let mut h = Harness::open(dir.path());
    h.frame(vec![key_at(Key::Quote, Some(Key::Num1), NONE)]);
    assert_eq!(h.culler().photos()[0].stars, 1);
}

#[test]
fn a_one_photo_move_says_photo_not_photos() {
    // Fix 7.
    let dir = folder(1);
    let root = dir.path();
    let mut h = Harness::open(root);
    h.press(Key::Num2, NONE);
    h.press(Key::M, NONE);
    h.press(Key::Enter, NONE);
    h.wait_for_text("Moved 1 photo to Picks.");
}

impl Harness {
    /// Frames until a text containing `what` is drawn.
    fn wait_for_text(&mut self, what: &str) {
        let until = Instant::now() + Duration::from_secs(30);
        while Instant::now() < until {
            self.frame(Vec::new());
            if self.drawn(what) {
                return;
            }
            thread::sleep(Duration::from_millis(5));
        }
        panic!("timed out after 30 seconds waiting for {what:?}");
    }
}

#[test]
fn the_app_stays_dark_and_its_selection_grey_when_the_system_is_light() {
    let mut h = Harness::new(None);
    let input = RawInput {
        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1280.0, 800.0))),
        system_theme: Some(egui::Theme::Light),
        ..Default::default()
    };
    let app = &mut h.app;
    let mut output = h.ctx.run_ui(input, |ui| app.show(ui));
    // No backend here, so the texture uploads are dropped on purpose.
    output.textures_delta.clear();
    assert_eq!(h.ctx.theme(), egui::Theme::Dark);
    let selection = h.ctx.global_style().visuals.selection.bg_fill;
    assert!(
        selection.r() == selection.g() && selection.g() == selection.b(),
        "the selection is not grey: {selection:?}"
    );
}

#[test]
fn reopening_the_app_goes_back_to_the_photo_it_was_on() {
    let dir = folder(5);
    let mut h = Harness::open(dir.path());
    h.press(Key::ArrowRight, NONE);
    h.press(Key::ArrowRight, NONE);
    let place = h.app.place().expect("a folder is open");

    let mut again = Harness::with_place(Some(dir.path()), place);
    again.wait_until("the folder to open", |a| a.culler().is_some());
    assert_eq!(again.current(), nef(2));
}

#[test]
fn going_to_another_folder_and_back_returns_to_the_photo_and_level() {
    let root = tempfile::Builder::new()
        .prefix("app-test-")
        .tempdir_in(env!("CARGO_TARGET_TMPDIR"))
        .unwrap();
    let alpha = root.path().join("alpha");
    let beta = root.path().join("beta");
    for (dir, n) in [(&alpha, 5), (&beta, 3)] {
        fs::create_dir(dir).unwrap();
        for i in 0..n {
            fs::write(dir.join(nef(i)), b"").unwrap();
        }
    }
    let mut h = Harness::open(&alpha);
    // Rating a photo moves on, so one press of the arrow is the second photo.
    h.press(Key::Num1, NONE);
    h.press(Key::ArrowRight, NONE);
    assert_eq!(h.current(), nef(2));

    h.press(Key::F, NONE);
    h.wait_for_text("beta");
    h.click_folder_row("beta");
    h.wait_until("beta to open", |a| {
        a.folder() == Some(beta.as_path()) && a.culler().is_some()
    });
    h.press(Key::F, NONE);
    h.wait_for_text("alpha");
    h.click_folder_row("alpha");
    h.wait_until("alpha to open again", |a| {
        a.culler().is_some_and(|c| c.photos().len() == 5)
    });
    assert_eq!(h.current(), nef(2), "back on the photo it was left on");
    assert_eq!(h.culler().min_stars(), 0);
}

#[test]
fn a_photo_copied_into_the_open_folder_appears_in_its_place() {
    let dir = folder(3);
    let mut h = Harness::open(dir.path());
    fs::write(dir.path().join("DSC_0009.NEF"), b"").unwrap();
    h.wait_until("the new photo", |a| {
        a.culler().is_some_and(|c| c.photos().len() == 4)
    });
    let names: Vec<String> = h
        .culler()
        .photos()
        .iter()
        .map(|p| p.path.file_name().unwrap().to_string_lossy().into_owned())
        .collect();
    assert_eq!(names.last().map(String::as_str), Some("DSC_0009.NEF"));
    assert_eq!(h.current(), nef(0), "the current photo stays");
}

#[test]
fn a_photo_deleted_from_the_open_folder_goes_from_the_filmstrip() {
    let dir = folder(3);
    let mut h = Harness::open(dir.path());
    fs::remove_file(dir.path().join(nef(1))).unwrap();
    h.wait_until("the deleted photo to go", |a| {
        a.culler().is_some_and(|c| c.photos().len() == 2)
    });
}

#[test]
fn rating_a_photo_deleted_since_it_was_listed_writes_nothing_and_says_so() {
    let dir = folder(3);
    let mut h = Harness::open(dir.path());
    h.press(Key::ArrowRight, NONE);
    h.press(Key::ArrowRight, NONE);
    // Sync point: a photo copied in appears after its second check, so no check is due for
    // two seconds after it, and the deletion below is seen by no check before the rating.
    fs::write(dir.path().join("DSC_0009.NEF"), b"").unwrap();
    h.wait_until("the new photo", |a| {
        a.culler().is_some_and(|c| c.photos().len() == 4)
    });
    assert_eq!(h.current(), nef(2));
    fs::remove_file(dir.path().join(nef(2))).unwrap();

    h.press(Key::Num1, NONE);
    assert!(
        h.drawn("Couldn't save the rating for DSC_0002. The photo is no longer there."),
        "the message says the photo is gone"
    );
    assert_eq!(
        count(dir.path(), "xmp"),
        0,
        "no sidecar for a photo that is gone"
    );
    assert_eq!(h.culler().count(1), 0, "no stars were given");
}

#[test]
fn undoing_a_rating_of_a_deleted_photo_writes_nothing_and_the_next_undo_goes_on() {
    let dir = folder(3);
    let mut h = Harness::open(dir.path());
    h.press(Key::Num1, NONE);
    h.press(Key::Num2, NONE);
    fs::remove_file(dir.path().join(nef(1))).unwrap();

    h.press(Key::Z, Modifiers::COMMAND);
    assert!(
        h.drawn("Couldn't undo the rating for DSC_0001. The photo is no longer there."),
        "the message says the photo is gone"
    );
    assert_eq!(ratings::read_rating(&dir.path().join(nef(1))).unwrap(), 2);

    h.press(Key::Z, Modifiers::COMMAND);
    assert_eq!(ratings::read_rating(&dir.path().join(nef(0))).unwrap(), 0);
}

/// Renames `from` to `to`. Windows refuses a rename while a file in the folder is open, and a
/// background thread may hold one for a moment, so a refused rename is tried again every 5 ms,
/// for 30 seconds at most. Other errors fail at once.
fn rename_retrying(from: &Path, to: &Path) {
    let until = Instant::now() + Duration::from_secs(30);
    loop {
        match fs::rename(from, to) {
            Ok(()) => return,
            Err(e)
                if e.kind() == std::io::ErrorKind::PermissionDenied && Instant::now() < until =>
            {
                thread::sleep(Duration::from_millis(5));
            }
            Err(e) => panic!(
                "could not rename {} to {}: {e}",
                from.display(),
                to.display()
            ),
        }
    }
}

#[test]
fn a_folder_that_vanishes_for_a_moment_comes_back_at_its_place() {
    let dir = folder(5);
    let path = dir.path().to_path_buf();
    let away = path.with_extension("away");
    let mut h = Harness::open(&path);
    h.press(Key::ArrowRight, NONE);
    h.press(Key::ArrowRight, NONE);

    // A card pulled out, then put back: the folder is renamed away and then back.
    rename_retrying(&path, &away);
    h.wait_until("the folder to go", |a| a.culler().is_none());
    rename_retrying(&away, &path);
    h.wait_until("the folder to open again", |a| a.culler().is_some());
    assert_eq!(h.current(), nef(2), "back on the photo it was on");
}

#[test]
fn the_shot_line_is_the_current_photos_and_goes_while_the_next_one_loads() {
    let dir = folder(3);
    *HELD.lock().unwrap() = Some(dir.path().join(nef(1)));
    let mut h = Harness::open(dir.path());
    h.wait_for_text("ISO 100");
    h.press(Key::ArrowRight, NONE);
    h.frame(Vec::new());
    assert!(!h.drawn("ISO"), "the first photo's line is still drawn");
    *HELD.lock().unwrap() = None;
    h.wait_for_text("ISO 101");
    assert!(!h.drawn("ISO 100"));
}

#[test]
fn a_photo_that_could_not_be_read_or_changed_is_read_again_and_shows() {
    let dir = folder(2);
    let bad = dir.path().join(nef(0));
    let good = dir.path().join(nef(1));
    fs::write(&bad, b"BAD").unwrap();
    let mut h = Harness::open(dir.path());
    h.wait_until("the unreadable photo to be tried", |_| opened(&bad) == 1);
    h.wait_for_text("Can't read");
    h.wait_until("the other photo to be read", |_| opened(&good) == 1);

    // Its time alone changes: same size, a later modification time.
    let later = SystemTime::now() + Duration::from_secs(3600);
    fs::File::options()
        .write(true)
        .open(&good)
        .unwrap()
        .set_modified(later)
        .unwrap();
    // The unreadable photo becomes a good file of another size. It is written beside the old
    // one and renamed over it, so a check never sees it empty.
    let next = dir.path().join("next.part");
    fs::write(&next, b"GOOD_NEF").unwrap();
    rename_retrying(&next, &bad);

    h.wait_until("both photos to be read again", |_| {
        opened(&bad) >= 2 && opened(&good) >= 2
    });
    // Once read again, neither is read a third time while the folder stays as it is.
    h.settle();
    assert_eq!(
        opened(&bad),
        2,
        "the unreadable photo was read {} times",
        opened(&bad)
    );
    assert_eq!(
        opened(&good),
        2,
        "the changed photo was read {} times",
        opened(&good)
    );
    assert!(
        !h.drawn("Can't read"),
        "the photo that became whole no longer says so"
    );
}

#[test]
fn an_undo_that_loads_a_folder_again_keeps_the_photos_of_its_other_levels() {
    let root = tempfile::Builder::new()
        .prefix("app-test-")
        .tempdir_in(env!("CARGO_TARGET_TMPDIR"))
        .unwrap();
    let alpha = root.path().join("alpha");
    let beta = root.path().join("beta");
    for dir in [&alpha, &beta] {
        fs::create_dir(dir).unwrap();
        for i in 0..3 {
            fs::write(dir.join(nef(i)), b"").unwrap();
        }
    }
    let mut h = Harness::open(&alpha);
    // Rates photo 0 in alpha: that is the undo step, and it leaves 1 star on screen.
    h.press(Key::Num1, NONE);
    // Level 1 is left at photo 0, and level 0 at photo 1.
    h.click("1");
    h.click("All 3");
    h.press(Key::F, NONE);
    h.wait_for_text("beta");
    h.click_folder_row("beta");
    h.wait_until("beta to open", |a| {
        a.folder() == Some(beta.as_path()) && a.culler().is_some()
    });
    // Undo loads alpha again, and its photos are read again on the workers.
    let alpha_reads = || (0..3).map(|i| opened(&alpha.join(nef(i)))).sum::<usize>();
    let read_before = alpha_reads();
    h.press(Key::Z, Modifiers::COMMAND);
    h.wait_until("alpha to open again", |a| {
        a.folder() == Some(alpha.as_path()) && a.culler().is_some()
    });
    h.wait_until("alpha's photos to be read again", |_| {
        alpha_reads() > read_before
    });
    let place = h.app.place().expect("alpha is open");
    assert_eq!(
        place.photos.get(&1),
        Some(&std::ffi::OsString::from(nef(0))),
        "the photo of level 1 is still remembered"
    );
}

/// The mouse pressed and released at `at`, with the pointer moved there first.
fn mouse_at(h: &mut Harness, at: Pos2) {
    let button = |pressed| Event::PointerButton {
        pos: at,
        button: PointerButton::Primary,
        pressed,
        modifiers: NONE,
    };
    h.frame(vec![Event::PointerMoved(at)]);
    h.frame(vec![button(true)]);
    h.frame(vec![button(false)]);
}

#[test]
fn the_photo_runs_under_the_panel_only_at_100_with_a_photo_on_screen() {
    let dir = folder(3);
    let mut h = Harness::open(dir.path());
    h.settle();
    assert!(!h.app.lifted(), "fitted photos stay where they are");
    h.press(Key::Z, NONE);
    h.wait_until("the photo at 100%", |a| a.lifted());
}

#[test]
fn clicks_on_the_panel_at_100_never_reach_the_photo() {
    let dir = folder(3);
    let mut h = Harness::open(dir.path());
    h.press(Key::Z, NONE);
    h.wait_until("the photo at 100%", |a| a.lifted());
    // The gap between the filter and the filmstrip: nothing of the panel is drawn there. The
    // rows sit 30 lower on a Mac, and so does the gap.
    let shift = if cfg!(target_os = "macos") { 30.0 } else { 0.0 };
    mouse_at(&mut h, Pos2::new(100.0, 160.0 + shift));
    assert!(h.app.zoomed(), "a click on the panel zoomed the photo out");
}

#[test]
fn clicks_on_the_question_never_reach_the_photo() {
    let dir = folder(2);
    let mut h = Harness::open(dir.path());
    h.press(Key::Num1, NONE);
    h.press(Key::Num1, NONE);
    assert!(h.culler().pass_ended());
    h.press(Key::Z, NONE);
    h.wait_until("the photo at 100%", |a| a.lifted());
    h.frame(Vec::new());
    h.click("That was the last photo.");
    assert!(
        h.app.zoomed(),
        "a click on the question zoomed the photo out"
    );
}

#[test]
fn a_key_that_rates_moves_or_undoes_brings_the_filmstrip_back_but_z_does_not() {
    let dir = folder(3);
    let mut h = Harness::open(dir.path());
    h.press(Key::F, NONE);
    assert!(h.app.folders_shown());
    h.press(Key::Z, NONE);
    assert!(h.app.folders_shown(), "Z leaves the folders showing");
    h.press(Key::ArrowRight, NONE);
    assert!(
        !h.app.folders_shown(),
        "moving to another photo shows the filmstrip"
    );
    h.press(Key::F, NONE);
    h.press(Key::Num1, NONE);
    assert!(!h.app.folders_shown(), "a rating shows the filmstrip");
    h.press(Key::F, NONE);
    h.press(Key::Num9, NONE);
    assert!(h.app.folders_shown(), "a digit that does nothing does not");
}

#[test]
fn esc_closes_an_error_first() {
    let dir = folder(3);
    let root = dir.path();
    fs::write(xmp(root, 0), b"this is not XML").unwrap();
    let mut h = Harness::open(root);
    h.press(Key::Num2, NONE);
    assert!(h.drawn("Couldn't save the rating for DSC_0000."));
    h.press(Key::Escape, NONE);
    assert!(!h.drawn("Couldn't save the rating for DSC_0000."));
}

#[test]
fn f_closes_a_message_after_a_move_and_shows_the_folders_but_not_for_an_error() {
    let dir = folder(4);
    let mut h = Harness::open(dir.path());
    for _ in 0..4 {
        h.press(Key::Num2, NONE);
    }
    h.press(Key::M, NONE);
    h.press(Key::Enter, NONE);
    h.wait_for_text("Moved 4 photos to Picks.");
    h.press(Key::F, NONE);
    assert!(h.app.folders_shown());
    assert!(!h.drawn("Moved 4 photos to Picks."));
}

#[test]
fn f_does_not_leave_an_error_on_the_filmstrip() {
    let dir = folder(3);
    fs::write(xmp(dir.path(), 0), b"this is not XML").unwrap();
    let mut h = Harness::open(dir.path());
    h.press(Key::Num2, NONE);
    assert!(h.drawn("Couldn't save the rating for DSC_0000."));
    h.press(Key::F, NONE);
    assert!(!h.app.folders_shown(), "an error keeps the filmstrip");
}

#[test]
fn a_reason_from_the_system_reads_as_a_sentence_after_its_message() {
    use gallra::app::failure_text;
    assert_eq!(
        failure_text(
            "Couldn't save the rating for DSC_0000.",
            "sidecar has no root element"
        ),
        "Couldn't save the rating for DSC_0000. Sidecar has no root element."
    );
    assert_eq!(
        failure_text("Couldn't move the picks.", "Disk is full."),
        "Couldn't move the picks. Disk is full."
    );
    assert_eq!(
        failure_text("Couldn't undo the move.", "  permission denied  "),
        "Couldn't undo the move. Permission denied."
    );
    assert_eq!(
        failure_text("Couldn't undo the move.", ""),
        "Couldn't undo the move."
    );
}

#[cfg(target_os = "linux")]
#[path = "common/resolve.rs"]
mod fake;

/// The export from the key to the last message, with a fake Resolve.
#[cfg(target_os = "linux")]
mod export {
    use super::*;
    use fake::{calls, fake};
    use gallra::app::Answer;
    use std::sync::Arc;

    /// Holds the questions for a folder until the test answers them.
    type Asked = Arc<Mutex<Vec<Answer>>>;

    /// Four photos, two of them with a star, and the filmstrip at the last one.
    fn rated(scenario: &str) -> (Harness, tempfile::TempDir, tempfile::TempDir, Asked) {
        let (dir, home) = (folder(4), tempfile::tempdir().unwrap());
        let asked = Asked::default();
        let pick = asked.clone();
        let exporter = Exporter {
            resolve: fake(home.path(), scenario),
            pick: Box::new(move |answer| pick.lock().unwrap().push(answer)),
        };
        let mut h = Harness::with_exporter(Some(dir.path()), Place::default(), Some(exporter));
        h.wait_until("the folder to open", |a| a.culler().is_some());
        h.press(Key::Num1, NONE);
        h.press(Key::Num1, NONE);
        (h, dir, home, asked)
    }

    fn answer(h: &mut Harness, asked: &Asked, folder: Option<PathBuf>) {
        h.wait_until("the question for a folder", |_| {
            !asked.lock().unwrap().is_empty()
        });
        let answer = asked.lock().unwrap().remove(0);
        answer(folder);
    }

    #[test]
    fn e_exports_the_picks_to_the_folder_that_is_chosen() {
        let (mut h, dir, home, asked) = rated("");
        let drive = tempfile::tempdir().unwrap();
        h.press(Key::E, NONE);
        h.wait_for_text("2 photos are copied to a new folder");
        h.press(Key::Enter, NONE);

        // Cancelling the system's dialog goes back to ours.
        answer(&mut h, &asked, None);
        h.settle();
        assert!(h.drawn("Export to Resolve"));
        h.press(Key::Enter, NONE);
        answer(&mut h, &asked, Some(drive.path().to_path_buf()));
        h.wait_for_text("2 photos exported to photos (2) in Resolve.");
        assert_eq!(count(&drive.path().join("photos"), "NEF"), 2);
        assert_eq!(count(&drive.path().join("photos"), "xmp"), 2);
        assert_eq!(count(dir.path(), "NEF"), 4, "the originals stay");
        assert!(calls(home.path()).ends_with("save\n"));

        // Everything works again after it.
        h.press(Key::M, NONE);
        assert!(h.drawn("Move picks to a subfolder"));
    }

    #[test]
    fn open_work_in_resolve_is_told_in_the_dialog_and_asks_for_no_folder() {
        let (mut h, _dir, _home, asked) = rated("open work");
        h.press(Key::E, NONE);
        h.press(Key::Enter, NONE);
        h.wait_for_text("Wedding is open in Resolve.");
        assert!(h.drawn("Choose folder…"));
        assert!(asked.lock().unwrap().is_empty());
        h.press(Key::Escape, NONE);
        assert!(!h.drawn("Choose folder…"));
    }

    #[test]
    fn a_folder_chosen_after_esc_copies_nothing() {
        let (mut h, _dir, home, asked) = rated("");
        let drive = tempfile::tempdir().unwrap();
        h.press(Key::E, NONE);
        h.press(Key::Enter, NONE);
        h.wait_until("the question for a folder", |_| {
            !asked.lock().unwrap().is_empty()
        });
        h.press(Key::Escape, NONE);
        answer(&mut h, &asked, Some(drive.path().to_path_buf()));
        h.settle();
        assert_eq!(fs::read_dir(drive.path()).unwrap().count(), 0);
        assert_eq!(calls(home.path()), "");
    }

    #[test]
    fn culling_goes_on_during_an_export_but_the_photos_stay_put() {
        let (mut h, dir, home, asked) = rated("closed held");
        let drive = tempfile::tempdir().unwrap();
        h.press(Key::E, NONE);
        h.press(Key::Enter, NONE);
        answer(&mut h, &asked, Some(drive.path().to_path_buf()));
        h.wait_for_text("Making the project in Resolve…");
        h.press(Key::M, NONE);
        assert!(!h.drawn("Move picks to a subfolder"));
        h.press(Key::Num2, NONE);
        assert_eq!(h.culler().photos()[2].stars, 2);
        assert!(h.drawn("Making the project in Resolve…"));
        fs::write(home.path().join("go"), "").unwrap();
        h.wait_for_text("2 photos exported");
        assert_eq!(count(dir.path(), "NEF"), 4);
    }

    #[test]
    fn e_does_nothing_without_resolve_and_the_question_offers_it_with() {
        let dir = folder(2);
        let mut h = Harness::open(dir.path());
        h.press(Key::Num1, NONE);
        h.press(Key::Num1, NONE);
        h.press(Key::E, NONE);
        assert!(h.drawn("Move picks") && !h.drawn("Export to Resolve"));

        let (mut h, _dir, _home, _asked) = rated("");
        h.press(Key::Num1, NONE);
        h.press(Key::Num1, NONE);
        h.wait_for_text("Export to Resolve");
        h.click("Export to Resolve");
        h.wait_for_text("Photos to export");
    }
}
