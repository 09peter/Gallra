//! The panel: the column at the left of the window. Above, the photo's name and details and
//! the button of the open folder. Below, either the filmstrip with its filter, Move picks and
//! messages, or the folder tree.

use crate::cull::Culler;
use crate::decode::Shot;
use crate::filmstrip::Filmstrip;
use crate::loader::Slot;
use crate::theme::{self, Kind, MAIN_TEXT, SECONDARY};
use crate::tree::Tree;
use crate::window;
use eframe::egui::{
    self, Align2, Color32, FontId, Rect, Sense, Stroke, StrokeKind, TextureId, UiBuilder, pos2,
    text::LayoutJob, text::TextFormat, vec2,
};
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// The panel is 184 wide, 8 points in from the window's left, top and bottom.
const WIDTH: f32 = 184.0;
const MARGIN: f32 = 8.0;
const RADIUS: f32 = 12.0;
/// The content is 168 wide, 8 in from the panel; text is 6 in from the content.
const CONTENT: f32 = 168.0;
const TEXT_INSET: f32 = 6.0;
/// Panel buttons have their text and hint 8 in.
const PAD: f32 = 8.0;
/// The folder button's `F` is 6 in.
const KEY_INSET: f32 = 6.0;
/// The photo's free area starts here: the panel, and 8 points of gap.
const FREE_LEFT: f32 = 200.0;
const FADE_SECONDS: f64 = 0.12;
const MESSAGE_LINE: f32 = 20.0;
const FILTER_ROW: f32 = 28.0;
const FILTER_PAD: f32 = 2.0;

/// The window's y of the panel's first row, the name: the panel's margin plus `t`, which is 12 on
/// Windows and 42 on a Mac, where the window buttons take the top row. Everything in the panel
/// below it is measured from here, not from the panel.
fn first_row() -> f32 {
    MARGIN
        + if cfg!(target_os = "macos") {
            42.0
        } else {
            12.0
        }
}

/// What the panel shows this frame.
pub struct State<'a> {
    pub folder: Option<&'a Path>,
    /// `None` while a folder is being read, or none is open.
    pub culler: Option<&'a Culler>,
    /// The details of the photo on screen, once it is ready.
    pub shot: Option<&'a Shot>,
    pub message: Option<Note<'a>>,
    /// The photo runs under the panel (100%), so it gets its shadow.
    pub lifted: bool,
}

pub struct Note<'a> {
    pub text: &'a str,
    /// Offers Undo; otherwise the message has Close.
    pub undo: bool,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Action {
    Select(usize),
    Filter(u8),
    MovePicks,
    Open(PathBuf),
    Undo,
    CloseNote,
    /// The folder button was clicked. What that does is the app's to decide, since it depends on
    /// the message on screen.
    Folders,
}

#[derive(Default)]
pub struct Panel {
    /// The folder tree is showing, not the filmstrip.
    folders: bool,
    /// A folder is open, as the last frame saw it. Without one the folders show.
    open: bool,
    /// A swap is cross-fading; `fade_from` is the time its first frame was drawn.
    swapping: bool,
    fade_from: Option<f64>,
    tree: Tree,
    strip: Filmstrip,
    /// Where the message was drawn this frame, if it was.
    note: Option<Rect>,
}

impl Panel {
    /// The panel's place in a window.
    pub fn rect(window: Rect) -> Rect {
        Rect::from_min_size(
            window.min + vec2(MARGIN, MARGIN),
            vec2(WIDTH, window.height() - 2.0 * MARGIN),
        )
    }

    /// The part of the window that nothing covers: from x 200 to the right edge, and from below
    /// the window buttons, which `window::buttons` says how high are.
    pub fn free(window: Rect) -> Rect {
        let top = window::buttons(window).height();
        Rect::from_min_max(pos2(FREE_LEFT, window.top() + top), window.max)
    }

    /// Draws the panel in `ui`, which covers the whole window, and returns what the user chose.
    pub fn show(
        &mut self,
        ui: &mut egui::Ui,
        state: &State,
        thumbnail: impl Fn(&Path) -> Slot<TextureId>,
    ) -> Option<Action> {
        let rect = Self::rect(ui.max_rect());
        let ctx = ui.ctx().clone();
        self.open = state.folder.is_some();
        if !self.open {
            self.folders = true;
            self.swapping = false;
        }
        // A message pushes the filmstrip up, so it shows the filmstrip.
        if state.message.is_some() {
            self.folders = false;
        }
        self.note = None;
        let t = first_row();
        let mut action = None;

        if state.lifted {
            ui.painter().add(theme::shadow().as_shape(rect, RADIUS));
        }
        ui.painter().rect_filled(rect, RADIUS, theme::PANEL);
        ui.painter().rect_stroke(
            rect,
            RADIUS,
            Stroke::new(1.0, theme::PANEL_OUTLINE),
            StrokeKind::Inside,
        );
        if state.lifted {
            ui.painter().rect_stroke(
                rect,
                RADIUS,
                Stroke::new(0.5, theme::PANEL_EDGE),
                StrokeKind::Outside,
            );
        }

        // Every click on the panel stops here, so none reaches the photo under it. Added first,
        // so the controls drawn over it take their own clicks.
        // Not focusable, so that Tab does not stop on it.
        ui.interact(
            rect,
            ui.scope_id().with("panel body"),
            Sense::CLICK | Sense::DRAG,
        );
        // The empty top of the panel moves the window.
        let grab = Rect::from_min_max(rect.min, pos2(rect.right(), t + 68.0));
        let grab = ui.interact(
            grab,
            ui.scope_id().with("panel top"),
            Sense::CLICK | Sense::DRAG,
        );
        window::drag(&grab);

        let left = rect.left() + MARGIN;
        let text_left = left + TEXT_INSET;
        let text_right = left + CONTENT - TEXT_INSET;
        let small = FontId::proportional(theme::SMALL);
        let width = |text: &Option<String>| {
            text.as_ref()
                .map_or(0.0, |t| theme::text_width(&ctx, t, &small))
        };

        // The photo's name at the left, its position at the right. The position counts the
        // photos the filter shows, which are those with at least the filter's stars.
        let culler = state.culler;
        // An open folder with no photos left reads `0 of 0`.
        let position = culler.and_then(|c| match c.position() {
            Some(pos) => Some(format!("{} of {}", pos + 1, c.count(c.min_stars()))),
            None => (c.count(0) == 0).then(|| "0 of 0".to_owned()),
        });
        if let Some(photo) = culler.and_then(|c| c.current()) {
            let stem = photo
                .path
                .file_stem()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned();
            let font = FontId::new(theme::TITLE, theme::semibold());
            let room = CONTENT - 2.0 * TEXT_INSET - width(&position) - 8.0;
            let name = theme::cut_middle(&ctx, &stem, &font, room);
            // The line is 20 high, so the name's line box is centred on t + 10.
            let mut job = LayoutJob::single_section(name, TextFormat::simple(font, MAIN_TEXT));
            job.sections[0].format.line_height = Some(20.0);
            let galley = ui.painter().layout_job(job);
            ui.painter().galley(pos2(text_left, t), galley, MAIN_TEXT);
        }
        if let Some(text) = position {
            ui.painter().text(
                pos2(text_right, t + 10.0),
                Align2::RIGHT_CENTER,
                text,
                small.clone(),
                SECONDARY,
            );
        }

        // Focal length, aperture and ISO spread across the row; date and time under them.
        if let Some(shot) = state.shot {
            let focal = shot.focal_mm.map(|f| format!("{f:.0} mm"));
            let aperture = shot.aperture.map(|a| format!("f/{a}"));
            let iso = shot.iso.map(|i| format!("ISO {i}"));
            let (date, time) = match shot.date.as_deref().and_then(|d| d.split_once(' ')) {
                Some((d, t)) => (Some(d.to_owned()), Some(t.to_owned())),
                None => (shot.date.clone(), None),
            };
            // Aperture sits midway between the focal length and ISO, whatever their widths.
            let middle = (text_left + width(&focal) + text_right - width(&iso)) / 2.0;
            let row = t + 32.0;
            detail(ui, pos2(text_left, row), Align2::LEFT_CENTER, focal);
            detail(ui, pos2(middle, row), Align2::CENTER_CENTER, aperture);
            detail(ui, pos2(text_right, row), Align2::RIGHT_CENTER, iso);
            let row = t + 50.0;
            detail(ui, pos2(text_left, row), Align2::LEFT_CENTER, date);
            detail(ui, pos2(text_right, row), Align2::RIGHT_CENTER, time);
        }

        // The folder button: the folder's name, or the folder icon. The back arrow shows while
        // the folders show over an open folder.
        let button = Rect::from_min_size(pos2(left, t + 68.0), vec2(CONTENT, 32.0));
        let resp = ui.interact(button, ui.scope_id().with("folder button"), Sense::click());
        let resp = match state.folder {
            Some(folder) => resp.on_hover_text(folder.display().to_string()),
            None => resp,
        };
        let back = self.folders && state.folder.is_some();
        let fill = if self.folders || resp.hovered() {
            theme::HOVER
        } else {
            Color32::TRANSPARENT
        };
        ui.painter().rect_filled(button, 8.0, fill);
        let icon = Rect::from_min_size(button.min + vec2(7.0, 8.0), vec2(16.0, 16.0));
        if back {
            back_arrow(ui.painter(), icon, theme::MAIN_TEXT);
        } else {
            folder_icon(ui.painter(), icon);
        }
        let label_left = button.left() + 29.5;
        let key_width = theme::text_width(&ctx, "F", &small);
        let room = button.right() - KEY_INSET - key_width - 8.0 - label_left;
        let name_font = FontId::proportional(theme::BODY);
        let parent_has_photos = state
            .folder
            .and_then(Path::parent)
            .is_some_and(|parent| self.tree.count(parent).is_some_and(|n| n > 0));
        let job = folder_label(&ctx, state.folder, room, &name_font, parent_has_photos);
        let galley = ui.painter().layout_job(job);
        ui.painter().galley(
            pos2(label_left, button.center().y - galley.size().y / 2.0),
            galley,
            MAIN_TEXT,
        );
        ui.painter().text(
            pos2(button.right() - KEY_INSET, button.center().y),
            Align2::RIGHT_CENTER,
            "F",
            small,
            SECONDARY,
        );
        theme::focus(ui, &resp, button, 8.0);
        if resp.clicked() && state.folder.is_some() {
            action = Some(Action::Folders);
        }

        // The filmstrip view and the folder view cross-fade on a swap; the one that is going
        // away takes no input.
        let alpha = self.fade(&ctx);
        let (strip_op, tree_op) = match (self.swapping, self.folders) {
            (false, false) => (1.0, 0.0),
            (false, true) => (0.0, 1.0),
            (true, false) => (alpha, 1.0 - alpha),
            (true, true) => (1.0 - alpha, alpha),
        };
        let bottom = rect.bottom() - MARGIN;
        if tree_op > 0.0 {
            let body = Rect::from_min_max(pos2(left, t + 110.0), pos2(left + CONTENT, bottom));
            let mut child = ui.new_child(UiBuilder::new().max_rect(body));
            child.multiply_opacity(tree_op);
            if !self.folders {
                child.disable();
            }
            if let Some(clicked) = self.tree.show(&mut child, state.folder) {
                self.folders = false;
                if Some(clicked.as_path()) != state.folder {
                    action = Some(Action::Open(clicked));
                }
            }
        }
        if strip_op > 0.0 {
            let zone = Rect::from_min_max(pos2(left, t + 106.0), pos2(left + CONTENT, bottom));
            let mut child = ui.new_child(UiBuilder::new().max_rect(zone));
            child.multiply_opacity(strip_op);
            if self.folders {
                child.disable();
            }
            action = action.or(self.strip_view(&mut child, state, culler, &thumbnail));
        }
        action
    }

    /// The filmstrip view below the folder button: the filter, the filmstrip, the message and
    /// Move picks, in that order for the keyboard. `ui` covers the panel from the filter down to
    /// its bottom margin.
    fn strip_view(
        &mut self,
        ui: &mut egui::Ui,
        state: &State,
        culler: Option<&Culler>,
        thumbnail: &impl Fn(&Path) -> Slot<TextureId>,
    ) -> Option<Action> {
        let mut action = None;
        let zone = ui.max_rect();
        let (left, right, bottom) = (zone.left(), zone.right(), zone.bottom());

        // The filter sits at the top of the zone, the filmstrip below it.
        let mut filter_bottom = zone.top();
        if let Some(c) = culler.filter(|c| c.count(0) > 0) {
            let levels = top_level(c);
            let height = if levels > 2 {
                2.0 * FILTER_ROW + 2.0 * FILTER_PAD
            } else {
                30.0
            };
            let trough = Rect::from_min_size(pos2(left, zone.top()), vec2(CONTENT, height));
            filter_bottom = trough.bottom();
            if let Some(n) = filter(ui, trough, c, levels) {
                action = Some(Action::Filter(n));
            }
        }

        // Rects first: Move picks sits 8 above the bottom margin, the message 4 above it, and
        // the filmstrip ends above whichever is the lowest.
        let move_picks = culler
            .is_some_and(|c| c.count(1) > 0)
            .then(|| Rect::from_min_size(pos2(left, bottom - 32.0), vec2(CONTENT, 32.0)));
        let mut strip_end = move_picks.map_or(bottom, |at| at.top() - 8.0);
        let note = state.message.as_ref().map(|note| {
            let below = move_picks.map_or(bottom, |at| at.top() - 4.0);
            let galley = note_text(ui, note.text);
            let button = Rect::from_min_size(pos2(left, below - 32.0), vec2(CONTENT, 32.0));
            let text_top = button.top() - 10.0 - galley.size().y;
            strip_end = text_top - 10.0;
            (note, button, galley, text_top)
        });

        if let Some(c) = culler {
            let strip = Rect::from_min_max(
                pos2(left, filter_bottom + 8.0),
                pos2(right, strip_end.max(filter_bottom + 8.0)),
            );
            let mut child = ui.new_child(UiBuilder::new().max_rect(strip));
            if let Some(pos) = self.strip.show(&mut child, c, thumbnail) {
                action = Some(Action::Select(pos));
            }
        }
        if let Some((note, button, galley, text_top)) = note {
            self.note = Some(Rect::from_min_max(
                pos2(left, text_top - 6.0),
                pos2(right, button.bottom()),
            ));
            let (label, hint) = if note.undo {
                ("Undo", theme::command_hint("Z"))
            } else {
                ("Close", "Esc".to_owned())
            };
            if theme::button(ui, button, label, Some(&hint), Kind::Ordinary, PAD).clicked() {
                action = Some(if note.undo {
                    Action::Undo
                } else {
                    Action::CloseNote
                });
            }
            ui.painter()
                .galley(pos2(left + TEXT_INSET, text_top), galley, MAIN_TEXT);
        }
        if let Some(at) = move_picks {
            let picked = theme::button(ui, at, "Move picks", Some("M"), Kind::Ordinary, PAD);
            action = action.or(picked.clicked().then_some(Action::MovePicks));
        }
        action
    }

    /// Opacity of the view that shows after a swap; 1 when nothing is changing. Asks for a
    /// frame while the cross-fade runs and for no other reason.
    fn fade(&mut self, ctx: &egui::Context) -> f32 {
        if !self.swapping {
            return 1.0;
        }
        let now = ctx.input(|i| i.time);
        let from = *self.fade_from.get_or_insert(now);
        let t = ((now - from) / FADE_SECONDS).clamp(0.0, 1.0) as f32;
        if t >= 1.0 {
            self.swapping = false;
            self.fade_from = None;
            1.0
        } else {
            ctx.request_repaint();
            t
        }
    }

    pub fn folders_shown(&self) -> bool {
        self.folders
    }

    /// F, or the folder button: swaps the filmstrip and the folders, with a 120 ms cross-fade.
    /// Nothing happens without an open folder.
    pub fn swap(&mut self) {
        if !self.open {
            return;
        }
        self.folders = !self.folders;
        self.swapping = true;
        self.fade_from = None;
    }

    /// The folders, for a folder that is gone.
    pub fn show_folders(&mut self) {
        self.folders = true;
        self.swapping = false;
        self.fade_from = None;
    }

    /// Whether the pointer is over the message, which keeps it from going away.
    pub fn note_hovered(&self, ctx: &egui::Context) -> bool {
        match (self.note, ctx.pointer_hover_pos()) {
            (Some(note), Some(pos)) => note.contains(pos),
            _ => false,
        }
    }

    /// Back to the filmstrip, after a rating or a move to another photo.
    pub fn show_photos(&mut self) {
        self.folders = false;
        self.swapping = false;
        self.fade_from = None;
    }

    /// Reads a folder of the tree again.
    pub fn refresh(&mut self, folder: &Path) {
        self.tree.refresh(folder);
    }
}

/// The highest star level that has a photo, or 0.
fn top_level(culler: &Culler) -> u8 {
    (1..=5).rev().find(|&n| culler.count(n) > 0).unwrap_or(0)
}

/// The filter: `All` and one button per star level. With one or two levels it is one row, the
/// levels with drawn stars. With three or more, two rows of three, the levels above the highest
/// rating left empty and each level drawn as its number and a star. Returns the chosen level.
fn filter(ui: &mut egui::Ui, trough: Rect, culler: &Culler, top: u8) -> Option<u8> {
    ui.painter().rect_filled(trough, 8.0, theme::TROUGH);
    let inner = trough.shrink(FILTER_PAD);
    let two_rows = top > 2;
    let cells: Vec<(u8, Rect)> = if two_rows {
        let width = inner.width() / 3.0;
        (0..=5u8)
            .filter(|&n| n == 0 || n <= top)
            .map(|n| {
                let (col, row) = (f32::from(n % 3), f32::from(n / 3));
                let at = inner.min + vec2(col * width, row * FILTER_ROW);
                (n, Rect::from_min_size(at, vec2(width, FILTER_ROW)))
            })
            .collect()
    } else {
        let width = inner.width() / f32::from(top + 1);
        (0..=top)
            .map(|n| {
                let at = inner.min + vec2(f32::from(n) * width, 0.0);
                (n, Rect::from_min_size(at, vec2(width, inner.height())))
            })
            .collect()
    };
    let font = FontId::proportional(theme::SMALL);
    let mut chosen = None;
    for (n, cell) in cells {
        let active = culler.min_stars() == n;
        let resp = ui.interact(cell, ui.scope_id().with(("filter", n)), Sense::click());
        let painter = ui.painter();
        if active {
            painter.rect_filled(cell, 6.0, theme::ACTIVE_FILTER);
        }
        let ink = if active { MAIN_TEXT } else { SECONDARY };
        let count = count_text(culler.count(n));
        let label = if n == 0 {
            format!("All {count}")
        } else {
            count
        };
        let label = painter.layout_no_wrap(label, font.clone(), ink);
        let digit =
            (n > 0 && two_rows).then(|| painter.layout_no_wrap(n.to_string(), font.clone(), ink));
        let lead = match (n, &digit) {
            (0, _) => 0.0,
            (_, Some(d)) => d.size().x + 2.0 + theme::STAR_WIDTH + 4.0,
            _ => theme::stars_width(n, theme::STAR_WIDTH) + 4.0,
        };
        let mut x = cell.center().x - (lead + label.size().x) / 2.0;
        let y = cell.center().y;
        match digit {
            Some(d) => {
                let width = d.size().x;
                painter.galley(pos2(x, y - d.size().y / 2.0), d, ink);
                x += width + 2.0;
                theme::stars(painter, pos2(x, y), 1, theme::STAR_WIDTH, ink);
                x += theme::STAR_WIDTH + 4.0;
            }
            None if n > 0 => {
                theme::stars(painter, pos2(x, y), n, theme::STAR_WIDTH, ink);
                x += lead;
            }
            None => {}
        }
        painter.galley(pos2(x, y - label.size().y / 2.0), label, ink);
        theme::focus(ui, &resp, cell, 6.0);
        if resp.clicked() {
            chosen = Some(n);
        }
    }
    chosen
}

/// `10000` and up reads `12k`.
fn count_text(count: usize) -> String {
    if count >= 10_000 {
        format!("{}k", count / 1000)
    } else {
        count.to_string()
    }
}

/// The text of the folder button: a subfolder of a photo folder reads `parent\name`, the parent
/// in secondary text and cut at its start; the folder's own name is main text and has priority.
fn folder_label(
    ctx: &egui::Context,
    folder: Option<&Path>,
    room: f32,
    font: &FontId,
    parent_has_photos: bool,
) -> LayoutJob {
    let mut job = LayoutJob::default();
    let Some(folder) = folder else {
        job.append(
            "No folder open",
            0.0,
            TextFormat::simple(font.clone(), MAIN_TEXT),
        );
        return job;
    };
    let name = folder.file_name().unwrap_or(folder.as_os_str());
    let own = theme::cut_end(ctx, &name.to_string_lossy(), font, room);
    let parent = folder.parent().and_then(Path::file_name);
    if let (true, Some(parent)) = (parent_has_photos, parent) {
        let sep = std::path::MAIN_SEPARATOR;
        let left = room - theme::text_width(ctx, &format!("{own}{sep}"), font);
        let shown = theme::cut_start(ctx, &parent.to_string_lossy(), font, left.max(0.0));
        job.append(
            &format!("{shown}{sep}"),
            0.0,
            TextFormat::simple(font.clone(), SECONDARY),
        );
    }
    job.append(&own, 0.0, TextFormat::simple(font.clone(), MAIN_TEXT));
    job
}

/// A detail line: secondary text, left, centre or right of `at`, when there is one.
fn detail(ui: &egui::Ui, at: egui::Pos2, align: Align2, text: Option<String>) {
    if let Some(text) = text {
        ui.painter().text(
            at,
            align,
            text,
            FontId::proportional(theme::SMALL),
            SECONDARY,
        );
    }
}

/// The message's text, wrapped to the panel's text width.
fn note_text(ui: &egui::Ui, text: &str) -> Arc<egui::Galley> {
    let width = CONTENT - 2.0 * TEXT_INSET;
    let mut job = LayoutJob::simple(
        text.to_owned(),
        FontId::proportional(theme::BODY),
        MAIN_TEXT,
        width,
    );
    job.sections[0].format.line_height = Some(MESSAGE_LINE);
    ui.painter().layout_job(job)
}

/// The design's folder outline, in its 16 box, drawn at `rect`.
fn folder_icon(painter: &egui::Painter, rect: Rect) {
    let mut p = theme::arc(3.3, 4.6, 1.5, 180.0, 270.0);
    p.extend([(6.2, 3.1), (7.8, 4.9), (12.7, 4.9)]);
    p.extend(theme::arc(12.7, 6.4, 1.5, 270.0, 360.0));
    p.extend(theme::arc(12.7, 11.4, 1.5, 0.0, 90.0));
    p.extend(theme::arc(3.3, 11.4, 1.5, 90.0, 180.0));
    icon_stroke(painter, rect, &p, true, SECONDARY);
}

/// The design's back arrow, in its 16 box, drawn at `rect`.
fn back_arrow(painter: &egui::Painter, rect: Rect, colour: Color32) {
    icon_stroke(
        painter,
        rect,
        &[(9.7, 3.8), (5.5, 8.0), (9.7, 12.2)],
        false,
        colour,
    );
}

/// Strokes 1.3 round points given in a 16 box, placed at `rect`.
fn icon_stroke(
    painter: &egui::Painter,
    rect: Rect,
    points: &[(f32, f32)],
    closed: bool,
    colour: Color32,
) {
    let points: Vec<egui::Pos2> = points
        .iter()
        .map(|&(x, y)| rect.min + egui::vec2(x, y) * (rect.width() / 16.0))
        .collect();
    theme::round_stroke(painter, &points, closed, 1.3, colour);
}
#[cfg(test)]
mod label_tests {
    use super::*;

    /// The folder button's text: the parent in secondary text, the folder's own name in main.
    #[test]
    fn the_parent_is_secondary_and_the_own_name_main() {
        let ctx = egui::Context::default();
        let input = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(400.0, 300.0))),
            ..Default::default()
        };
        let mut out = ctx.run_ui(input, |_| {
            let font = FontId::proportional(theme::BODY);
            let folder = Path::new("/card/Coast/Picks");
            let sep = std::path::MAIN_SEPARATOR;

            let job = folder_label(&ctx, Some(folder), 150.0, &font, true);
            let parts: Vec<(&str, Color32)> = job
                .sections
                .iter()
                .map(|s| {
                    (
                        &job.text[s.byte_range.start.0..s.byte_range.end.0],
                        s.format.color,
                    )
                })
                .collect();
            assert_eq!(parts.len(), 2, "parent and own name");
            assert_eq!(parts[0].1, SECONDARY);
            assert!(
                parts[0].0.ends_with(sep),
                "the separator goes with the parent"
            );
            assert!(parts[0].0.contains("Coast"));
            assert_eq!(parts[1], ("Picks", MAIN_TEXT));

            // Without photos in the parent, only the own name shows.
            let job = folder_label(&ctx, Some(folder), 150.0, &font, false);
            assert_eq!(job.text, "Picks");
            assert_eq!(job.sections.len(), 1);
            assert_eq!(job.sections[0].format.color, MAIN_TEXT);

            let job = folder_label(&ctx, None, 150.0, &font, false);
            assert_eq!(job.text, "No folder open");
        });
        out.textures_delta.clear();
    }
}
