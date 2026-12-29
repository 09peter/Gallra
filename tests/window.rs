#[cfg(not(target_os = "macos"))]
use eframe::egui::{self, Event, PointerButton, RawInput, ViewportCommand};
use eframe::egui::{Pos2, Rect, vec2};
use gallra::window;
#[cfg(not(target_os = "macos"))]
use gallra::window::Chrome;

/// Runs one frame of the window's controls, with the given events.
#[cfg(not(target_os = "macos"))]
fn frame(
    ctx: &egui::Context,
    chrome: &mut Chrome,
    events: Vec<Event>,
    maximised: bool,
    backed: bool,
) -> egui::FullOutput {
    let input = RawInput {
        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1000.0, 600.0))),
        events,
        viewports: std::iter::once((
            egui::ViewportId::ROOT,
            egui::ViewportInfo {
                maximized: Some(maximised),
                ..Default::default()
            },
        ))
        .collect(),
        ..Default::default()
    };
    ctx.run_ui(input, |ui| {
        chrome.show(ui.ctx(), backed);
    })
}

/// Lays the frame out, then presses and releases at `at` in one frame, and returns that frame.
/// Two frames come first: a new area is not drawn in its first frame, and the pointer is
/// matched against the frame before.
#[cfg(not(target_os = "macos"))]
fn click(ctx: &egui::Context, chrome: &mut Chrome, at: Pos2, maximised: bool) -> egui::FullOutput {
    for _ in 0..2 {
        frame(ctx, chrome, Vec::new(), maximised, false)
            .textures_delta
            .clear();
    }
    let press = |pressed| Event::PointerButton {
        pos: at,
        button: PointerButton::Primary,
        pressed,
        modifiers: Default::default(),
    };
    frame(
        ctx,
        chrome,
        vec![Event::PointerMoved(at), press(true), press(false)],
        maximised,
        false,
    )
}

/// Every rectangle drawn in a frame, nested shapes included.
#[cfg(not(target_os = "macos"))]
fn rects(shapes: &[egui::epaint::ClippedShape]) -> Vec<egui::epaint::RectShape> {
    fn walk(shape: &egui::Shape, out: &mut Vec<egui::epaint::RectShape>) {
        match shape {
            egui::Shape::Rect(r) => out.push(r.clone()),
            egui::Shape::Vec(v) => v.iter().for_each(|s| walk(s, out)),
            _ => {}
        }
    }
    let mut out = Vec::new();
    shapes.iter().for_each(|s| walk(&s.shape, &mut out));
    out
}

#[cfg(not(target_os = "macos"))]
fn commands(out: &egui::FullOutput) -> Vec<ViewportCommand> {
    out.viewport_output
        .values()
        .flat_map(|v| v.commands.clone())
        .collect()
}

#[test]
fn the_hit_test_is_exact_on_a_screen_left_of_the_main_one_at_125_percent() {
    // Window at x -2400 on a second screen, scale 1.25: the button is 46 to 92 points in.
    let button = Rect::from_min_size(Pos2::new(46.0, 0.0), vec2(46.0, 32.0));
    let corner = (-2400, 100);
    let at = |dx: i32, dy: i32| (corner.0 + dx, corner.1 + dy);
    assert!(window::hits_maximise(at(58, 5), corner, 1.25, button));
    assert!(!window::hits_maximise(at(57, 5), corner, 1.25, button));
    assert!(!window::hits_maximise(at(115, 5), corner, 1.25, button));
    assert!(!window::hits_maximise(at(60, 40), corner, 1.25, button));
}

#[test]
fn the_hit_test_works_on_negative_coordinates_at_100_percent() {
    let button = Rect::from_min_size(Pos2::new(46.0, 0.0), vec2(46.0, 32.0));
    let corner = (-1920, -40);
    assert!(window::hits_maximise((-1860, -30), corner, 1.0, button));
    assert!(!window::hits_maximise((-1875, -30), corner, 1.0, button));
    assert!(!window::hits_maximise((-1873, -41), corner, 1.0, button));
}

#[cfg(not(target_os = "macos"))]
#[test]
fn the_three_buttons_take_the_top_right_corner() {
    let window_rect = Rect::from_min_size(Pos2::ZERO, vec2(1000.0, 600.0));
    let buttons = window::buttons(window_rect);
    assert_eq!(buttons.min, Pos2::new(862.0, 0.0));
    assert_eq!(buttons.size(), vec2(138.0, 32.0));
}

#[cfg(not(target_os = "macos"))]
#[test]
fn close_button_sends_close() {
    let ctx = egui::Context::default();
    let mut chrome = Chrome::default();
    // The rightmost of the three 46-point window buttons.
    let out = click(&ctx, &mut chrome, Pos2::new(977.0, 16.0), false);
    let closes = commands(&out)
        .iter()
        .filter(|c| matches!(c, ViewportCommand::Close))
        .count();
    assert_eq!(closes, 1);
}

#[cfg(not(target_os = "macos"))]
#[test]
fn maximise_button_toggles_maximised() {
    let ctx = egui::Context::default();
    let mut chrome = Chrome::default();
    let out = click(&ctx, &mut chrome, Pos2::new(931.0, 16.0), false);
    assert!(
        commands(&out)
            .iter()
            .any(|c| matches!(c, ViewportCommand::Maximized(true)))
    );
    let mut chrome = Chrome::default();
    let out = click(&ctx, &mut chrome, Pos2::new(931.0, 16.0), true);
    assert!(
        commands(&out)
            .iter()
            .any(|c| matches!(c, ViewportCommand::Maximized(false)))
    );
}

#[cfg(not(target_os = "macos"))]
#[test]
fn a_press_on_the_top_edge_resizes_or_moves_by_platform() {
    let ctx = egui::Context::default();
    let mut chrome = Chrome::default();
    let press = |pos: Pos2, pressed| Event::PointerButton {
        pos,
        button: PointerButton::Primary,
        pressed,
        modifiers: Default::default(),
    };
    let top = Pos2::new(400.0, 2.0);
    let dragged = Pos2::new(440.0, 2.0);
    let mut all = Vec::new();
    for events in [
        Vec::new(),
        vec![Event::PointerMoved(top), press(top, true)],
        vec![Event::PointerMoved(dragged)],
        vec![Event::PointerMoved(dragged), press(dragged, false)],
    ] {
        let mut out = frame(&ctx, &mut chrome, events, false, false);
        out.textures_delta.clear();
        all.extend(commands(&out));
    }
    // A window that can be resized: its own top edge resizes it and does not move it.
    assert!(
        all.iter()
            .any(|c| matches!(c, ViewportCommand::BeginResize(_)))
    );
    assert!(!all.iter().any(|c| matches!(c, ViewportCommand::StartDrag)));
}

#[cfg(not(target_os = "macos"))]
#[test]
fn a_press_on_a_window_button_neither_moves_nor_resizes() {
    let ctx = egui::Context::default();
    let mut chrome = Chrome::default();
    // The close button, in the top edge band where a resize would start.
    let out = click(&ctx, &mut chrome, Pos2::new(977.0, 2.0), false);
    let all = commands(&out);
    assert!(
        !all.iter()
            .any(|c| matches!(c, ViewportCommand::BeginResize(_)))
    );
    assert!(!all.iter().any(|c| matches!(c, ViewportCommand::StartDrag)));
}

#[cfg(not(target_os = "macos"))]
#[test]
fn the_backing_is_one_solid_shape_with_a_radius_at_the_lower_left() {
    let ctx = egui::Context::default();
    let mut chrome = Chrome::default();
    // The first frame of a new area is not drawn, so the second one is looked at.
    frame(&ctx, &mut chrome, Vec::new(), false, true)
        .textures_delta
        .clear();
    let mut out = frame(&ctx, &mut chrome, Vec::new(), false, true);
    out.textures_delta.clear();
    let back = egui::Color32::from_gray(0x1f);
    let backing = rects(&out.shapes)
        .into_iter()
        .find(|r| r.rect.width() == 138.0 && r.rect.height() == 32.0);
    let backing = backing.expect("no 138 by 32 backing");
    assert_eq!(backing.fill, back);
    assert_eq!(backing.rect.size(), vec2(138.0, 32.0));
    assert_eq!(backing.corner_radius.sw, 8);
    assert_eq!(backing.corner_radius.nw, 0);
    assert_eq!(backing.corner_radius.ne, 0);
    assert_eq!(backing.corner_radius.se, 0);
}

#[cfg(not(target_os = "macos"))]
#[test]
fn hovering_the_maximise_button_shows_the_hover_colour() {
    let ctx = egui::Context::default();
    let mut chrome = Chrome::default();
    frame(&ctx, &mut chrome, Vec::new(), false, false)
        .textures_delta
        .clear();
    frame(&ctx, &mut chrome, Vec::new(), false, false)
        .textures_delta
        .clear();
    let mut out = frame(
        &ctx,
        &mut chrome,
        vec![Event::PointerMoved(Pos2::new(931.0, 16.0))],
        false,
        false,
    );
    out.textures_delta.clear();
    let hover = egui::Color32::from_gray(0x2e);
    let on_button = rects(&out.shapes)
        .into_iter()
        .any(|r| r.fill == hover && r.rect.left() == 908.0);
    assert!(on_button);
}
