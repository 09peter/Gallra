//! The panel, drawn without a window through `Context::run_ui`, and the look it is built from.

use eframe::egui::{self, Context, Pos2, Rect, Shape, pos2, vec2};
use gallra::cull::{Culler, Photo};
use gallra::decode::Shot;
use gallra::loader::Slot;
use gallra::panel::{Note, Panel, State};
use gallra::theme;
use std::path::{Path, PathBuf};

const WINDOW: Rect = Rect::from_min_max(Pos2::new(0.0, 0.0), Pos2::new(1600.0, 1000.0));

/// The panel's first row is 30 lower on a Mac (50, not 20), and the rows below it move with it.
/// Things anchored to the bottom do not move.
const ROW_SHIFT: f32 = if cfg!(target_os = "macos") { 30.0 } else { 0.0 };

fn culler(stars: &[u8]) -> Culler {
    Culler::new(
        stars
            .iter()
            .enumerate()
            .map(|(i, &stars)| Photo {
                path: PathBuf::from(format!("DSC_{:04}.NEF", 412 + i)),
                stars,
            })
            .collect(),
    )
}

fn shot() -> Shot {
    Shot {
        focal_mm: Some(135.0),
        aperture: Some(2.8),
        iso: Some(102_400),
        date: Some("2026-12-19 11:18".to_owned()),
    }
}

/// One frame of the panel in the window; returns what it chose and everything it drew.
fn frame(
    ctx: &Context,
    panel: &mut Panel,
    folder: Option<&Path>,
    culler: Option<&Culler>,
    message: Option<Note>,
) -> (Option<gallra::panel::Action>, egui::FullOutput) {
    let input = egui::RawInput {
        screen_rect: Some(WINDOW),
        ..Default::default()
    };
    let mut action = None;
    let mut output = ctx.run_ui(input, |ui| {
        let state = State {
            folder,
            culler,
            shot: Some(&shot()),
            message: message.as_ref().map(|n| Note {
                text: n.text,
                undo: n.undo,
            }),
            lifted: false,
        };
        action = panel.show(ui, &state, |_| Slot::Loading);
    });
    output.textures_delta.clear();
    (action, output)
}

/// The text drawn, and the part of it that shows: a scrolled list draws rows past its edge,
/// which the clip rectangle hides.
fn texts(output: &egui::FullOutput) -> Vec<(String, Rect)> {
    output
        .shapes
        .iter()
        .filter_map(|s| match &s.shape {
            Shape::Text(t) => {
                let shown = t.visual_bounding_rect().intersect(s.clip_rect);
                shown
                    .is_positive()
                    .then(|| (t.galley.text().to_owned(), shown))
            }
            _ => None,
        })
        .collect()
}

fn drawn(output: &egui::FullOutput, what: &str) -> bool {
    texts(output).iter().any(|(text, _)| text == what)
}

#[test]
fn stars_are_as_wide_as_the_design_says() {
    assert_eq!(theme::stars_width(0, 11.0), 0.0);
    assert_eq!(theme::stars_width(1, 11.0), 11.0);
    // Five stars of 11 with 1 between them: 59, as the design measures.
    assert_eq!(theme::stars_width(5, 11.0), 59.0);
}

#[test]
fn the_panel_and_the_free_area_are_where_the_design_puts_them() {
    let panel = Panel::rect(WINDOW);
    assert_eq!(panel.min, Pos2::new(8.0, 8.0));
    assert_eq!(panel.width(), 184.0);
    assert_eq!(panel.height(), 984.0);
    let free = Panel::free(WINDOW);
    assert_eq!(free.left(), 200.0);
    assert_eq!(free.bottom(), 1000.0);
    let top = if cfg!(target_os = "macos") { 0.0 } else { 32.0 };
    assert_eq!(free.top(), top);
}

#[test]
fn command_hint_says_cmd_on_a_mac_and_ctrl_elsewhere() {
    let hint = theme::command_hint("Z");
    if cfg!(target_os = "macos") {
        assert_eq!(hint, "Cmd+Z");
    } else {
        assert_eq!(hint, "Ctrl+Z");
    }
}

#[test]
fn without_an_open_folder_the_folders_show_and_cannot_be_swapped_away() {
    let ctx = Context::default();
    let mut panel = Panel::default();
    assert!(
        !panel.folders_shown(),
        "the panel starts with the filmstrip"
    );
    frame(&ctx, &mut panel, None, None, None);
    assert!(
        panel.folders_shown(),
        "the first frame without a folder shows the folders"
    );
    panel.swap();
    frame(&ctx, &mut panel, None, None, None);
    assert!(panel.folders_shown());
}

#[test]
fn f_swaps_between_the_filmstrip_and_the_folders() {
    let ctx = Context::default();
    let mut panel = Panel::default();
    let photos = culler(&[0, 1, 2]);
    let folder = Path::new("/tmp/does-not-matter");
    frame(&ctx, &mut panel, Some(folder), Some(&photos), None);
    assert!(!panel.folders_shown());
    panel.swap();
    frame(&ctx, &mut panel, Some(folder), Some(&photos), None);
    assert!(panel.folders_shown(), "the swap shows the folders");
    panel.swap();
    frame(&ctx, &mut panel, Some(folder), Some(&photos), None);
    assert!(!panel.folders_shown());
}

#[test]
fn a_message_pushes_the_filmstrip_up_and_so_it_shows() {
    let ctx = Context::default();
    let mut panel = Panel::default();
    let photos = culler(&[1, 0]);
    let folder = Path::new("/tmp/does-not-matter");
    frame(&ctx, &mut panel, Some(folder), Some(&photos), None);
    panel.swap();
    frame(&ctx, &mut panel, Some(folder), Some(&photos), None);
    assert!(panel.folders_shown());
    let note = Note {
        text: "Moved 1 photo to Picks.",
        undo: true,
    };
    frame(&ctx, &mut panel, Some(folder), Some(&photos), Some(note));
    assert!(!panel.folders_shown(), "a message shows the filmstrip");
}

#[test]
fn messages_and_move_picks_have_their_buttons() {
    let ctx = Context::default();
    let mut panel = Panel::default();
    let photos = culler(&[1, 0]);
    let folder = Path::new("/tmp/does-not-matter");
    let note = Note {
        text: "Moved 1 photo to Picks.",
        undo: true,
    };
    let (_, output) = frame(&ctx, &mut panel, Some(folder), Some(&photos), Some(note));
    assert!(drawn(&output, "Undo"));
    assert!(drawn(&output, "Move picks"), "a photo has a star");

    let none = culler(&[0, 0]);
    let (_, output) = frame(&ctx, &mut panel, Some(folder), Some(&none), None);
    assert!(!drawn(&output, "Move picks"), "no photo has a star");
}

#[test]
fn long_texts_stay_inside_the_panel_and_keep_the_number_of_the_file() {
    let ctx = Context::default();
    let mut panel = Panel::default();
    let long_name = format!("{}0420", "DSC_".repeat(12));
    let long_folder = PathBuf::from(format!(
        "/media/card/{}",
        "a_very_long_folder_name_".repeat(9)
    ));
    let named = Culler::new(vec![Photo {
        path: PathBuf::from(format!("{long_name}.NEF")),
        stars: 5,
    }]);
    let panel_rect = Panel::rect(WINDOW).expand(1.0);
    let (_, output) = frame(&ctx, &mut panel, Some(&long_folder), Some(&named), None);
    for (text, bounds) in texts(&output) {
        assert!(
            panel_rect.contains_rect(bounds),
            "{text:?} is drawn outside the panel: {bounds:?}"
        );
    }
    let name = texts(&output)
        .into_iter()
        .find(|(text, _)| text.contains('…'))
        .expect("no cut name");
    assert!(name.0.ends_with("0420"), "name was {:?}", name.0);

    // Ten thousand photos, one of them starred: the counts read in thousands.
    let mut stars = vec![0u8; 10_000];
    stars[5] = 1;
    let many = Culler::new(
        stars
            .iter()
            .enumerate()
            .map(|(i, &stars)| Photo {
                path: PathBuf::from(format!("DSC_{i:04}.NEF")),
                stars,
            })
            .collect(),
    );
    let (_, output) = frame(&ctx, &mut panel, Some(&long_folder), Some(&many), None);
    for (text, bounds) in texts(&output) {
        assert!(
            panel_rect.contains_rect(bounds),
            "{text:?} is outside the panel"
        );
    }
    assert!(
        drawn(&output, "All 10k"),
        "counts of 10,000 and up read in thousands"
    );
}

#[test]
fn the_filter_reads_all_then_the_levels_as_counts() {
    let ctx = Context::default();
    let mut panel = Panel::default();
    let photos = culler(&[1, 1, 2, 0]);
    let folder = Path::new("/tmp/does-not-matter");
    let (_, output) = frame(&ctx, &mut panel, Some(folder), Some(&photos), None);
    assert!(drawn(&output, "All 4"));
    // Counts are of photos with at least that many stars: 3 with one or more, 1 with two.
    assert!(drawn(&output, "3"), "three photos have one star or more");
    assert!(drawn(&output, "1"), "one photo has two stars or more");
}

#[test]
fn a_three_level_filter_reads_each_level_as_a_number_and_a_star() {
    let ctx = Context::default();
    let mut panel = Panel::default();
    let photos = culler(&[1, 2, 3, 0]);
    let folder = Path::new("/tmp/does-not-matter");
    let (_, output) = frame(&ctx, &mut panel, Some(folder), Some(&photos), None);
    assert!(drawn(&output, "All 4"));
    // Level 1 is the number 1 and the count 3 (photos with one star or more); level 2 is the
    // number 2 and the count 2, and level 3 is the number 3 and the count 1.
    let count = |what: &str| {
        texts(&output)
            .iter()
            .filter(|(text, _)| text == what)
            .count()
    };
    assert_eq!(count("1"), 2, "the number 1 and the count of level 3");
    assert_eq!(count("2"), 2, "the number 2 and the count of level 2");
    assert_eq!(
        count("3"),
        2,
        "the number 3 and the count of level 1, which is 3"
    );
}

/// One frame with `events`, for keyboard and mouse tests.
fn frame_with(
    ctx: &Context,
    panel: &mut Panel,
    folder: &Path,
    photos: &Culler,
    events: Vec<egui::Event>,
) -> Option<gallra::panel::Action> {
    let input = egui::RawInput {
        screen_rect: Some(WINDOW),
        events,
        ..Default::default()
    };
    let mut action = None;
    let mut output = ctx.run_ui(input, |ui| {
        let state = State {
            folder: Some(folder),
            culler: Some(photos),
            shot: None,
            message: None,
            lifted: false,
        };
        action = panel.show(ui, &state, |_| Slot::Loading);
    });
    output.textures_delta.clear();
    action
}

fn key(key: egui::Key) -> egui::Event {
    egui::Event::Key {
        key,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: Default::default(),
    }
}

#[test]
fn tab_then_enter_on_a_filter_button_filters() {
    let ctx = Context::default();
    let mut panel = Panel::default();
    let photos = culler(&[1, 2, 2, 0]);
    let folder = Path::new("/tmp/does-not-matter");
    frame_with(&ctx, &mut panel, folder, &photos, vec![]);
    // Tab reaches the folder button, then All, then the 1-star filter.
    for _ in 0..3 {
        frame_with(&ctx, &mut panel, folder, &photos, vec![key(egui::Key::Tab)]);
    }
    let action = frame_with(
        &ctx,
        &mut panel,
        folder,
        &photos,
        vec![key(egui::Key::Enter)],
    );
    assert_eq!(action, Some(gallra::panel::Action::Filter(1)));
}

#[test]
fn arrow_keys_do_not_move_focus_off_a_filter_button() {
    let ctx = Context::default();
    let mut panel = Panel::default();
    let photos = culler(&[1, 2, 2, 0]);
    let folder = Path::new("/tmp/does-not-matter");
    frame_with(&ctx, &mut panel, folder, &photos, vec![]);
    for _ in 0..3 {
        frame_with(&ctx, &mut panel, folder, &photos, vec![key(egui::Key::Tab)]);
    }
    // The lock takes effect from the frame after focus arrives, as in a real session.
    frame_with(&ctx, &mut panel, folder, &photos, vec![]);
    frame_with(
        &ctx,
        &mut panel,
        folder,
        &photos,
        vec![key(egui::Key::ArrowRight)],
    );
    let action = frame_with(
        &ctx,
        &mut panel,
        folder,
        &photos,
        vec![key(egui::Key::Enter)],
    );
    assert_eq!(action, Some(gallra::panel::Action::Filter(1)));
}

#[test]
fn clicking_the_folder_button_of_an_open_folder_asks_for_the_folders() {
    // The panel only reports the click; the app decides what it does, so the message rule is in
    // one place.
    let ctx = Context::default();
    let mut panel = Panel::default();
    let photos = culler(&[1, 0]);
    let folder = Path::new("/tmp/does-not-matter");
    frame(&ctx, &mut panel, Some(folder), Some(&photos), None);
    assert!(!panel.folders_shown());
    // The folder button: 68 below the first row, which is 12 down (42 on a Mac), and 32 high.
    let at = Pos2::new(100.0, 8.0 + 12.0 + 68.0 + 16.0 + ROW_SHIFT);
    let press = |pressed| egui::Event::PointerButton {
        pos: at,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: Default::default(),
    };
    let mut asked = None;
    for events in [
        vec![egui::Event::PointerMoved(at)],
        vec![press(true)],
        vec![press(false)],
        vec![],
    ] {
        let action = frame_with(&ctx, &mut panel, folder, &photos, events);
        asked = asked.or(action);
    }
    assert_eq!(asked, Some(gallra::panel::Action::Folders));
    assert!(
        !panel.folders_shown(),
        "the panel leaves the swap to the app"
    );
}

#[test]
fn inter_medium_and_semibold_are_built_in_and_the_dark_theme_is_set() {
    let ctx = Context::default();
    theme::install(&ctx);
    let mut output = ctx.run_ui(
        egui::RawInput {
            screen_rect: Some(WINDOW),
            ..Default::default()
        },
        |_| {},
    );
    output.textures_delta.clear();
    let (medium, semibold) = ctx.fonts_mut(|f| {
        (
            f.has_glyph(&egui::FontId::proportional(13.0), 'g'),
            f.has_glyph(&egui::FontId::new(14.0, theme::semibold()), 'g'),
        )
    });
    assert!(medium && semibold, "Inter is missing a glyph");
    assert!(ctx.global_style().visuals.dark_mode);
}

/// The panel's buttons with their rectangles and fills, as drawn.
fn buttons(output: &egui::FullOutput, fill: egui::Color32) -> Vec<Rect> {
    output
        .shapes
        .iter()
        .filter_map(|s| match &s.shape {
            Shape::Rect(r) if r.fill == fill && r.rect.width() == 168.0 => Some(r.rect),
            _ => None,
        })
        .collect()
}

#[test]
fn the_rows_and_the_bottom_sit_where_the_design_puts_them() {
    let ctx = Context::default();
    let mut panel = Panel::default();
    let photos = culler(&[1, 0]);
    let folder = Path::new("/tmp/does-not-matter");
    let (_, output) = frame(&ctx, &mut panel, Some(folder), Some(&photos), None);

    // Filter: the trough at 126, 30 high, so its centre is 141 (156 on a Mac).
    let trough = buttons(&output, theme::TROUGH);
    assert_eq!(
        trough,
        vec![Rect::from_min_size(
            pos2(16.0, 126.0 + ROW_SHIFT),
            vec2(168.0, 30.0)
        )]
    );
    // Folder button: 88 to 120, centre 104 (118 to 150 on a Mac).
    let folder_button = Rect::from_min_size(pos2(16.0, 88.0 + ROW_SHIFT), vec2(168.0, 32.0));
    assert!(
        output
            .shapes
            .iter()
            .any(|s| matches!(&s.shape, Shape::Rect(r) if r.rect == folder_button))
    );
    // Move picks fills 952 to 984, the bottom margin counted once.
    let move_picks = Rect::from_min_size(pos2(16.0, 952.0), vec2(168.0, 32.0));
    assert_eq!(buttons(&output, theme::ORDINARY), vec![move_picks]);
    // The name's line box is centred on 30 (60 on a Mac).
    let centre = output.shapes.iter().find_map(|s| match &s.shape {
        Shape::Text(t) if t.galley.text() == "DSC_0412" => Some(t.pos.y + t.galley.size().y / 2.0),
        _ => None,
    });
    let centre = centre.expect("the name is drawn");
    assert!(
        (centre - (30.0 + ROW_SHIFT)).abs() < 0.01,
        "name centre {centre}"
    );
}

#[test]
fn a_message_stands_4_above_move_picks_and_the_strip_ends_10_above_it() {
    let ctx = Context::default();
    let mut panel = Panel::default();
    let photos = culler(&[1, 0]);
    let folder = Path::new("/tmp/does-not-matter");
    let note = Note {
        text: "Moved 1 photo to Picks.",
        undo: true,
    };
    let (_, output) = frame(&ctx, &mut panel, Some(folder), Some(&photos), Some(note));
    let undo = Rect::from_min_size(pos2(16.0, 916.0), vec2(168.0, 32.0));
    let move_picks = Rect::from_min_size(pos2(16.0, 952.0), vec2(168.0, 32.0));
    assert_eq!(buttons(&output, theme::ORDINARY), vec![undo, move_picks]);
}

#[test]
fn a_button_keeps_its_id_when_it_moves() {
    let ctx = Context::default();
    let mut ids = Vec::new();
    for top in [100.0, 300.0] {
        let input = egui::RawInput {
            screen_rect: Some(WINDOW),
            ..Default::default()
        };
        let mut output = ctx.run_ui(input, |ui| {
            let at = Rect::from_min_size(Pos2::new(16.0, top), egui::vec2(168.0, 32.0));
            ids.push(theme::button(ui, at, "Move picks", None, theme::Kind::Ordinary, 8.0).id);
        });
        output.textures_delta.clear();
    }
    assert_eq!(ids.len(), 2);
    assert_eq!(ids[0], ids[1], "moving a button must not change its id");
}

#[test]
fn a_maximised_window_panel_top_still_moves_the_window() {
    // Ported from the title bar's test: the empty top of the panel drags the window.
    let ctx = Context::default();
    let mut panel = Panel::default();
    let folder = Path::new("/tmp/does-not-matter");
    let photos = culler(&[0, 1]);
    let press = |pos: egui::Pos2, pressed| egui::Event::PointerButton {
        pos,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: Default::default(),
    };
    let top = egui::Pos2::new(100.0, 30.0);
    let dragged = egui::Pos2::new(140.0, 30.0);
    let mut commands = Vec::new();
    for events in [
        Vec::new(),
        vec![egui::Event::PointerMoved(top), press(top, true)],
        vec![egui::Event::PointerMoved(dragged)],
        vec![egui::Event::PointerMoved(dragged), press(dragged, false)],
    ] {
        let input = egui::RawInput {
            screen_rect: Some(WINDOW),
            events,
            viewports: std::iter::once((
                egui::ViewportId::ROOT,
                egui::ViewportInfo {
                    maximized: Some(true),
                    ..Default::default()
                },
            ))
            .collect(),
            ..Default::default()
        };
        let mut out = ctx.run_ui(input, |ui| {
            let state = State {
                folder: Some(folder),
                culler: Some(&photos),
                shot: None,
                message: None,
                lifted: false,
            };
            panel.show(ui, &state, |_| Slot::Loading);
        });
        out.textures_delta.clear();
        commands.extend(
            out.viewport_output
                .values()
                .flat_map(|v| v.commands.clone()),
        );
    }
    assert!(
        commands
            .iter()
            .any(|c| matches!(c, egui::ViewportCommand::StartDrag))
    );
    assert!(
        !commands
            .iter()
            .any(|c| matches!(c, egui::ViewportCommand::BeginResize(_)))
    );
}
