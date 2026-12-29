//! The look of the panel: colours, type, fonts, drawn stars and the buttons of the design.

use eframe::egui::{
    self, Color32, EventFilter, FontData, FontDefinitions, FontFamily, FontId, Mesh, Pos2, Rect,
    Response, Sense, Shape, Stroke, StrokeKind, Vec2, epaint::Shadow,
};
use std::sync::Arc;

pub const GROUND: Color32 = Color32::from_gray(0x14);
pub const TROUGH: Color32 = Color32::from_gray(0x14);
pub const PORTRAIT_BOX: Color32 = Color32::from_gray(0x16);
pub const PANEL: Color32 = Color32::from_gray(0x1f);
pub const PANEL_OUTLINE: Color32 = Color32::from_gray(0x2e);
pub const HOVER: Color32 = Color32::from_gray(0x2b);
pub const SELECTED_FOLDER: Color32 = Color32::from_gray(0x3d);
pub const ACTIVE_FILTER: Color32 = Color32::from_gray(0x45);
pub const ORDINARY: Color32 = Color32::from_gray(0x35);
pub const ORDINARY_HOVER: Color32 = Color32::from_gray(0x40);
pub const PRESSED: Color32 = Color32::from_gray(0x2e);
pub const MAIN_BUTTON: Color32 = Color32::from_gray(0xeb);
pub const MAIN_HOVER: Color32 = Color32::WHITE;
pub const MAIN_PRESSED: Color32 = Color32::from_gray(0xd6);
pub const BUTTON_TEXT: Color32 = Color32::from_gray(0x11);
pub const MOUNT: Color32 = Color32::from_gray(0xde);
pub const MAIN_TEXT: Color32 = Color32::from_gray(0xeb);
pub const SECONDARY: Color32 = Color32::from_gray(0xb4);
pub const KEY_ON_MAIN: Color32 = Color32::from_gray(0x5a);
pub const ARROW: Color32 = Color32::from_gray(0x96);
pub const FOCUS: Color32 = Color32::from_rgb(0x6c, 0xb4, 0xff);
/// Text selection and the text cursor. egui's defaults are blue, and blue is for focus only.
const SELECTION: Color32 = Color32::from_gray(0x5a);
const CURSOR: Color32 = Color32::from_gray(0xe6);

/// The black outline of the panel at 100%, and the shadow under it.
pub const PANEL_EDGE: Color32 = Color32::from_black_alpha(128);

/// The panel's shadow at 100%, also under the question and the dialog.
pub fn shadow() -> Shadow {
    Shadow {
        offset: [0, 10],
        blur: 36,
        spread: 0,
        color: Color32::from_black_alpha(97),
    }
}

/// Font sizes in points. Line heights and weights are set where each text is drawn.
pub const TITLE: f32 = 14.0;
pub const BODY: f32 = 13.0;
pub const SMALL: f32 = 12.0;

/// The width of one drawn star in the filter and in lines of text.
pub const STAR_WIDTH: f32 = 11.0;

/// One piece of a line: words, or that many drawn stars (never the character ★).
pub enum Seg {
    Text(String),
    Stars(u8),
}

/// Width of a line of `parts` in text of `size` points.
pub fn line_width(ctx: &egui::Context, parts: &[Seg], size: f32) -> f32 {
    parts_width(ctx, parts, &FontId::proportional(size))
}

/// Width of a line of `parts` in `font`, with stars at [`STAR_WIDTH`].
pub fn parts_width(ctx: &egui::Context, parts: &[Seg], font: &FontId) -> f32 {
    parts
        .iter()
        .map(|part| match part {
            Seg::Text(text) => text_width(ctx, text, font),
            Seg::Stars(n) => stars_width(*n, STAR_WIDTH),
        })
        .sum()
}

/// Draws a line of `parts` from `left`, centred on `y`.
pub fn draw_line(
    painter: &egui::Painter,
    left: f32,
    y: f32,
    parts: &[Seg],
    size: f32,
    colour: Color32,
) {
    draw_parts(painter, left, y, parts, &FontId::proportional(size), colour);
}

fn draw_parts(
    painter: &egui::Painter,
    left: f32,
    y: f32,
    parts: &[Seg],
    font: &FontId,
    colour: Color32,
) {
    let mut x = left;
    for part in parts {
        match part {
            Seg::Text(text) => {
                let galley = painter.layout_no_wrap(text.clone(), font.clone(), colour);
                let width = galley.size().x;
                let top = y - galley.size().y / 2.0;
                painter.galley(Pos2::new(x, top), galley, colour);
                x += width;
            }
            Seg::Stars(n) => {
                stars(painter, Pos2::new(x, y), *n, STAR_WIDTH, colour);
                x += stars_width(*n, STAR_WIDTH);
            }
        }
    }
}

/// The same line as plain text, with ★ for each star, for the tests to read.
pub fn line_text(parts: &[Seg]) -> String {
    parts
        .iter()
        .map(|part| match part {
            Seg::Text(text) => text.clone(),
            Seg::Stars(n) => "★".repeat(usize::from(*n)),
        })
        .collect()
}

/// The second family, Inter SemiBold.
pub fn semibold() -> FontFamily {
    FontFamily::Name("semibold".into())
}

/// Dark theme, grey selection, the fonts, the thin scroll bars and the grey tooltips.
pub fn install(ctx: &egui::Context) {
    ctx.set_theme(egui::ThemePreference::Dark);
    ctx.global_style_mut(|style| {
        style.visuals.selection.bg_fill = SELECTION;
        style.visuals.selection.stroke = Stroke::new(1.0, CURSOR);
        style.visuals.text_cursor.stroke = Stroke::new(2.0, CURSOR);
        style.visuals.window_fill = PANEL;
        style.visuals.window_stroke = Stroke::new(1.0, PANEL_OUTLINE);
        style.spacing.scroll = egui::style::ScrollStyle::thin();
        style.spacing.scroll.bar_width = 4.0;
        style.spacing.scroll.floating_allocated_width = 0.0;
        // No track at rest: the bar shows only while the pointer is over its area, then as a
        // thin grey handle.
        let scroll = &mut style.spacing.scroll;
        scroll.dormant_background_opacity = 0.0;
        scroll.active_background_opacity = 0.0;
        scroll.interact_background_opacity = 0.0;
        scroll.dormant_handle_opacity = 0.0;
        scroll.active_handle_opacity = 1.0;
        scroll.interact_handle_opacity = 1.0;
        style
            .text_styles
            .insert(egui::TextStyle::Body, FontId::proportional(BODY));
    });

    let mut fonts = FontDefinitions::default();
    fonts.font_data.insert(
        "inter-medium".to_owned(),
        Arc::new(FontData::from_static(include_bytes!(
            "../assets/fonts/Inter-Medium.otf"
        ))),
    );
    fonts.font_data.insert(
        "inter-semibold".to_owned(),
        Arc::new(FontData::from_static(include_bytes!(
            "../assets/fonts/Inter-SemiBold.otf"
        ))),
    );
    // The system font comes second in both families, then egui's own, so that Japanese and
    // other scripts Inter lacks still show.
    let mut system = Vec::new();
    if let Some(bytes) = system_font() {
        fonts
            .font_data
            .insert("system".to_owned(), Arc::new(FontData::from_owned(bytes)));
        system.push("system".to_owned());
    }
    let defaults = fonts
        .families
        .get(&FontFamily::Proportional)
        .cloned()
        .unwrap_or_default();
    let medium = ["inter-medium".to_owned()]
        .into_iter()
        .chain(system.clone());
    fonts.families.insert(
        FontFamily::Proportional,
        medium.chain(defaults.clone()).collect(),
    );
    let semi = ["inter-semibold".to_owned()].into_iter().chain(system);
    fonts
        .families
        .insert(semibold(), semi.chain(defaults).collect());
    ctx.set_fonts(fonts);
}

/// The system font where there is one. Empty on other systems.
fn system_font() -> Option<Vec<u8>> {
    let path = if cfg!(windows) {
        r"C:\Windows\Fonts\segoeui.ttf"
    } else if cfg!(target_os = "macos") {
        "/System/Library/Fonts/SFNS.ttf"
    } else {
        return None;
    };
    std::fs::read(path).ok()
}

/// Width of a row of `count` stars of width `size`, with a gap of `size / 11` between them.
pub fn stars_width(count: u8, size: f32) -> f32 {
    if count == 0 {
        return 0.0;
    }
    f32::from(count) * size + f32::from(count - 1) * size / 11.0
}

/// Draws `count` stars in a row, the first one starting at `left_centre.x` and centred on
/// `left_centre.y`. `size` is the width of one star. Stars are drawn as shapes, never as text,
/// so they stay crisp at any scale.
pub fn stars(painter: &egui::Painter, left_centre: Pos2, count: u8, size: f32, colour: Color32) {
    // The design's star: ten points in a 24 box, filled and stroked 1.6 round in the same colour.
    let scale = size / 24.0;
    let width = 1.6 * scale;
    let step = size + size / 11.0;
    for n in 0..count {
        let origin = Pos2::new(
            left_centre.x + f32::from(n) * step,
            left_centre.y - size / 2.0,
        );
        let points: Vec<Pos2> = STAR
            .iter()
            .map(|&(x, y)| origin + Vec2::new(x * scale, y * scale))
            .collect();
        // The fan from the centre covers the concave star with convex triangles.
        let mut mesh = Mesh::default();
        mesh.colored_vertex(origin + Vec2::new(12.0 * scale, 12.0 * scale), colour);
        for &p in &points {
            mesh.colored_vertex(p, colour);
        }
        for k in 0..10u32 {
            mesh.add_triangle(0, k + 1, (k + 1) % 10 + 1);
        }
        painter.add(Shape::mesh(mesh));
        round_stroke(painter, &points, true, width, colour);
    }
}

/// The star's points in its 24 box, from the design's path.
const STAR: [(f32, f32); 10] = [
    (12.0, 2.4),
    (14.95, 8.5),
    (21.65, 9.4),
    (16.75, 14.05),
    (17.97, 20.7),
    (12.0, 17.45),
    (6.03, 20.7),
    (7.25, 14.05),
    (2.35, 9.4),
    (9.05, 8.5),
];

/// Points along a circle arc of radius `r` about `(cx, cy)`, from `from` to `to` degrees (y
/// down), both ends included. Makes the rounded corners of the design's icons.
pub fn arc(cx: f32, cy: f32, r: f32, from: f32, to: f32) -> Vec<(f32, f32)> {
    (0..=4)
        .map(|i| {
            let a = (from + (to - from) * i as f32 / 4.0).to_radians();
            (cx + r * a.cos(), cy + r * a.sin())
        })
        .collect()
}

/// A stroke of `width` through `points`, round-joined and round-capped: segments with a dot at
/// each point, since egui's own joins are mitred.
pub fn round_stroke(
    painter: &egui::Painter,
    points: &[Pos2],
    closed: bool,
    width: f32,
    colour: Color32,
) {
    let n = points.len();
    let edges = if closed { n } else { n.saturating_sub(1) };
    for i in 0..edges {
        painter.line_segment([points[i], points[(i + 1) % n]], Stroke::new(width, colour));
    }
    for &p in points {
        painter.circle_filled(p, width / 2.0, colour);
    }
}

/// The hint for a shortcut with Ctrl (Windows) or Cmd (Mac), such as `Ctrl+Z`.
pub fn command_hint(key: &str) -> String {
    let modifier = if cfg!(target_os = "macos") {
        "Cmd"
    } else {
        "Ctrl"
    };
    format!("{modifier}+{key}")
}

/// The kinds of button in the design. Main is the one light button of a choice.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Main,
    Ordinary,
    /// No fill until it is hovered.
    Quiet,
}

/// Where a button goes: at a rect, or with a size where the layout puts it.
#[derive(Debug, Clone, Copy)]
pub enum Area {
    Rect(Rect),
    Size(Vec2),
}

impl From<Rect> for Area {
    fn from(rect: Rect) -> Self {
        Self::Rect(rect)
    }
}

impl From<Vec2> for Area {
    fn from(size: Vec2) -> Self {
        Self::Size(size)
    }
}

/// A button 8 points round, with its text `pad` in from the left and the key hint `pad` in from
/// the right. Its id is its text, so it keeps its focus and press when it moves.
/// It shows hover, pressed and keyboard focus.
pub fn button(
    ui: &mut egui::Ui,
    area: impl Into<Area>,
    text: &str,
    hint: Option<&str>,
    kind: Kind,
    pad: f32,
) -> Response {
    button_line(ui, area, &[Seg::Text(text.to_owned())], hint, kind, pad)
}

/// A button whose label is a line of `parts`, so that its stars are drawn. Otherwise as
/// [`button`]. A disabled ui (see `Ui::add_enabled_ui`) dims it and it takes no hover or focus.
pub fn button_line(
    ui: &mut egui::Ui,
    area: impl Into<Area>,
    parts: &[Seg],
    hint: Option<&str>,
    kind: Kind,
    pad: f32,
) -> Response {
    let (rect, response) = match area.into() {
        // The id is the text, not the place: a button that moves keeps its focus and press.
        Area::Rect(rect) => (
            rect,
            ui.interact(rect, ui.scope_id().with(line_text(parts)), Sense::click()),
        ),
        Area::Size(size) => ui.allocate_exact_size(size, Sense::click()),
    };
    let down = response.is_pointer_button_down_on();
    let hover = response.hovered();
    let fill = match (kind, down, hover) {
        (Kind::Main, true, _) => MAIN_PRESSED,
        (Kind::Main, _, true) => MAIN_HOVER,
        (Kind::Main, ..) => MAIN_BUTTON,
        (Kind::Ordinary, true, _) => PRESSED,
        (Kind::Ordinary, _, true) => ORDINARY_HOVER,
        (Kind::Ordinary, ..) => ORDINARY,
        (Kind::Quiet, true, _) => PRESSED,
        (Kind::Quiet, _, true) => HOVER,
        (Kind::Quiet, ..) => Color32::TRANSPARENT,
    };
    let painter = ui.painter();
    painter.rect_filled(rect, 8.0, fill);

    let (family, colour, key) = if kind == Kind::Main {
        (semibold(), BUTTON_TEXT, KEY_ON_MAIN)
    } else {
        (FontFamily::Proportional, MAIN_TEXT, SECONDARY)
    };
    let y = rect.center().y;
    draw_parts(
        painter,
        rect.left() + pad,
        y,
        parts,
        &FontId::new(BODY, family),
        colour,
    );
    if let Some(hint) = hint {
        let hint = painter.layout_no_wrap(hint.to_owned(), FontId::proportional(SMALL), key);
        let x = rect.right() - pad - hint.size().x;
        painter.galley(Pos2::new(x, y - hint.size().y / 2.0), hint, key);
    }
    focus(ui, &response, rect, 8.0);
    response
}

/// The keyboard focus outline, 2 points just inside the edge. Drawn only when the keyboard
/// moved the focus here, and the arrow keys stay with the photo rather than move the focus.
pub fn focus(ui: &egui::Ui, response: &Response, rect: Rect, radius: f32) {
    if !response.has_focus() {
        return;
    }
    let arrows = EventFilter {
        horizontal_arrows: true,
        vertical_arrows: true,
        ..Default::default()
    };
    ui.ctx()
        .memory_mut(|m| m.set_focus_lock_filter(response.id, arrows));
    if response.focused_via() != Some(egui::FocusDirection::None) {
        ui.painter()
            .rect_stroke(rect, radius, Stroke::new(2.0, FOCUS), StrokeKind::Inside);
    }
}

/// Width of `text` in `font`, in points.
pub fn text_width(ctx: &egui::Context, text: &str, font: &FontId) -> f32 {
    ctx.fonts_mut(|f| {
        f.layout_no_wrap(text.to_owned(), font.clone(), Color32::WHITE)
            .size()
            .x
    })
}

/// `text` if it fits `width`, else the start cut with `…` so that the end stays readable.
pub fn cut_start(ctx: &egui::Context, text: &str, font: &FontId, width: f32) -> String {
    if text_width(ctx, text, font) <= width {
        return text.to_owned();
    }
    let starts: Vec<usize> = text.char_indices().map(|(i, _)| i).skip(1).collect();
    for from in starts {
        let cut = format!("…{}", &text[from..]);
        if text_width(ctx, &cut, font) <= width {
            return cut;
        }
    }
    "…".to_owned()
}

/// `text` if it fits `width`, else the end cut with `…`.
pub fn cut_end(ctx: &egui::Context, text: &str, font: &FontId, width: f32) -> String {
    if text_width(ctx, text, font) <= width {
        return text.to_owned();
    }
    let ends: Vec<usize> = text.char_indices().map(|(i, _)| i).rev().collect();
    for end in ends {
        let cut = format!("{}…", &text[..end]);
        if text_width(ctx, &cut, font) <= width {
            return cut;
        }
    }
    "…".to_owned()
}

/// `name` if it fits `width`. Otherwise it is cut in the middle with `…`, and its trailing
/// digits (the number) are kept, so `DSC_0420` stays readable in a long name.
pub fn cut_middle(ctx: &egui::Context, name: &str, font: &FontId, width: f32) -> String {
    if text_width(ctx, name, font) <= width {
        return name.to_owned();
    }
    let split = name
        .char_indices()
        .rev()
        .take_while(|(_, c)| c.is_ascii_digit())
        .last()
        .map_or(name.len(), |(i, _)| i);
    let (head, tail) = name.split_at(split);
    let ends: Vec<usize> = head
        .char_indices()
        .map(|(i, _)| i)
        .rev()
        .chain([0])
        .collect();
    for end in ends {
        let cut = format!("{}…{tail}", &head[..end]);
        if text_width(ctx, &cut, font) <= width {
            return cut;
        }
    }
    format!("…{tail}")
}
