//! What appears over the photo: the question at the end of a pass, and the two dialogs. The short
//! messages are in the panel; `Message` only keeps their time.

use crate::cull::Culler;
use crate::picks::check_name;
use crate::theme::{self, BODY, Kind, MAIN_TEXT, SECONDARY, SMALL, Seg, TITLE};
use eframe::egui::{
    self, Align, Align2, Color32, FontFamily, FontId, Frame, Key, Layout, Margin, Order, Rect,
    Sense, Stroke, TextEdit, Vec2, pos2, vec2,
};
use std::path::PathBuf;
use std::time::Duration;

/// The question's bar: 56 high, its bottom 24 above the window's bottom, padded 20 and 12.
const BAR_HEIGHT: f32 = 56.0;
const BAR_BOTTOM: f32 = 24.0;
const BAR_RADIUS: f32 = 14.0;
const BAR_LEFT: f32 = 20.0;
const BAR_RIGHT: f32 = 12.0;
const AFTER_TEXT: f32 = 16.0;
const GAP: f32 = 8.0;
/// Buttons are 32 high, with their text and key hint 12 in.
const BUTTON_HEIGHT: f32 = 32.0;
const BUTTON_PAD: f32 = 12.0;
/// The Move dialog is 400 wide, with 20 of padding on each side.
const DIALOG_WIDTH: f32 = 400.0;
const DIALOG_PAD: f32 = 20.0;
const DIALOG_RADIUS: u8 = 12;
/// The rest of the window goes under black at 40%.
const SCRIM: u8 = 102;

/// The size of a button with `label` and an optional key hint 8 after it.
fn button_size(ctx: &egui::Context, label: &str, hint: Option<&str>, main: bool) -> Vec2 {
    let family = if main {
        theme::semibold()
    } else {
        FontFamily::Proportional
    };
    let mut width = theme::text_width(ctx, label, &FontId::new(BODY, family)) + 2.0 * BUTTON_PAD;
    if let Some(hint) = hint {
        width += GAP + theme::text_width(ctx, hint, &FontId::proportional(SMALL));
    }
    vec2(width, BUTTON_HEIGHT)
}

/// The size of a button whose label is a line of `parts`, padded as [`button_size`].
fn line_button_size(ctx: &egui::Context, parts: &[Seg], main: bool) -> Vec2 {
    let family = if main {
        theme::semibold()
    } else {
        FontFamily::Proportional
    };
    let width = theme::parts_width(ctx, parts, &FontId::new(BODY, family)) + 2.0 * BUTTON_PAD;
    vec2(width, BUTTON_HEIGHT)
}

/// One button of the question: its label, its key hint, and what it does.
#[derive(Clone)]
struct Choice {
    label: String,
    hint: &'static str,
    kind: Kind,
    action: PromptAction,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PromptAction {
    NextPass,
    MovePicks,
    Export,
    Close,
}

/// The question's line and its buttons, worded as in the design. It always counts the next star
/// level, one above [`Culler::min_stars`], among the photos of the whole folder.
fn question(culler: &Culler, export: bool) -> (Vec<Seg>, Vec<Choice>) {
    let next = culler.min_stars() + 1;
    let mut line = vec![Seg::Text("That was the last photo.".to_owned())];
    let mut choices = Vec::new();
    if next <= 5 {
        let count = culler.count(next);
        let (number, verb) = if count == 1 {
            ("1".to_owned(), "has")
        } else {
            (count.to_string(), "have")
        };
        if count == 0 {
            line.push(Seg::Text(" None have ".to_owned()));
        } else {
            line.push(Seg::Text(format!(" {number} of them {verb} ")));
            choices.push(Choice {
                label: format!("Go through the {count}"),
                hint: "Enter",
                kind: Kind::Main,
                action: PromptAction::NextPass,
            });
        }
        line.push(Seg::Stars(next));
        line.push(Seg::Text(".".to_owned()));
    }
    if culler.count(1) > 0 {
        let kind = if choices.is_empty() {
            Kind::Main
        } else {
            Kind::Ordinary
        };
        choices.push(Choice {
            label: "Move picks".to_owned(),
            hint: "M",
            kind,
            action: PromptAction::MovePicks,
        });
        if export {
            choices.push(Choice {
                label: "Export to Resolve".to_owned(),
                hint: "E",
                kind: Kind::Ordinary,
                action: PromptAction::Export,
            });
        }
    }
    choices.push(Choice {
        label: "Close".to_owned(),
        hint: "Esc",
        kind: Kind::Quiet,
        action: PromptAction::Close,
    });
    (line, choices)
}

/// The question as plain text, with ★ for each star, for the tests to read.
pub fn question_text(culler: &Culler) -> String {
    theme::line_text(&question(culler, false).0)
}

/// The end-of-pass question, floating over the photo at the bottom of `area`, the free part of the
/// window. Returns the button that was clicked; the caller handles Enter, M and Esc.
///
/// - One bar with the line in main text and the stars drawn. At five stars only the first
///   sentence stays.
/// - `Move picks` is there when any photo has a star, and `Export to Resolve` too with `export`.
/// - The key hints go first when the bar would be wider than `area` less 8 on each side, and the
///   first sentence next.
pub fn pass_ended(
    ui: &mut egui::Ui,
    area: Rect,
    culler: &Culler,
    export: bool,
) -> Option<PromptAction> {
    let ctx = ui.ctx().clone();
    let (mut line, choices) = question(culler, export);
    let width = |line: &[Seg], hints: bool| {
        let text = theme::line_width(&ctx, line, TITLE);
        let buttons: f32 = choices
            .iter()
            .map(|c| {
                let hint = hints.then_some(c.hint);
                button_size(&ctx, &c.label, hint, c.kind == Kind::Main).x
            })
            .sum();
        BAR_LEFT + text + AFTER_TEXT + buttons + GAP * (choices.len() - 1) as f32 + BAR_RIGHT
    };
    let room = area.width() - 2.0 * GAP;
    let hints = width(&line, true) <= room;
    if width(&line, hints) > room && line.len() > 1 {
        line.remove(0);
        if let Some(Seg::Text(first)) = line.first_mut() {
            *first = first.trim_start().to_owned();
        }
    }
    let text = theme::line_width(&ctx, &line, TITLE);
    let width = width(&line, hints);
    // Centred, but never under the panel: the left edge stays 8 inside the free area.
    let left = (area.center().x - width / 2.0).max(area.left() + GAP);
    let bar = Rect::from_min_size(
        pos2(left, area.bottom() - BAR_BOTTOM - BAR_HEIGHT),
        vec2(width, BAR_HEIGHT),
    );

    let painter = ui.painter();
    painter.add(theme::shadow().as_shape(bar, BAR_RADIUS));
    painter.rect_filled(bar, BAR_RADIUS, theme::PANEL);
    painter.rect_stroke(
        bar,
        BAR_RADIUS,
        Stroke::new(1.0, theme::PANEL_OUTLINE),
        egui::StrokeKind::Inside,
    );
    painter.rect_stroke(
        bar,
        BAR_RADIUS,
        Stroke::new(0.5, theme::PANEL_EDGE),
        egui::StrokeKind::Outside,
    );
    let y = bar.center().y;
    theme::draw_line(painter, bar.left() + BAR_LEFT, y, &line, TITLE, MAIN_TEXT);
    // Clicks on the bar itself never reach the photo under it.
    ui.interact(
        bar,
        ui.scope_id().with("question"),
        Sense::CLICK | Sense::DRAG,
    );

    // Own id scope, so that a button with the same words elsewhere (Move picks) keeps its id.
    ui.push_id("question", |ui| {
        let mut clicked = None;
        let mut x = bar.left() + BAR_LEFT + text + AFTER_TEXT;
        for choice in &choices {
            let hint = hints.then_some(choice.hint);
            let size = button_size(&ctx, &choice.label, hint, choice.kind == Kind::Main);
            let rect = Rect::from_min_size(pos2(x, y - BUTTON_HEIGHT / 2.0), size);
            let response = theme::button(ui, rect, &choice.label, hint, choice.kind, BUTTON_PAD);
            if response.clicked() {
                clicked = Some(choice.action);
            }
            x += size.x + GAP;
        }
        clicked
    })
    .inner
}

/// A message after a move, such as `Moved 4 photos to Picks.` It goes on its own after
/// [`Message::STAYS`]. Errors have no time: they stay until they are closed.
pub struct Message {
    text: String,
    undo: bool,
    /// Seconds shown so far, without the time the pointer was over it.
    age: f64,
    /// The time of the last frame, and whether the pointer was over the message then.
    last: Option<(f64, bool)>,
}

impl Message {
    /// How long a message after a move stays. The time stands still while the pointer is over it.
    pub const STAYS: Duration = Duration::from_secs(10);

    /// With an Undo button when `undo` is true.
    pub fn new(text: impl Into<String>, undo: bool) -> Self {
        Self {
            text: text.into(),
            undo,
            age: 0.0,
            last: None,
        }
    }

    pub fn text(&self) -> &str {
        &self.text
    }

    pub fn undo(&self) -> bool {
        self.undo
    }

    /// Called once a frame with whether the pointer is over the message. Returns true when the
    /// message's time is up, and asks for the frame that will show that.
    pub fn expired(&mut self, ctx: &egui::Context, over: bool) -> bool {
        let now = ctx.input(|i| i.time);
        if let Some((last, was_over)) = self.last
            && !was_over
        {
            self.age += (now - last).max(0.0);
        }
        self.last = Some((now, over));
        if !self.undo {
            return false;
        }
        let left = Self::STAYS.saturating_sub(Duration::from_secs_f64(self.age));
        ctx.request_repaint_after(left);
        left.is_zero()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MoveAction {
    Cancel,
    /// Move the photos with at least `min_stars` stars.
    Move {
        min_stars: u8,
        subfolder: String,
    },
}

/// The dialog behind the M key.
pub struct MoveDialog {
    folder: PathBuf,
    name: String,
    min_stars: u8,
    /// The highest star level in the folder, the last one offered.
    top: u8,
    /// Why the last move failed. Shown in place of the summary until something changes.
    failure: Option<String>,
    /// The Move button takes the focus on the first frame only.
    focus_move: bool,
}

impl MoveDialog {
    /// `folder` is the open folder. Starts on the level of the active filter, or on the highest
    /// rating in the folder when the filter is All or has no photos. The name starts as `Picks`.
    pub fn new(folder: PathBuf, culler: &Culler) -> Self {
        let (min_stars, top) = start_levels(culler);
        Self {
            folder,
            name: "Picks".to_string(),
            min_stars,
            top,
            failure: None,
            focus_move: true,
        }
    }

    /// Draws the dialog in the middle of the window, over everything, and keeps clicks from
    /// reaching what is behind it. Returns what the user chose.
    ///
    /// - The Move button has the focus at first, so Enter moves. Enter in the name field moves
    ///   too, Esc cancels, and Tab stays inside the dialog.
    /// - Star levels go from 1 to the highest rating in the folder, each with its count.
    /// - The summary counts one XMP file per photo, because every photo with stars has one.
    /// - A name that [`crate::picks::check_name`] refuses turns the Move button off, and the
    ///   reason takes the place of the summary.
    pub fn show(&mut self, ctx: &egui::Context, culler: &Culler) -> Option<MoveAction> {
        let mut action = None;
        if ctx.input(|i| i.key_pressed(Key::Escape)) {
            action = Some(MoveAction::Cancel);
        }
        let n = culler.count(self.min_stars);
        let other = culler.count(0) - n;
        let invalid = check_name(&self.name).err().map(|e| format!("{e:#}"));
        modal(ctx, |ui| {
            self.body(ui, culler, n, other, invalid.as_deref(), &mut action);
        });
        action
    }

    /// Shows why the move failed in place of the summary, until the user changes something.
    pub fn failed(&mut self, reason: String) {
        self.failure = Some(reason);
    }

    fn body(
        &mut self,
        ui: &mut egui::Ui,
        culler: &Culler,
        n: usize,
        other: usize,
        invalid: Option<&str>,
        action: &mut Option<MoveAction>,
    ) {
        ui.label(dialog_text("Move picks to a subfolder", TITLE, MAIN_TEXT));
        ui.add_space(14.0);
        ui.label(dialog_text("Photos to move", SMALL, SECONDARY));
        if level_buttons(ui, culler, self.top, &mut self.min_stars) {
            self.failure = None;
        }
        ui.add_space(14.0);
        ui.label(dialog_text("Subfolder name", SMALL, SECONDARY));
        Frame::new()
            .fill(theme::GROUND)
            .stroke(Stroke::new(1.0, theme::PANEL_OUTLINE))
            .corner_radius(4)
            .inner_margin(Margin::symmetric(10, 0))
            .show(ui, |ui| {
                let field = ui.add_sized(
                    [ui.available_width(), BUTTON_HEIGHT],
                    TextEdit::singleline(&mut self.name)
                        .id(egui::Id::unique("move_name"))
                        .frame(Frame::NONE)
                        .align(Align2::LEFT_CENTER)
                        .text_color(MAIN_TEXT),
                );
                if field.changed() {
                    self.failure = None;
                }
                if field.lost_focus()
                    && ui.input(|i| i.key_pressed(Key::Enter))
                    && invalid.is_none()
                    && n > 0
                {
                    *action = Some(self.move_action());
                }
            });
        ui.add_space(14.0);

        let summary = self.summary(n, other);
        let shown = match (&self.failure, invalid) {
            (Some(failure), _) => failure.clone(),
            (None, Some(reason)) => reason.to_string(),
            (None, None) => summary,
        };
        ui.label(dialog_text(&shown, BODY, MAIN_TEXT));
        ui.add_space(18.0);

        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            ui.spacing_mut().item_spacing.x = GAP;
            let enabled = invalid.is_none() && n > 0;
            let label = format!("Move {n}");
            let size = button_size(ui.ctx(), &label, None, true);
            // Disabled while it cannot move: dimmed, no hover, and no Tab stop.
            let moved = ui
                .add_enabled_ui(enabled, |ui| {
                    theme::button(ui, size, &label, None, Kind::Main, BUTTON_PAD)
                })
                .inner;
            if self.focus_move && enabled {
                moved.request_focus();
                self.focus_move = false;
            }
            if moved.clicked() && enabled {
                *action = Some(self.move_action());
            }
            let cancel = button_size(ui.ctx(), "Cancel", None, false);
            if theme::button(ui, cancel, "Cancel", None, Kind::Ordinary, BUTTON_PAD).clicked() {
                *action = Some(MoveAction::Cancel);
            }
        });
    }

    fn move_action(&self) -> MoveAction {
        MoveAction::Move {
            min_stars: self.min_stars,
            subfolder: self.name.clone(),
        }
    }

    fn summary(&self, n: usize, other: usize) -> String {
        let photos = if n == 1 {
            "1 NEF and 1 XMP file".to_string()
        } else {
            format!("{n} NEFs and {n} XMP files")
        };
        let path = self.folder.join(&self.name);
        let rest = match other {
            0 => String::new(),
            1 => " The other 1 stays where it is.".to_string(),
            _ => format!(" The other {other} stay where they are."),
        };
        format!("{photos} go to {}.{rest}", path.display())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExportAction {
    Cancel,
    /// Export the photos with at least this many stars. The folder is asked for next.
    Export(u8),
}

/// The dialog behind the E key.
pub struct ExportDialog {
    min_stars: u8,
    top: u8,
    /// Why the export cannot start, in place of the explanation until something changes.
    failure: Option<String>,
    /// Resolve is being asked, or the folder: the main button waits.
    waiting: bool,
    focus: bool,
}

impl ExportDialog {
    /// Starts on the same level as [`MoveDialog::new`].
    pub fn new(culler: &Culler) -> Self {
        let (min_stars, top) = start_levels(culler);
        Self {
            min_stars,
            top,
            failure: None,
            waiting: false,
            focus: true,
        }
    }

    /// The main button does nothing until [`Self::failed`].
    pub fn wait(&mut self) {
        self.waiting = true;
        self.failure = None;
    }

    /// The main button works again. `reason` is shown until something changes.
    pub fn failed(&mut self, reason: Option<String>) {
        self.waiting = false;
        self.focus = true;
        self.failure = reason;
    }

    /// Draws the dialog as [`MoveDialog::show`] does. The main button has the focus at first.
    pub fn show(&mut self, ctx: &egui::Context, culler: &Culler) -> Option<ExportAction> {
        let mut action = None;
        if ctx.input(|i| i.key_pressed(Key::Escape)) {
            action = Some(ExportAction::Cancel);
        }
        modal(ctx, |ui| {
            ui.label(dialog_text("Export to Resolve", TITLE, MAIN_TEXT));
            ui.add_space(14.0);
            ui.label(dialog_text("Photos to export", SMALL, SECONDARY));
            ui.add_enabled_ui(!self.waiting, |ui| {
                if level_buttons(ui, culler, self.top, &mut self.min_stars) {
                    self.failure = None;
                }
            });
            ui.add_space(14.0);
            let n = culler.count(self.min_stars);
            let (are, them) = if n == 1 {
                ("photo is", "it")
            } else {
                ("photos are", "them")
            };
            let text = self.failure.clone().unwrap_or_else(|| {
                format!(
                    "{n} {are} copied to a new folder, in a place you choose next. Resolve then \
                     opens {them} in a new project. The originals stay where they are."
                )
            });
            ui.label(dialog_text(&text, BODY, MAIN_TEXT));
            ui.add_space(18.0);
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = GAP;
                let label = "Choose folder…";
                let size = button_size(ui.ctx(), label, None, true);
                let enabled = n > 0 && !self.waiting;
                let button = ui
                    .add_enabled_ui(enabled, |ui| {
                        theme::button(ui, size, label, None, Kind::Main, BUTTON_PAD)
                    })
                    .inner;
                if self.focus && enabled {
                    button.request_focus();
                    self.focus = false;
                }
                if button.clicked() && enabled {
                    action = Some(ExportAction::Export(self.min_stars));
                }
                let cancel = button_size(ui.ctx(), "Cancel", None, false);
                if theme::button(ui, cancel, "Cancel", None, Kind::Ordinary, BUTTON_PAD).clicked() {
                    action = Some(ExportAction::Cancel);
                }
            });
        });
        action
    }
}

/// The star level a dialog starts on, and the highest one it offers: the level of the active
/// filter, or the highest rating in the folder when the filter is All or has no photos.
fn start_levels(culler: &Culler) -> (u8, u8) {
    let top = (1..=5).rev().find(|&n| culler.count(n) > 0).unwrap_or(1);
    let filter = culler.min_stars();
    if filter > 0 && culler.count(filter) > 0 {
        (filter, top)
    } else {
        (top, top)
    }
}

/// A card in the middle of the window, over a dark layer that keeps clicks from what is behind.
fn modal(ctx: &egui::Context, body: impl FnOnce(&mut egui::Ui)) {
    let screen = ctx.content_rect();
    egui::Area::new(egui::Id::unique("move_scrim"))
        .order(Order::Foreground)
        .fade_in(false)
        .fixed_pos(screen.min)
        .show(ctx, |ui| {
            ui.painter()
                .rect_filled(screen, 0.0, Color32::from_black_alpha(SCRIM));
            ui.allocate_rect(screen, Sense::click_and_drag());
        });
    let card = egui::Area::new(egui::Id::unique("move_card"))
        .order(Order::Foreground)
        .fade_in(false)
        .anchor(Align2::CENTER_CENTER, Vec2::ZERO)
        .show(ctx, |ui| {
            Frame::new()
                .fill(theme::HOVER)
                .corner_radius(DIALOG_RADIUS)
                .inner_margin(Margin::same(20))
                .shadow(theme::shadow())
                .show(ui, |ui| {
                    ui.set_max_width(DIALOG_WIDTH - 2.0 * DIALOG_PAD);
                    body(ui);
                });
        });
    ctx.memory_mut(|m| m.set_modal_layer(card.response.layer_id));
}

/// A button for each star level up to `top`, with its count. Returns whether one was clicked.
fn level_buttons(ui: &mut egui::Ui, culler: &Culler, top: u8, min_stars: &mut u8) -> bool {
    let mut clicked = false;
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = GAP;
        for level in 1..=top {
            let parts = [
                Seg::Stars(level),
                Seg::Text(format!(" {}", culler.count(level))),
            ];
            let chosen = level == *min_stars;
            let kind = if chosen { Kind::Main } else { Kind::Ordinary };
            let size = line_button_size(ui.ctx(), &parts, chosen);
            if theme::button_line(ui, size, &parts, None, kind, BUTTON_PAD).clicked() {
                *min_stars = level;
                clicked = true;
            }
        }
    });
    clicked
}

/// A line of text in the dialog, in the theme's type.
fn dialog_text(text: &str, size: f32, colour: Color32) -> egui::RichText {
    egui::RichText::new(text)
        .font(FontId::proportional(size))
        .color(colour)
}
