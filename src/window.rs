//! The window's own controls: its three buttons, the resize edges, and what the system needs to
//! know about them. The title bar and the panel draw everything else.

use eframe::egui::{self, Color32, CornerRadius, Order, Pos2, Rect, Response, Sense, Stroke};
use eframe::egui::{CursorIcon, ResizeDirection, ViewportCommand, pos2, vec2};

#[cfg(windows)]
mod windows;

#[cfg(target_os = "macos")]
mod macos;

/// Width of one window button, and the height of the row, in points.
const BUTTON: f32 = 46.0;
const HEIGHT: f32 = 32.0;
/// The grab zone at each edge and corner of a window that can be resized.
const EDGE: f32 = 8.0;
const BACK: Color32 = Color32::from_gray(0x1f);
const HOVER: Color32 = Color32::from_gray(0x2e);
const CLOSE_HOVER: Color32 = Color32::from_rgb(0xc4, 0x2b, 0x1c);
const ICON: Color32 = Color32::from_gray(0xeb);
/// Radius of the backing's lower left corner, at 100%.
const BACKING_RADIUS: u8 = 8;

/// The window's own controls: buttons, resize edges, and what the system needs to know.
#[derive(Default)]
pub struct Chrome {
    #[cfg(windows)]
    hook: Option<windows::Hook>,
    #[cfg(target_os = "macos")]
    lights: Option<macos::Lights>,
}

impl Chrome {
    /// Hooks into the system's window. Without it (tests, Linux) everything else still works.
    pub fn attach(&mut self, cc: &eframe::CreationContext<'_>) {
        #[cfg(windows)]
        {
            self.hook = windows::Hook::attach(cc);
        }
        #[cfg(target_os = "macos")]
        {
            self.lights = macos::Lights::attach(cc);
        }
        let _ = cc;
    }

    /// Once per frame, after everything else is drawn. `backed`: the photo runs under the
    /// buttons (100% zoom), so they get their solid backing.
    pub fn show(&mut self, ctx: &egui::Context, backed: bool) {
        if cfg!(target_os = "macos") {
            #[cfg(target_os = "macos")]
            {
                let fullscreen = ctx.input(|i| i.viewport().fullscreen == Some(true));
                if let Some(lights) = &self.lights {
                    lights.place(fullscreen);
                }
            }
            return;
        }

        let maximised = ctx.input(|i| i.viewport().maximized == Some(true));
        let rect = buttons(ctx.content_rect());
        let max = Rect::from_min_size(pos2(rect.left() + BUTTON, rect.top()), vec2(BUTTON, HEIGHT));
        #[cfg(windows)]
        let hot = match &self.hook {
            Some(hook) => {
                hook.place(max, ctx.pixels_per_point());
                hook.hot()
            }
            None => false,
        };
        #[cfg(not(windows))]
        let hot = false;

        if !maximised {
            resize_from_edges(ctx, rect);
        }

        let area = egui::Area::new(egui::Id::unique("window buttons"))
            .order(Order::Foreground)
            .fixed_pos(rect.min)
            .fade_in(false)
            .show(ctx, |ui| {
                // Takes the pointer over the buttons, so that they are the ones hit there.
                ui.allocate_rect(rect, Sense::hover());
                if backed {
                    let radius = CornerRadius {
                        sw: BACKING_RADIUS,
                        ..Default::default()
                    };
                    ui.painter().rect_filled(rect, radius, BACK);
                }
                let min = Rect::from_min_size(rect.min, vec2(BUTTON, HEIGHT));
                let close =
                    Rect::from_min_size(rect.min + vec2(2.0 * BUTTON, 0.0), vec2(BUTTON, HEIGHT));
                let minimise = button(ui, min, "minimise", HOVER, false);
                let maximise = button(ui, max, "maximise", HOVER, hot);
                let close_button = button(ui, close, "close", CLOSE_HOVER, false);
                if minimise.clicked() {
                    ctx.send_viewport_cmd(ViewportCommand::Minimized(true));
                }
                if maximise.clicked() {
                    ctx.send_viewport_cmd(ViewportCommand::Maximized(!maximised));
                }
                if close_button.clicked() {
                    ctx.send_viewport_cmd(ViewportCommand::Close);
                }
                glyphs(ui, min, max, close, maximised, &close_button);
            });
        // Above the Move dialog, so that the buttons still work while it is open.
        ctx.move_to_top(area.response.layer_id);
    }
}

/// Where the window buttons are drawn, at the top right of the window. Empty on a Mac.
pub fn buttons(window: Rect) -> Rect {
    if cfg!(target_os = "macos") {
        return Rect::from_min_size(window.right_top(), vec2(0.0, 0.0));
    }
    Rect::from_min_size(
        pos2(window.right() - 3.0 * BUTTON, window.top()),
        vec2(3.0 * BUTTON, HEIGHT),
    )
}

/// Makes a free area move the window. Call it with the area's `Sense::click_and_drag` response.
/// A press on a resize edge never also moves; a double click maximises or restores, or on a
/// Mac does what the system setting says.
pub fn drag(response: &Response) {
    let ctx = &response.ctx;
    let maximised = ctx.input(|i| i.viewport().maximized == Some(true));
    let edge_press = !maximised
        && ctx
            .input(|i| i.pointer.press_origin())
            .is_some_and(|p| edge(ctx.content_rect(), p).is_some());
    if response.drag_started() && !edge_press {
        ctx.send_viewport_cmd(ViewportCommand::StartDrag);
    }
    if response.double_clicked() && !edge_press {
        #[cfg(target_os = "macos")]
        {
            macos::double_click();
        }
        #[cfg(not(target_os = "macos"))]
        {
            ctx.send_viewport_cmd(ViewportCommand::Maximized(!maximised));
        }
    }
}

/// True when the maximise button, at `button` in window coordinates, is under `point`.
/// Points are physical screen pixels, which may be negative on a screen to the left; `corner`
/// is the screen position of the window's top left, `scale` the pixels per point.
pub fn hits_maximise(point: (i32, i32), corner: (i32, i32), scale: f32, button: Rect) -> bool {
    let x = (point.0 - corner.0) as f32 / scale;
    let y = (point.1 - corner.1) as f32 / scale;
    x >= button.left() && x < button.right() && y >= button.top() && y < button.bottom()
}

/// One button: its hit area, and its hover fill. `hot` is the hover the system reports for a
/// button it answers itself (Windows' maximise). Returns its response.
fn button(ui: &mut egui::Ui, rect: Rect, id: &str, fill: Color32, hot: bool) -> Response {
    let response = ui.interact(rect, ui.scope_id().with(id), Sense::click());
    if response.hovered() || hot {
        ui.painter().rect_filled(rect, 0.0, fill);
    }
    response
}

/// The three glyphs, each centred in its button and kept on the pixel grid.
fn glyphs(
    ui: &egui::Ui,
    min: Rect,
    max: Rect,
    close: Rect,
    maximised: bool,
    close_button: &Response,
) {
    let ppp = ui.ctx().pixels_per_point();
    let painter = ui.painter();
    let stroke = Stroke::new(1.0, ICON);
    let c = snap(min.center(), ppp);
    painter.line_segment([c - vec2(5.0, 0.0), c + vec2(5.0, 0.0)], stroke);

    let c = snap(max.center(), ppp);
    if maximised {
        // Restore: the back square drawn only where the front square does not cover it, and
        // the front square as an outline. Nothing is filled, so the ground shows through.
        let back = Rect::from_center_size(c + vec2(2.0, -2.0), vec2(9.0, 9.0));
        let front = Rect::from_center_size(c + vec2(-1.0, 1.0), vec2(9.0, 9.0));
        let (l, r, t, b) = (back.left(), back.right(), back.top(), back.bottom());
        let edges = [
            [pos2(l, t), pos2(r, t)],
            [pos2(r, t), pos2(r, b)],
            [pos2(l, t), pos2(l, front.top())],
            [pos2(front.right(), b), pos2(r, b)],
        ];
        for edge in edges {
            painter.line_segment(edge, stroke);
        }
        painter.rect_stroke(front, 0.0, stroke, egui::StrokeKind::Middle);
    } else {
        let square = Rect::from_center_size(c, vec2(10.0, 10.0));
        painter.rect_stroke(square, 0.0, stroke, egui::StrokeKind::Inside);
    }

    let c = snap(close.center(), ppp);
    let cross = if close_button.hovered() {
        Stroke::new(1.0, Color32::WHITE)
    } else {
        stroke
    };
    painter.line_segment([c - vec2(5.0, 5.0), c + vec2(5.0, 5.0)], cross);
    painter.line_segment([c - vec2(5.0, -5.0), c + vec2(5.0, -5.0)], cross);
}

/// The centre of a glyph moved to the middle of a device pixel, so 1 point lines stay sharp.
fn snap(p: Pos2, ppp: f32) -> Pos2 {
    pos2(
        ((p.x * ppp).floor() + 0.5) / ppp,
        ((p.y * ppp).floor() + 0.5) / ppp,
    )
}

/// The edge or corner of `r` that `pos` is in, with its resize direction and cursor.
fn edge(r: Rect, pos: Pos2) -> Option<(ResizeDirection, CursorIcon)> {
    let (west, east) = (pos.x < r.left() + EDGE, pos.x > r.right() - EDGE);
    let (north, south) = (pos.y < r.top() + EDGE, pos.y > r.bottom() - EDGE);
    Some(match (north, south, west, east) {
        (true, _, true, _) => (ResizeDirection::NorthWest, CursorIcon::ResizeNorthWest),
        (true, _, _, true) => (ResizeDirection::NorthEast, CursorIcon::ResizeNorthEast),
        (_, true, true, _) => (ResizeDirection::SouthWest, CursorIcon::ResizeSouthWest),
        (_, true, _, true) => (ResizeDirection::SouthEast, CursorIcon::ResizeSouthEast),
        (true, _, _, _) => (ResizeDirection::North, CursorIcon::ResizeNorth),
        (_, true, _, _) => (ResizeDirection::South, CursorIcon::ResizeSouth),
        (_, _, true, _) => (ResizeDirection::West, CursorIcon::ResizeWest),
        (_, _, _, true) => (ResizeDirection::East, CursorIcon::ResizeEast),
        _ => return None,
    })
}

/// Shows the resize cursor on an edge and starts a resize drag when it is pressed there. The
/// buttons win over the edges, as in Windows, so the top right corner is theirs.
fn resize_from_edges(ctx: &egui::Context, buttons: Rect) {
    let Some(pos) = ctx.input(|i| i.pointer.hover_pos()) else {
        return;
    };
    if buttons.contains(pos) {
        return;
    }
    let Some((dir, icon)) = edge(ctx.content_rect(), pos) else {
        return;
    };
    ctx.set_cursor_icon(icon);
    if ctx.input(|i| i.pointer.primary_pressed()) {
        ctx.send_viewport_cmd(ViewportCommand::BeginResize(dir));
    }
}
