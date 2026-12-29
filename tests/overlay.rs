//! The end-of-pass question, the message timer and the Move dialog, driven through
//! `egui::Context::run_ui` with no window. Text is found by what it says.

use std::path::PathBuf;

use eframe::egui::{self, Color32, Event, Key, Modifiers, Pos2, RawInput, Rect, Shape, Vec2};
use gallra::cull::{Culler, Photo};
use gallra::overlay::{Message, MoveAction, MoveDialog, pass_ended, question_text};
use gallra::theme;

/// The dialog's colour, `theme::HOVER`.
const CARD_FILL: Color32 = Color32::from_gray(0x2b);

fn screen() -> Rect {
    Rect::from_min_size(Pos2::ZERO, Vec2::new(800.0, 600.0))
}

fn make_culler(stars: &[u8], min: u8) -> Culler {
    let photos = stars
        .iter()
        .enumerate()
        .map(|(i, &stars)| Photo {
            path: PathBuf::from(format!("IMG_{i}.NEF")),
            stars,
        })
        .collect();
    let mut culler = Culler::new(photos);
    culler.set_min_stars(min);
    culler
}

/// Runs one frame with `events` at `time` and returns every text drawn in it.
fn frame(
    ctx: &egui::Context,
    time: f64,
    events: Vec<Event>,
    mut body: impl FnMut(&mut egui::Ui),
) -> Vec<Shape> {
    let input = |events| RawInput {
        screen_rect: Some(screen()),
        time: Some(time),
        events,
        ..Default::default()
    };
    // An Area is only drawn once its size is known, so the first run is a sizing pass. The
    // events go to the second run only, so that each one is handled once.
    let mut output = ctx.run_ui(input(Vec::new()), |ui| body(ui));
    output.textures_delta.clear();
    let mut output = ctx.run_ui(input(events), |ui| body(ui));
    // No backend here, so the texture uploads are dropped on purpose.
    output.textures_delta.clear();
    let mut texts = Vec::new();
    for clipped in &output.shapes {
        collect(&clipped.shape, &mut texts);
    }
    texts
}

/// Text shapes only, flattened.
fn collect(shape: &Shape, out: &mut Vec<Shape>) {
    match shape {
        Shape::Vec(shapes) => shapes.iter().for_each(|s| collect(s, out)),
        other => out.push(other.clone()),
    }
}

/// A text shape whose whole text is `text`.
fn has_exact(shapes: &[Shape], text: &str) -> bool {
    shapes
        .iter()
        .any(|s| matches!(s, Shape::Text(t) if t.galley.text() == text))
}

fn has(shapes: &[Shape], part: &str) -> bool {
    shapes
        .iter()
        .any(|s| matches!(s, Shape::Text(t) if t.galley.text().contains(part)))
}

/// Filled rectangles drawn in the frame, as (rect, fill).
fn fills(shapes: &[Shape]) -> Vec<(Rect, Color32)> {
    shapes
        .iter()
        .filter_map(|s| match s {
            Shape::Rect(r) => Some((r.rect, r.fill)),
            _ => None,
        })
        .collect()
}

fn prompt(stars: &[u8], min: u8) -> Vec<Shape> {
    let culler = make_culler(stars, min);
    frame(&egui::Context::default(), 0.0, Vec::new(), |ui| {
        pass_ended(ui, screen(), &culler, false);
    })
}

fn key(key: Key) -> Event {
    Event::Key {
        key,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: Modifiers::NONE,
    }
}

#[test]
fn prompt_counts_the_next_level() {
    let texts = prompt(&[0, 0, 1, 2, 2, 2], 0);
    assert_eq!(
        question_text(&make_culler(&[0, 0, 1, 2, 2, 2], 0)),
        "That was the last photo. 4 of them have ★."
    );
    assert!(has(&texts, "Go through the 4"));
    assert!(has(&texts, "Move picks"));
    assert!(has(&texts, "Close"));
}

#[test]
fn prompt_singular_for_one_photo() {
    let texts = prompt(&[0, 1], 0);
    assert_eq!(
        question_text(&make_culler(&[0, 1], 0)),
        "That was the last photo. 1 of them has ★."
    );
    assert!(has(&texts, "Go through the 1"));
}

#[test]
fn prompt_none_at_next_level_has_no_go_through() {
    let texts = prompt(&[0, 0], 0);
    assert_eq!(
        question_text(&make_culler(&[0, 0], 0)),
        "That was the last photo. None have ★."
    );
    assert!(!has(&texts, "Go through"));
    assert!(
        !has(&texts, "Move picks"),
        "no photo has a star, so nothing to move"
    );
    assert!(has(&texts, "Close"));
}

#[test]
fn prompt_level_five_has_no_next_level() {
    let texts = prompt(&[5, 5, 0], 5);
    assert_eq!(
        question_text(&make_culler(&[5, 5, 0], 5)),
        "That was the last photo."
    );
    assert!(!has(&texts, "Go through"));
    assert!(!has(&texts, "Go through"));
}

#[test]
fn prompt_level_four_counts_fives() {
    let texts = prompt(&[4, 5, 5, 0], 4);
    assert_eq!(
        question_text(&make_culler(&[4, 5, 5, 0], 4)),
        "That was the last photo. 2 of them have ★★★★★."
    );
    assert!(has(&texts, "Go through the 2"));
}

/// Asks the message once a frame, at `time`, with the pointer over it or not.
fn tick(ctx: &egui::Context, message: &mut Message, time: f64, over: bool) -> bool {
    let input = RawInput {
        screen_rect: Some(screen()),
        time: Some(time),
        ..Default::default()
    };
    let mut expired = false;
    let mut output = ctx.run_ui(input, |_| expired = message.expired(ctx, over));
    output.textures_delta.clear();
    expired
}

#[test]
fn message_after_a_move_stays_ten_seconds_and_freezes_under_the_pointer() {
    let ctx = egui::Context::default();
    let mut message = Message::new("Moved 4 photos to Picks.", true);
    // Pointer over the message from t=0 to t=10: its time does not run.
    assert!(!tick(&ctx, &mut message, 0.0, true));
    assert!(!tick(&ctx, &mut message, 10.0, true));
    // Pointer away at t=10: nine and a half seconds later it is still there.
    assert!(!tick(&ctx, &mut message, 10.0, false));
    assert!(!tick(&ctx, &mut message, 19.5, false));
    // Past ten seconds of time in total it goes.
    assert!(tick(&ctx, &mut message, 20.1, false));
}

#[test]
fn an_error_never_goes_by_itself() {
    let ctx = egui::Context::default();
    let mut message = Message::new("Couldn't save the rating for DSC_0419.", false);
    assert!(!tick(&ctx, &mut message, 0.0, false));
    assert!(!tick(&ctx, &mut message, 60.0, false));
    assert!(!message.undo());
}

#[test]
fn message_with_undo_offers_undo_and_keeps_its_text() {
    let message = Message::new("Picks moved.", true);
    assert_eq!(message.text(), "Picks moved.");
    assert!(message.undo());
}

/// Shows the Move dialog for one frame and returns its texts and what it chose.
fn move_dialog(
    dialog: &mut MoveDialog,
    culler: &Culler,
    events: Vec<Event>,
) -> (Vec<Shape>, Option<MoveAction>) {
    let ctx = egui::Context::default();
    let mut action = None;
    let texts = frame(&ctx, 0.0, events, |ui| {
        let ctx = ui.ctx().clone();
        action = dialog.show(&ctx, culler);
    });
    (texts, action)
}

#[test]
fn move_dialog_starts_on_top_level_with_counts() {
    let culler = make_culler(&[1, 1, 2, 3, 0], 0);
    let mut dialog = MoveDialog::new(PathBuf::from("day"), &culler);
    let (texts, action) = move_dialog(&mut dialog, &culler, Vec::new());
    assert_eq!(action, None);
    assert!(has(&texts, "Move picks to a subfolder"));
    // The star levels are drawn: their counts are the text, and no ★ is typed.
    assert!(has_exact(&texts, " 4"));
    assert!(has_exact(&texts, " 2"));
    assert!(has_exact(&texts, " 1"));
    assert!(!has(&texts, "★"), "a star level was typed, not drawn");
    assert!(has(&texts, "Picks"));
    // One photo at level 3: singular, and 4 of the 5 photos stay.
    assert!(has(&texts, "1 NEF and 1 XMP file go to "));
    assert!(has(&texts, "The other 4 stay where they are."));
}

#[test]
fn move_dialog_plural_and_singular_other() {
    let culler = make_culler(&[3, 3, 0, 0], 0);
    let mut dialog = MoveDialog::new(PathBuf::from("day"), &culler);
    let (texts, _) = move_dialog(&mut dialog, &culler, Vec::new());
    assert!(has(&texts, "2 NEFs and 2 XMP files go to "));
    assert!(has(&texts, "The other 2 stay where they are."));

    let culler = make_culler(&[3, 0], 0);
    let mut dialog = MoveDialog::new(PathBuf::from("day"), &culler);
    let (texts, _) = move_dialog(&mut dialog, &culler, Vec::new());
    assert!(has(&texts, "The other 1 stays where it is."));
}

#[test]
fn move_dialog_uses_the_filter_level_when_it_has_photos() {
    let culler = make_culler(&[1, 2, 3], 2);
    let mut dialog = MoveDialog::new(PathBuf::from("day"), &culler);
    let (texts, _) = move_dialog(&mut dialog, &culler, Vec::new());
    // Level 2 holds two photos.
    assert!(has(&texts, "2 NEFs and 2 XMP files go to "));
}

#[test]
fn move_dialog_shows_failure_until_something_changes() {
    let culler = make_culler(&[3, 0], 0);
    let mut dialog = MoveDialog::new(PathBuf::from("day"), &culler);
    dialog.failed("Disk is full".to_string());
    let (texts, _) = move_dialog(&mut dialog, &culler, Vec::new());
    assert!(has(&texts, "Disk is full"));
    assert!(!has(&texts, "go to "));
}

#[test]
fn move_dialog_escape_cancels() {
    let culler = make_culler(&[3, 0], 0);
    let mut dialog = MoveDialog::new(PathBuf::from("day"), &culler);
    let (_, action) = move_dialog(&mut dialog, &culler, vec![key(Key::Escape)]);
    assert_eq!(action, Some(MoveAction::Cancel));
}

#[test]
fn move_dialog_without_other_photos_leaves_out_the_sentence() {
    let culler = make_culler(&[3, 3], 0);
    let mut dialog = MoveDialog::new(PathBuf::from("day"), &culler);
    let (texts, _) = move_dialog(&mut dialog, &culler, Vec::new());
    assert!(has(&texts, "2 NEFs and 2 XMP files go to "));
    assert!(!has(&texts, "The other"));
}

/// The dialog's name field and Move button share one context, so focus carries over frames.
fn enter_in_name(culler: &Culler, typed: &str) -> Option<MoveAction> {
    let ctx = egui::Context::default();
    let mut dialog = MoveDialog::new(PathBuf::from("day"), culler);
    let mut run = |events: Vec<Event>| {
        let mut action = None;
        frame(&ctx, 0.0, events, |ui| {
            let ctx = ui.ctx().clone();
            action = dialog.show(&ctx, culler);
        });
        action
    };
    run(Vec::new());
    ctx.memory_mut(|m| m.request_focus(egui::Id::unique("move_name")));
    run(vec![Event::Text(typed.to_string())]);
    run(vec![key(Key::Enter)])
}

#[test]
fn enter_in_the_name_field_moves() {
    let culler = make_culler(&[3, 0], 0);
    let action = enter_in_name(&culler, "Trips");
    assert_eq!(
        action,
        Some(MoveAction::Move {
            min_stars: 3,
            subfolder: "PicksTrips".to_string(),
        })
    );
}

#[test]
fn enter_with_an_invalid_name_does_not_move() {
    let culler = make_culler(&[3, 0], 0);
    assert_eq!(enter_in_name(&culler, "/"), None);
}

#[test]
fn tab_stays_inside_the_dialog() {
    let culler = make_culler(&[3, 0], 0);
    let mut dialog = MoveDialog::new(PathBuf::from("day"), &culler);
    let ctx = egui::Context::default();
    let mut behind = None;
    let mut seen = Vec::new();
    // More presses than the dialog has controls, so focus must wrap around inside it.
    for press in 0..12 {
        let events = if press < 2 {
            Vec::new()
        } else {
            vec![key(Key::Tab)]
        };
        frame(&ctx, 0.0, events, |ui| {
            behind = Some(ui.button("Behind").id);
            let ctx = ui.ctx().clone();
            dialog.show(&ctx, &culler);
        });
        let focused = ctx.memory(|m| m.focused());
        assert_ne!(
            focused, behind,
            "Tab reached the button behind the dialog on press {press}"
        );
        seen.push(focused);
    }
    assert!(
        seen.iter().flatten().count() > 0,
        "the dialog never took the focus"
    );
    seen.dedup();
    assert!(seen.len() > 1, "Tab never moved the focus");
}

#[test]
fn tab_reaches_a_button_when_no_dialog_is_open() {
    // The control for the test above: without the dialog, Tab does reach the button.
    let ctx = egui::Context::default();
    let mut behind = None;
    let mut reached = false;
    for press in 0..4 {
        let events = if press == 0 {
            Vec::new()
        } else {
            vec![key(Key::Tab)]
        };
        frame(&ctx, 0.0, events, |ui| {
            behind = Some(ui.button("Behind").id);
        });
        reached |= ctx.memory(|m| m.focused()) == behind;
    }
    assert!(reached);
}

#[test]
fn card_is_400_wide_with_its_padding() {
    let culler = make_culler(&[1, 1, 2, 3, 0], 0);
    let mut dialog = MoveDialog::new(
        PathBuf::from("/a/very/long/folder/name/for/a/shoot/2026"),
        &culler,
    );
    let (shapes, _) = move_dialog(&mut dialog, &culler, Vec::new());
    let cards: Vec<Rect> = fills(&shapes)
        .into_iter()
        .filter(|(_, f)| *f == CARD_FILL)
        .map(|(r, _)| r)
        .collect();
    assert!(!cards.is_empty(), "the card was not drawn");
    assert!(
        cards.iter().all(|r| r.width() <= 400.0),
        "card too wide: {cards:?}"
    );
}

#[test]
fn focused_move_button_is_not_drawn_as_hovered() {
    // The Move button has the focus when the dialog opens, and the pointer is nowhere near it.
    let culler = make_culler(&[3, 0], 0);
    let mut dialog = MoveDialog::new(PathBuf::from("day"), &culler);
    let (shapes, _) = move_dialog(&mut dialog, &culler, Vec::new());
    let fills: Vec<Color32> = fills(&shapes).into_iter().map(|(_, f)| f).collect();
    assert!(
        fills.contains(&Color32::from_gray(0xeb)),
        "Move is not drawn in #ebebeb"
    );
    assert!(
        !fills.contains(&Color32::WHITE),
        "a focused button was drawn as hovered"
    );
}

#[test]
fn panels_appear_without_a_fade() {
    // egui fades an Area in over frames. The second run is already a later frame, so a
    // fade would show a card that is not yet at full colour.
    let ctx = egui::Context::default();
    let shapes = frame(&ctx, 0.0, Vec::new(), |ui| {
        pass_ended(ui, screen(), &make_culler(&[0, 1], 0), false);
    });
    assert!(
        fills(&shapes).iter().any(|(_, f)| *f == theme::PANEL),
        "prompt faded in"
    );

    let culler = make_culler(&[3, 0], 0);
    let mut dialog = MoveDialog::new(PathBuf::from("day"), &culler);
    let (shapes, _) = move_dialog(&mut dialog, &culler, Vec::new());
    assert!(
        fills(&shapes).iter().any(|(_, f)| *f == CARD_FILL),
        "dialog faded in"
    );
}

#[test]
fn the_key_hints_go_first_when_the_bar_is_wider_than_the_free_area() {
    // The longest question there is: twelve photos at four stars, with Move picks.
    let mut stars = vec![4; 12];
    stars.push(0);
    let culler = make_culler(&stars, 3);
    let at = |width: f32| {
        let area = Rect::from_min_size(Pos2::new(200.0, 0.0), Vec2::new(width, 640.0));
        frame(&egui::Context::default(), 0.0, Vec::new(), |ui| {
            pass_ended(ui, area, &culler, false);
        })
    };
    // At 960 wide the free area is 760 wide, less 8 at each side.
    let narrow = at(760.0);
    assert!(has(&narrow, "Go through the 12"));
    assert!(has(&narrow, "Move picks"));
    assert!(
        !has(&narrow, "Enter"),
        "the hints stayed in a bar that does not fit"
    );
    assert!(has(&at(1000.0), "Enter"), "the hints go when there is room");

    // With the export there as well, the first sentence goes too, and everything stays inside.
    let area = Rect::from_min_size(Pos2::new(200.0, 0.0), Vec2::new(760.0, 640.0));
    let shapes = frame(&egui::Context::default(), 0.0, Vec::new(), |ui| {
        pass_ended(ui, area, &culler, true);
    });
    assert!(has(&shapes, "Export to Resolve") && has(&shapes, "Close"));
    assert!(has(&shapes, "12 of them have"));
    assert!(!has(&shapes, "That was the last photo."));
    let bar = fills(&shapes).into_iter().find(|(_, f)| *f == theme::PANEL);
    let bar = bar.expect("the bar is drawn").0;
    assert!(area.shrink(8.0).contains_rect(bar), "{bar:?}");
}

#[test]
fn a_click_on_move_with_an_invalid_name_moves_nothing() {
    // The name "/" is refused, so Move is disabled: a click where it is drawn does nothing.
    let culler = make_culler(&[3, 0], 0);
    let mut dialog = MoveDialog::new(PathBuf::from("day"), &culler);
    let ctx = egui::Context::default();
    let mut run = |events: Vec<Event>| {
        let mut action = None;
        let shapes = frame(&ctx, 0.0, events, |ui| {
            let ctx = ui.ctx().clone();
            action = dialog.show(&ctx, &culler);
        });
        (fills(&shapes), action)
    };
    run(Vec::new());
    ctx.memory_mut(|m| m.request_focus(egui::Id::unique("move_name")));
    run(vec![Event::Text("/".to_string())]);
    let (fills, _) = run(Vec::new());
    // Move is the right-most light button of the dialog.
    let target = fills
        .iter()
        .filter(|(_, c)| *c == Color32::from_gray(0xeb))
        .max_by(|a, b| a.0.left().total_cmp(&b.0.left()))
        .expect("Move is drawn")
        .0
        .center();
    let press = |pressed| Event::PointerButton {
        pos: target,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: Modifiers::NONE,
    };
    run(vec![Event::PointerMoved(target)]);
    run(vec![press(true)]);
    let (_, action) = run(vec![press(false)]);
    assert_eq!(action, None, "a click moved with an invalid name");
}
