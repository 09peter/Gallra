//! The folder tree, driven through `egui::Context::run_ui` with no window. Rows are found by
//! the text they draw, and clicked where that text is.

use std::fs;
use std::path::{Path, PathBuf};
use std::thread;
use std::time::{Duration, Instant};

use eframe::egui::{
    self, Color32, Event, Key, Modifiers, MouseWheelSource, MouseWheelUnit, PointerButton, Pos2,
    RawInput, Rect, Shape, TouchPhase, Vec2,
};
use gallra::tree::Tree;

/// The arrow colour and the keyboard focus outline, as the tree draws them.
const ARROW: Color32 = Color32::from_rgb(0x96, 0x96, 0x96);
const FOCUS: Color32 = Color32::from_rgb(0x6c, 0xb4, 0xff);

/// Points per wheel step. Well under the 1200-point view, so no row is passed over unseen.
const STEP: f32 = 400.0;

/// One text drawn in a frame: its content, top-left position and size.
struct Drawn {
    text: String,
    pos: Pos2,
    size: Vec2,
}

impl Drawn {
    fn centre(&self) -> Pos2 {
        self.pos + self.size / 2.0
    }
}

struct Harness {
    ctx: egui::Context,
    tree: Tree,
    open: Option<PathBuf>,
    returned: Option<PathBuf>,
    texts: Vec<Drawn>,
    /// Centres of the drawn arrows.
    arrows: Vec<Pos2>,
    /// The keyboard focus outline, when drawn.
    focus: Option<Rect>,
    /// The window's height in points. The scroll tests use a short one, so that lists scroll.
    height: f32,
}

impl Harness {
    fn new(open: Option<&Path>) -> Self {
        Self::with_height(open, 6000.0)
    }

    fn with_height(open: Option<&Path>, height: f32) -> Self {
        Self {
            height,
            ctx: egui::Context::default(),
            tree: Tree::new(),
            open: open.map(Path::to_path_buf),
            returned: None,
            texts: Vec::new(),
            arrows: Vec::new(),
            focus: None,
        }
    }

    /// Runs one frame with `events` and records what was drawn and what the tree returned.
    fn frame(&mut self, events: Vec<Event>) {
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(
                Pos2::ZERO,
                Vec2::new(240.0, self.height),
            )),
            events,
            ..Default::default()
        };
        let open = self.open.clone();
        let tree = &mut self.tree;
        let returned = &mut self.returned;
        let mut output = self.ctx.run_ui(input, |ui| {
            if let Some(path) = tree.show(ui, open.as_deref()) {
                *returned = Some(path);
            }
        });
        // No backend here, so the texture uploads are dropped on purpose.
        output.textures_delta.clear();
        self.texts = output
            .shapes
            .iter()
            .filter_map(|clipped| match &clipped.shape {
                Shape::Text(text) => Some(Drawn {
                    text: text.galley.text().to_string(),
                    pos: text.pos,
                    size: text.galley.size(),
                }),
                _ => None,
            })
            .collect();
        self.arrows = output
            .shapes
            .iter()
            .filter_map(|clipped| match &clipped.shape {
                // A chevron is two segments, each drawn in the arrow's colour: their midpoints.
                Shape::LineSegment { points, stroke } if stroke.color == ARROW => {
                    Some(((points[0].to_vec2() + points[1].to_vec2()) / 2.0).to_pos2())
                }
                _ => None,
            })
            .collect();
        self.focus = output
            .shapes
            .iter()
            .find_map(|clipped| match &clipped.shape {
                Shape::Rect(rect) if rect.stroke.color == FOCUS => Some(rect.rect),
                _ => None,
            });
    }

    /// Frames until `done` holds, or fails after a few seconds.
    fn wait_until(&mut self, what: &str, done: impl Fn(&Harness) -> bool) {
        for _ in 0..2000 {
            self.frame(Vec::new());
            if done(self) {
                return;
            }
            thread::sleep(Duration::from_millis(5));
        }
        panic!("timed out waiting for {what}");
    }

    fn wait_for(&mut self, what: &str, done: impl Fn(&[Drawn]) -> bool) {
        self.wait_until(what, |h| done(&h.texts));
    }

    /// Where every drawn text is, to see whether the rows moved.
    fn positions(&self) -> Vec<Pos2> {
        self.texts.iter().map(|t| t.pos).collect()
    }

    /// Wheel steps of [`STEP`] points, a frame each, up or down, until `done` holds. Returns
    /// false once the rows stop moving, which is the end of the list, or after 30 seconds.
    fn wheel_until(&mut self, up: bool, done: impl Fn(&[Drawn]) -> bool) -> bool {
        let dy = if up { STEP } else { -STEP };
        self.frame(vec![Event::PointerMoved(Pos2::new(100.0, 300.0))]);
        let until = Instant::now() + Duration::from_secs(30);
        let mut still = 0;
        while Instant::now() < until {
            if done(&self.texts) {
                return true;
            }
            let before = self.positions();
            self.frame(vec![Event::MouseWheel {
                unit: MouseWheelUnit::Point,
                delta: Vec2::new(0.0, dy),
                phase: TouchPhase::Move,
                source: MouseWheelSource::Unknown,
                modifiers: Modifiers::NONE,
            }]);
            // Three steps without a move: the end. A step with nothing listed yet may look like it.
            still = if self.positions() == before {
                still + 1
            } else {
                0
            };
            if still == 3 {
                return done(&self.texts);
            }
            thread::sleep(Duration::from_millis(5));
        }
        false
    }

    /// Scrolls down to the row `what`. A pass that reaches the end without it goes back to the top
    /// first, in case the rows were not listed yet, and tries again. Panics when it never shows.
    fn scroll_down_to(&mut self, what: &str) {
        for pass in 0..3 {
            if pass > 0 {
                self.wheel_until(true, |_| false);
            }
            if self.wheel_until(false, |t| drawn(t, what)) {
                return;
            }
        }
        panic!("{what:?} is not drawn after scrolling down");
    }

    /// Frames until the tree hands a folder back, and returns it.
    fn wait_returned(&mut self) -> Option<PathBuf> {
        self.wait_until("a folder to be returned", |h| h.returned.is_some());
        self.returned.take()
    }

    /// Presses and releases the mouse at `at`. Anything the tree returns stays in `returned`.
    /// One more frame follows, because a click changes the rows only after it is drawn.
    fn click_at(&mut self, at: Pos2) {
        let button = |pressed| Event::PointerButton {
            pos: at,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        };
        self.frame(vec![Event::PointerMoved(at)]);
        self.frame(vec![button(true)]);
        self.frame(vec![button(false)]);
        self.frame(Vec::new());
    }

    /// Clicks at `at`, then opens the folder the click returned in the very next frame, as the app
    /// does. `clicked` is only known to the tree in the frame right after the click.
    fn click_and_open(&mut self, at: Pos2) -> Option<PathBuf> {
        let button = |pressed| Event::PointerButton {
            pos: at,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        };
        self.frame(vec![Event::PointerMoved(at)]);
        self.frame(vec![button(true)]);
        self.frame(vec![button(false)]);
        let got = self.returned.take();
        self.open = got.clone();
        self.frame(Vec::new());
        got
    }

    /// Clicks at `at` and returns the folder the tree handed back, if any.
    fn click(&mut self, at: Pos2) -> Option<PathBuf> {
        self.returned = None;
        self.click_at(at);
        self.returned.take()
    }

    /// Presses one key for one frame. Returns the folder the tree handed back, if any.
    fn key(&mut self, key: Key) -> Option<PathBuf> {
        self.returned = None;
        self.frame(vec![Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Modifiers::NONE,
        }]);
        self.returned.take()
    }

    /// The name of the row with keyboard focus, if any.
    fn focused(&self) -> Option<String> {
        let rect = self.focus?;
        self.texts
            .iter()
            .filter(|t| rect.contains(t.centre()))
            .min_by(|a, b| a.pos.x.total_cmp(&b.pos.x))
            .map(|t| t.text.clone())
    }

    /// Presses Tab until the row `name` has keyboard focus, then waits one frame so that the
    /// focus is locked to that row.
    fn tab_to(&mut self, name: &str) {
        for _ in 0..300 {
            self.key(Key::Tab);
            if self.focused().as_deref() == Some(name) {
                self.frame(Vec::new());
                assert_eq!(self.focused().as_deref(), Some(name));
                return;
            }
        }
        panic!("Tab never reached {name:?}");
    }

    /// The arrow of the row `name`: the arrow on its line, left of its name.
    fn arrow_of(&self, name: &str) -> Pos2 {
        let label = self
            .texts
            .iter()
            .find(|t| t.text == name)
            .unwrap_or_else(|| panic!("{name:?} is not drawn"));
        self.arrows
            .iter()
            .filter(|a| (a.y - label.centre().y).abs() < 2.0 && a.x < label.pos.x)
            .min_by(|a, b| (label.pos.x - a.x).total_cmp(&(label.pos.x - b.x)))
            .copied()
            .unwrap_or_else(|| panic!("{name:?} has no arrow"))
    }
}

/// Where the text `what` is drawn. Panics if it is not drawn.
fn at(texts: &[Drawn], what: &str) -> Pos2 {
    texts
        .iter()
        .find(|t| t.text == what)
        .unwrap_or_else(|| panic!("{what:?} is not drawn"))
        .centre()
}

fn drawn(texts: &[Drawn], what: &str) -> bool {
    texts.iter().any(|t| t.text == what)
}

/// A temporary folder tree:
///
/// - `alpha`: three NEFs, one with an upper-case extension
/// - `beta`: no NEFs, one subfolder `inner` holding one NEF
/// - `delta`: one NEF and one subfolder `sub`, so it has an arrow and can be expanded
///   without being opened
/// - `gamma`: two NEFs
/// - `.hidden`: a NEF, but hidden, so it must not appear
fn tree_on_disk() -> tempfile::TempDir {
    // Under the target folder, not the system's temporary folder: the tree shows only folders
    // under the home folder, the volumes or the drive roots, and leaves out hidden folders.
    let root = tempfile::Builder::new()
        .prefix("tree-test-")
        .tempdir_in(env!("CARGO_TARGET_TMPDIR"))
        .unwrap();
    let p = root.path();
    for (folder, files) in [
        ("alpha", &["a.NEF", "b.nef", "c.NEF"][..]),
        ("gamma", &["g1.NEF", "g2.NEF"][..]),
        ("delta", &["d.NEF"][..]),
        (".hidden", &["h.NEF"][..]),
    ] {
        fs::create_dir(p.join(folder)).unwrap();
        for file in files {
            fs::write(p.join(folder).join(file), b"").unwrap();
        }
    }
    fs::create_dir(p.join("delta").join("sub")).unwrap();
    fs::create_dir(p.join("beta")).unwrap();
    fs::create_dir(p.join("beta").join("inner")).unwrap();
    fs::write(p.join("beta").join("inner").join("x.NEF"), b"").unwrap();
    root
}

#[test]
fn folders_with_nefs_show_their_count_and_others_do_not() {
    let root = tree_on_disk();
    let mut h = Harness::new(Some(&root.path().join("alpha")));
    h.wait_for("alpha and gamma with their counts", |t| {
        drawn(t, "alpha") && drawn(t, "3") && drawn(t, "gamma") && drawn(t, "2")
    });
    // The count sits on the same line as its folder.
    assert!((at(&h.texts, "3").y - at(&h.texts, "alpha").y).abs() < 2.0);
    // beta is listed (it has the subfolder inner), but holds no NEF, so no count is drawn.
    h.wait_for("beta listed", |t| drawn(t, "beta"));
    for _ in 0..50 {
        h.frame(Vec::new());
    }
    assert!(!drawn(&h.texts, "0"), "a folder without NEFs shows a count");
}

#[test]
fn hidden_folders_are_not_shown() {
    let root = tree_on_disk();
    let mut h = Harness::new(Some(&root.path().join("alpha")));
    h.wait_for("alpha", |t| drawn(t, "alpha"));
    for _ in 0..50 {
        h.frame(Vec::new());
    }
    assert!(!drawn(&h.texts, ".hidden"));
}

#[test]
fn clicking_a_folder_with_nefs_returns_it() {
    let root = tree_on_disk();
    let mut h = Harness::new(Some(&root.path().join("gamma")));
    h.wait_for("alpha with its count", |t| {
        drawn(t, "alpha") && drawn(t, "3")
    });
    let returned = h.click(at(&h.texts, "alpha"));
    assert_eq!(returned, Some(root.path().join("alpha")));
}

#[test]
fn clicking_a_folder_without_nefs_expands_it_and_returns_nothing() {
    let root = tree_on_disk();
    let mut h = Harness::new(Some(&root.path().join("gamma")));
    h.wait_for("beta", |t| drawn(t, "beta"));
    let returned = h.click(at(&h.texts, "beta"));
    assert_eq!(returned, None, "a folder without NEFs must not open");
    h.wait_for("beta's subfolder after expanding", |t| drawn(t, "inner"));
    // The listing of inner may still be loading, so the click may be acted on a frame later.
    h.click_at(at(&h.texts, "inner"));
    assert_eq!(
        h.wait_returned(),
        Some(root.path().join("beta").join("inner"))
    );
}

#[test]
fn clicking_the_open_folder_returns_it_and_does_not_toggle_it() {
    let root = tree_on_disk();
    let gamma = root.path().join("gamma");
    let mut h = Harness::new(Some(&gamma));
    h.wait_for("gamma with its count", |t| {
        drawn(t, "gamma") && drawn(t, "2")
    });
    let returned = h.click(at(&h.texts, "gamma"));
    assert_eq!(
        returned,
        Some(gamma.clone()),
        "clicking the open folder returns it, so that its photos show"
    );
    h.frame(Vec::new());
    assert!(
        drawn(&h.texts, "gamma"),
        "the open folder row is still drawn"
    );
}

#[test]
fn refresh_shows_files_added_since_the_folder_was_read() {
    let root = tree_on_disk();
    let alpha = root.path().join("alpha");
    let mut h = Harness::new(Some(&alpha));
    h.wait_for("alpha with 3", |t| drawn(t, "alpha") && drawn(t, "3"));
    fs::write(alpha.join("d.NEF"), b"").unwrap();
    h.tree.refresh(&alpha);
    h.wait_for("alpha with 4 after refresh", |t| drawn(t, "4"));
}

#[test]
fn refresh_expands_the_folder_so_a_new_subfolder_shows_at_once() {
    let root = tree_on_disk();
    let delta = root.path().join("delta");
    let mut h = Harness::new(Some(&root.path().join("gamma")));
    h.wait_for("delta with its count", |t| {
        drawn(t, "delta") && drawn(t, "1")
    });
    fs::create_dir(delta.join("Picks")).unwrap();
    h.tree.refresh(&delta);
    h.wait_for("the new Picks subfolder", |t| drawn(t, "Picks"));
}

#[test]
fn clicking_a_folder_before_its_listing_arrives_acts_on_it_when_it_arrives() {
    let root = tree_on_disk();
    let mut h = Harness::new(Some(&root.path().join("gamma")));
    h.wait_for("alpha", |t| drawn(t, "alpha"));
    // Usually the listing is still loading here; either way the click must open alpha.
    h.click_at(at(&h.texts, "alpha"));
    assert_eq!(h.wait_returned(), Some(root.path().join("alpha")));
}

#[test]
fn clicking_a_folder_without_nefs_before_its_listing_arrives_expands_it_when_it_arrives() {
    let root = tree_on_disk();
    let mut h = Harness::new(Some(&root.path().join("gamma")));
    h.wait_for("beta", |t| drawn(t, "beta"));
    h.click_at(at(&h.texts, "beta"));
    h.wait_for("beta's subfolder", |t| drawn(t, "inner"));
    assert_eq!(h.returned, None, "a folder without NEFs must not open");
}

#[test]
fn clicking_the_arrow_expands_a_folder_with_nefs_without_opening_it() {
    let root = tree_on_disk();
    let mut h = Harness::new(Some(&root.path().join("gamma")));
    // delta's count appears with its listing, and its arrow with it.
    h.wait_for("delta with its count", |t| {
        drawn(t, "delta") && drawn(t, "1")
    });
    assert!(!drawn(&h.texts, "sub"));
    let returned = h.click(h.arrow_of("delta"));
    assert_eq!(returned, None, "the arrow must not open the folder");
    h.wait_for("delta's subfolder after the arrow click", |t| {
        drawn(t, "sub")
    });
    // A second click on the arrow collapses it again.
    let returned = h.click(h.arrow_of("delta"));
    assert_eq!(returned, None);
    assert!(
        !drawn(&h.texts, "sub"),
        "collapsed folder still shows its subfolder"
    );
}

#[test]
fn clicking_a_folder_again_reads_it_so_new_subfolders_appear() {
    let root = tree_on_disk();
    let beta = root.path().join("beta");
    let mut h = Harness::new(Some(&root.path().join("gamma")));
    h.wait_for("beta", |t| drawn(t, "beta"));
    h.click(at(&h.texts, "beta"));
    h.wait_for("beta expanded", |t| drawn(t, "inner"));
    fs::create_dir(beta.join("later")).unwrap();
    // Collapse, then expand again: the second expansion reads beta again.
    h.click(at(&h.texts, "beta"));
    assert!(!drawn(&h.texts, "inner"));
    h.click(at(&h.texts, "beta"));
    h.wait_for("the subfolder made since", |t| drawn(t, "later"));
}

#[test]
fn tab_focuses_rows_and_enter_opens_a_folder_with_nefs() {
    let root = tree_on_disk();
    let mut h = Harness::new(Some(&root.path().join("gamma")));
    h.wait_for("alpha with its count", |t| {
        drawn(t, "alpha") && drawn(t, "3")
    });
    h.tab_to("alpha");
    assert_eq!(h.key(Key::Enter), Some(root.path().join("alpha")));
}

#[test]
fn enter_on_a_focused_folder_without_nefs_expands_it() {
    let root = tree_on_disk();
    let mut h = Harness::new(Some(&root.path().join("gamma")));
    h.wait_for("beta", |t| drawn(t, "beta"));
    h.tab_to("beta");
    assert_eq!(h.key(Key::Enter), None);
    h.wait_for("beta's subfolder after Enter", |t| drawn(t, "inner"));
}

#[test]
fn arrow_keys_neither_move_focus_nor_open_folders() {
    let root = tree_on_disk();
    let mut h = Harness::new(Some(&root.path().join("gamma")));
    h.wait_for("alpha with its count", |t| {
        drawn(t, "alpha") && drawn(t, "3")
    });
    h.tab_to("alpha");
    for key in [
        Key::ArrowDown,
        Key::ArrowUp,
        Key::ArrowRight,
        Key::ArrowLeft,
    ] {
        assert_eq!(h.key(key), None, "{key:?} opened a folder");
        assert_eq!(h.focused().as_deref(), Some("alpha"), "{key:?} moved focus");
    }
    // Focus is still on alpha, so Enter still opens it.
    assert_eq!(h.key(Key::Enter), Some(root.path().join("alpha")));
}

#[test]
fn digits_one_and_two_neither_open_nor_move_focus() {
    let root = tree_on_disk();
    let mut h = Harness::new(Some(&root.path().join("gamma")));
    h.wait_for("alpha with its count", |t| {
        drawn(t, "alpha") && drawn(t, "3")
    });
    h.tab_to("alpha");
    for key in [Key::Num1, Key::Num2] {
        assert_eq!(h.key(key), None, "{key:?} opened a folder");
        assert_eq!(h.focused().as_deref(), Some("alpha"), "{key:?} moved focus");
    }
    assert_eq!(h.key(Key::Enter), Some(root.path().join("alpha")));
}

#[test]
fn the_tree_scrolls_once_to_the_folder_it_starts_at_and_never_again_on_its_own() {
    // Fix 8: the folder the app reopens lies below the visible part, so it is drawn only after
    // the tree scrolls to it. After the user scrolls away, the tree stays where it is.
    // A visible name: hidden folders, with a leading dot, are not in the tree.
    let root = tempfile::Builder::new()
        .prefix("tree-reveal-")
        .tempdir_in(env!("CARGO_TARGET_TMPDIR"))
        .unwrap();
    let many = root.path().join("many");
    fs::create_dir(&many).unwrap();
    for i in 0..60 {
        let folder = many.join(format!("f{i:03}"));
        fs::create_dir(&folder).unwrap();
        fs::write(folder.join("a.NEF"), b"").unwrap();
    }
    let last = many.join("f059");
    let mut h = Harness::with_height(Some(&last), 1200.0);
    h.wait_for("the last folder to be scrolled into view", |t| {
        drawn(t, "f059")
    });

    // The user scrolls away to the top of the list, in steps, and the tree is left alone.
    h.wheel_until(true, |_| false);
    for _ in 0..50 {
        h.frame(Vec::new());
    }
    assert!(
        !drawn(&h.texts, "f059"),
        "the tree scrolled back to the open folder on its own"
    );
}

#[test]
fn a_click_right_after_a_reveal_near_the_end_of_a_long_list_hits_the_row_drawn() {
    // The open folder is the last of 60: its scroll offset used to be larger than the list
    // allows, so the rows moved for a frame. The click must land on the row it was drawn on.
    let root = tempfile::Builder::new()
        .prefix("tree-reveal-end-")
        .tempdir_in(env!("CARGO_TARGET_TMPDIR"))
        .unwrap();
    let many = root.path().join("many");
    fs::create_dir(&many).unwrap();
    for i in 0..60 {
        let folder = many.join(format!("f{i:03}"));
        fs::create_dir(&folder).unwrap();
        fs::write(folder.join("a.NEF"), b"").unwrap();
    }
    let last = many.join("f059");
    let mut h = Harness::with_height(Some(&last), 1200.0);
    h.wait_for("the last folder", |t| drawn(t, "f059"));
    // The listing of f058 may still be loading, so the click may be acted on a frame later.
    h.click_at(at(&h.texts, "f058"));
    assert_eq!(h.wait_returned(), Some(many.join("f058")));
}

#[test]
fn a_reveal_forgotten_by_a_click_does_not_scroll_when_its_row_appears_later() {
    // The open folder's row does not exist yet, so the reveal waits. The user clicks another
    // folder, which becomes the open one. When the waited-for row appears much later, the tree
    // must stay where it is.
    let root = tempfile::Builder::new()
        .prefix("tree-reveal-stale-")
        .tempdir_in(env!("CARGO_TARGET_TMPDIR"))
        .unwrap();
    for i in 0..60 {
        let folder = root.path().join(format!("aa{i:02}"));
        fs::create_dir(&folder).unwrap();
        fs::write(folder.join("a.NEF"), b"").unwrap();
    }
    let mut h = Harness::with_height(Some(&root.path().join("zz").join("x")), 1200.0);
    h.wait_for("the first folder", |t| drawn(t, "aa00"));
    // Wait until the rows above have settled, so that the position measured below is the one
    // they keep: the roots and the first listings still move a little at the start.
    let mut settled = (None, 0);
    for _ in 0..1000 {
        h.frame(Vec::new());
        let now = at(&h.texts, "aa00").y;
        settled = if settled.0 == Some(now) {
            (Some(now), settled.1 + 1)
        } else {
            (Some(now), 0)
        };
        if settled.1 >= 100 {
            break;
        }
        thread::sleep(Duration::from_millis(5));
    }
    let clicked = h.click_and_open(at(&h.texts, "aa00"));
    assert_eq!(clicked, Some(root.path().join("aa00")));

    fs::create_dir(root.path().join("zz")).unwrap();
    fs::create_dir(root.path().join("zz").join("x")).unwrap();
    fs::write(root.path().join("zz").join("x").join("a.NEF"), b"").unwrap();
    h.tree.refresh(root.path());
    h.tree.refresh(&root.path().join("zz"));
    // Long enough for the two listings to arrive, however busy the machine is.
    for _ in 0..1000 {
        h.frame(Vec::new());
        thread::sleep(Duration::from_millis(5));
    }
    // A scroll to the stale folder, at the end of the list, puts the first folder out of view and
    // the new one in it. Other rows above may move this one's position, so only the two facts
    // are checked, not where the row is.
    assert!(
        drawn(&h.texts, "aa00"),
        "the tree scrolled the stale folder out of view"
    );
    assert!(!drawn(&h.texts, "zz"), "the tree scrolled to zz on its own");
    // The new folder is listed, just below the view: scrolling down shows it.
    h.scroll_down_to("zz");
}
