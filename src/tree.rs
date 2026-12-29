//! The folder tree on the left. Everything that reads a disk happens on a background thread,
//! so a slow or sleeping drive never freezes the window.

use crate::library;
use crate::theme;
use eframe::egui::{
    self, Color32, EventFilter, FontId, Key, Pos2, Rect, Sense, Stroke, StrokeKind, Vec2,
    text::LayoutJob,
};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread;
use std::time::{Duration, Instant};

/// Height of a row, the gap under it, and the extra space above each drive after the first.
const ROW: f32 = 28.0;
const GAP: f32 = 1.0;
const DRIVE_GAP: f32 = 10.0;
/// Each level in moves in by this much, up to [`MOST_LEVELS`] levels.
const INDENT: f32 = 8.0;
const MOST_LEVELS: usize = 6;
/// The arrow is 14 wide at 2 from the row's left edge; a drive's icon is 15 wide.
const ARROW: f32 = 14.0;
const ARROW_AT: f32 = 2.0;
const DRIVE_ICON: f32 = 15.0;
const RADIUS: f32 = 7.0;
const ROOTS_EVERY: Duration = Duration::from_secs(2);

const HOVERED: Color32 = Color32::from_rgb(0x2b, 0x2b, 0x2b);
const SELECTED: Color32 = theme::SELECTED_FOLDER;
const TEXT: Color32 = theme::MAIN_TEXT;
const DIM: Color32 = theme::SECONDARY;
const FOCUS: Color32 = theme::FOCUS;

#[derive(Clone)]
enum Listing {
    Read { folders: Vec<PathBuf>, nefs: usize },
    Failed,
}

enum Msg {
    Roots(Vec<PathBuf>),
    Listed(PathBuf, u64, Listing),
}

pub struct Tree {
    roots: Vec<PathBuf>,
    roots_at: Option<Instant>,
    roots_busy: bool,
    listings: HashMap<PathBuf, Listing>,
    /// Folders being read, with the generation that may still deliver them.
    pending: HashMap<PathBuf, u64>,
    next_gen: u64,
    expanded: HashSet<PathBuf>,
    /// A folder clicked before its listing arrived; acted on when it does.
    waiting: Option<PathBuf>,
    /// The `open` of the last frame, so that a change of folder forgets `waiting`.
    last_open: Option<PathBuf>,
    revealed: Option<PathBuf>,
    /// The folder the last click handed back. When it becomes the open folder, the tree does
    /// not scroll to it, because the user is already looking at it.
    clicked: Option<PathBuf>,
    /// The open folder to scroll to, once: when it changed by some other means than a click.
    reveal: Option<PathBuf>,
    /// How many rows the last frame drew.
    rows_drawn: usize,
    keyboard: bool,
    tx: Sender<Msg>,
    rx: Receiver<Msg>,
    ctx: Option<egui::Context>,
}

impl Default for Tree {
    fn default() -> Self {
        Self::new()
    }
}

impl Tree {
    pub fn new() -> Self {
        let (tx, rx) = mpsc::channel();
        Self {
            roots: Vec::new(),
            roots_at: None,
            roots_busy: false,
            listings: HashMap::new(),
            pending: HashMap::new(),
            next_gen: 0,
            expanded: HashSet::new(),
            waiting: None,
            last_open: None,
            revealed: None,
            clicked: None,
            reveal: None,
            rows_drawn: 0,
            keyboard: false,
            tx,
            rx,
            ctx: None,
        }
    }

    /// Draws the tree. Returns the folder the user clicked to open, which directly contains
    /// NEF files. `open` is the folder that is open now; it is highlighted, and the first time
    /// it is shown the folders above it are expanded.
    ///
    /// - The top level is [`crate::library::roots`], read again every 2 seconds, so a memory
    ///   card appears and disappears by itself.
    /// - A folder that directly contains NEF files has brighter text and its number of NEFs at
    ///   the right. Other folders are dimmer, without a number.
    /// - Clicking a folder with NEFs returns it, the open folder included, so that the panel
    ///   can show its photos. Clicking one without expands or collapses it. Clicking the arrow column of a folder with
    ///   subfolders expands or collapses it, even when it has NEFs and is not opened. A click
    ///   on a folder whose listing has not arrived yet is acted on when it arrives.
    /// - A folder that cannot be read stays in the tree. Clicking it returns it, so that the
    ///   photo area can say why.
    pub fn show(&mut self, ui: &mut egui::Ui, open: Option<&Path>) -> Option<PathBuf> {
        let ctx = ui.ctx().clone();
        self.ctx = Some(ctx.clone());
        self.drain();

        if !self.roots_busy && self.roots_at.is_none_or(|at| at.elapsed() >= ROOTS_EVERY) {
            self.read_roots();
        }
        ctx.request_repaint_after(ROOTS_EVERY);

        let (pressed, tab) = ctx.input(|i| (i.pointer.any_pressed(), i.key_pressed(Key::Tab)));
        if pressed {
            self.keyboard = false;
        } else if tab {
            self.keyboard = true;
        }

        if let Some(open) = open
            && self.revealed.as_deref() != Some(open)
        {
            for above in open.ancestors().skip(1) {
                self.expand(above.to_path_buf());
            }
            self.revealed = Some(open.to_path_buf());
        }

        // A click remembered from before the listing arrived. The user's latest wish wins:
        // a different open folder forgets it.
        if open != self.last_open.as_deref() {
            self.waiting = None;
            self.last_open = open.map(Path::to_path_buf);
            // A folder the user clicked is already in view; any other change scrolls once.
            // Either way an older wish to scroll is dropped.
            self.reveal = if open == self.clicked.as_deref() {
                None
            } else {
                self.last_open.clone()
            };
            self.clicked = None;
        }
        let mut resolved = None;
        if let Some(path) = self.waiting.clone()
            && self.listings.contains_key(&path)
        {
            self.waiting = None;
            resolved = self.act_on_click(path);
        }

        let mut rows = Vec::new();
        for root in &self.roots {
            push_rows(&self.listings, &self.expanded, root, 0, &mut rows);
        }
        // Scrolls once to the revealed folder, and keeps the wish until its row exists. The
        // offset waits until the list is as long as in the frame before: the scroll area clamps
        // to that frame's length, and an offset past it would spring back with momentum.
        let steady = self.rows_drawn == rows.len();
        self.rows_drawn = rows.len();
        // The row is listed but the list is still changing: draw once more. Nothing else asks
        // for a frame, so without this the offset would wait for the next mouse movement.
        let listed = self
            .reveal
            .as_ref()
            .is_some_and(|r| rows.iter().any(|(p, _)| p == r));
        if listed && !steady {
            ui.ctx().request_repaint();
        }
        let reveal_at = self
            .reveal
            .as_ref()
            .filter(|_| steady)
            .and_then(|r| rows.iter().position(|(p, _)| p == r));
        if reveal_at.is_some() {
            self.reveal = None;
        }

        ui.spacing_mut().item_spacing.y = 0.0;
        // Rows are placed by hand, because drives have extra space above them.
        let tops = row_tops(&rows);
        let total = tops.last().map_or(0.0, |top| top + ROW);
        let view = ui.available_height();
        let mut wanted = Vec::new();
        let (mut row_click, mut arrow_click) = (None, None);
        let mut scroll = egui::ScrollArea::vertical().auto_shrink([false, false]);
        if let Some(i) = reveal_at {
            // Clamped to the list, so the offset is already right in the frame it is drawn.
            let most = (total - view).max(0.0);
            let offset = tops[i] + ROW / 2.0 - view / 2.0;
            scroll = scroll.vertical_scroll_offset(offset.clamp(0.0, most));
        }
        scroll.show(ui, |ui| {
            let (area, _) =
                ui.allocate_exact_size(egui::vec2(ui.available_width(), total), Sense::hover());
            for (i, (path, depth)) in rows.iter().enumerate() {
                let rect = Rect::from_min_size(
                    area.min + Vec2::new(0.0, tops[i]),
                    Vec2::new(area.width(), ROW),
                );
                let listing = self.listings.get(path);
                if ui.is_rect_visible(rect) && listing.is_none() && !self.pending.contains_key(path)
                {
                    wanted.push(path.clone());
                }
                let drive = *depth == 0;
                let row = self.row(ui, rect, path, *depth, drive, listing, open);
                if row.arrow {
                    arrow_click = Some(path.clone());
                } else if row.clicked {
                    row_click = Some(path.clone());
                }
            }
        });

        for folder in wanted {
            self.request(folder);
        }
        // Any click in the tree is the latest wish, so an earlier unread click is forgotten.
        if row_click.is_some() || arrow_click.is_some() {
            self.waiting = None;
            resolved = None;
        }
        if let Some(path) = arrow_click {
            self.toggle(&path);
        }
        let clicked = row_click.and_then(|path| self.act_on_click(path));
        let result = resolved.or(clicked);
        self.clicked = result.clone();
        result
    }

    /// Reads `folder` again and expands it, after photos were moved in or out of it, so that
    /// a new subfolder such as `Picks` shows at once.
    pub fn refresh(&mut self, folder: &Path) {
        self.expand(folder.to_path_buf());
    }

    /// Acts on a click: a folder that has NEFs, or cannot be read, is returned to be opened,
    /// the open folder included (the panel then shows its photos). Any other folder expands or
    /// collapses. A folder whose listing has not arrived is remembered until it does.
    fn act_on_click(&mut self, path: PathBuf) -> Option<PathBuf> {
        let Some(listing) = self.listings.get(&path) else {
            self.waiting = Some(path);
            return None;
        };
        let opens = match listing {
            Listing::Read { nefs, .. } => *nefs > 0,
            Listing::Failed => true,
        };
        if opens {
            return Some(path);
        }
        self.toggle(&path);
        None
    }

    fn toggle(&mut self, path: &Path) {
        if !self.expanded.remove(path) {
            self.expand(path.to_path_buf());
        }
    }

    /// Expands `path` and reads it again in the background. Its old content stays visible
    /// until the new listing arrives.
    fn expand(&mut self, path: PathBuf) {
        self.expanded.insert(path.clone());
        self.request(path);
    }

    /// Draws one row in `rect`, unless it is off screen. The arrow column of a folder with
    /// subfolders is its own button.
    #[allow(clippy::too_many_arguments)]
    fn row(
        &self,
        ui: &mut egui::Ui,
        rect: Rect,
        path: &Path,
        depth: usize,
        drive: bool,
        listing: Option<&Listing>,
        open: Option<&Path>,
    ) -> RowOutcome {
        // Depth too: home can be a root and also a folder inside /, one path on two rows.
        let id = ui.scope_id().with(depth).with(path);
        let resp = ui.interact(rect, id, Sense::click());
        if resp.has_focus() {
            ui.memory_mut(|m| {
                m.set_focus_lock_filter(
                    id,
                    EventFilter {
                        horizontal_arrows: true,
                        vertical_arrows: true,
                        ..Default::default()
                    },
                )
            });
        }
        if !ui.is_rect_visible(rect) {
            return RowOutcome {
                clicked: false,
                arrow: false,
            };
        }

        let (nefs, folders) = match listing {
            Some(Listing::Read { folders, nefs }) => (*nefs, folders.len()),
            _ => (0, 0),
        };
        let painter = ui.painter();
        if open == Some(path) {
            painter.rect_filled(rect, RADIUS, SELECTED);
        } else if resp.hovered() {
            painter.rect_filled(rect, RADIUS, HOVERED);
        }

        // The drive and its top folders start at the same x; each deeper level moves in.
        let level = depth.saturating_sub(1).min(MOST_LEVELS) as f32;
        let arrow_left = rect.left() + ARROW_AT + level * INDENT;
        let mut arrow_clicked = false;
        if folders > 0 {
            let column = Rect::from_min_max(
                Pos2::new(arrow_left, rect.top()),
                Pos2::new(arrow_left + ARROW, rect.bottom()),
            );
            arrow_clicked = ui
                .interact(column, id.with("arrow"), Sense::CLICK)
                .clicked();
            let expanded = self.expanded.contains(path);
            arrow(
                painter,
                Pos2::new(arrow_left + ARROW / 2.0, rect.center().y),
                expanded,
            );
        }
        let mut left = arrow_left + ARROW;
        if drive {
            // The design's drive: a rounded outline 7.2 high with a dot, in a 16 box of 15 points.
            let at = Pos2::new(left + 2.0 + DRIVE_ICON / 2.0, rect.center().y);
            let scale = DRIVE_ICON / 16.0;
            let origin = at - Vec2::splat(8.0 * scale);
            let mut outline = theme::arc(3.55, 6.3, 1.9, 180.0, 270.0);
            outline.extend(theme::arc(12.45, 6.3, 1.9, 270.0, 360.0));
            outline.extend(theme::arc(12.45, 9.7, 1.9, 0.0, 90.0));
            outline.extend(theme::arc(3.55, 9.7, 1.9, 90.0, 180.0));
            let outline: Vec<Pos2> = outline
                .into_iter()
                .map(|(x, y)| origin + Vec2::new(x, y) * scale)
                .collect();
            theme::round_stroke(painter, &outline, true, 1.3 * scale, DIM);
            painter.circle_filled(origin + Vec2::new(11.6, 8.0) * scale, 0.65 * scale, DIM);
            left += 2.0 + DRIVE_ICON + 6.0 - 2.0;
        } else {
            left += 2.0;
        }
        let font = FontId::proportional(theme::BODY);
        let colour = if nefs > 0 { TEXT } else { DIM };
        let name = path
            .file_name()
            .unwrap_or(path.as_os_str())
            .to_string_lossy()
            .into_owned();

        let mut right = rect.right() - 6.0;
        if nefs > 0 {
            let count = painter.layout_no_wrap(nefs.to_string(), font.clone(), TEXT);
            right -= count.size().x;
            painter.galley(
                Pos2::new(right, rect.center().y - count.size().y / 2.0),
                count,
                TEXT,
            );
            right -= 8.0;
        }
        let mut job = LayoutJob::simple(name.clone(), font, colour, (right - left).max(0.0));
        job.wrap.max_rows = 1;
        job.wrap.break_anywhere = true;
        job.wrap.overflow_character = Some('…');
        let galley = painter.layout_job(job);
        // A cut name shows whole when hovered.
        let resp = if galley.elided {
            resp.on_hover_text(name)
        } else {
            resp
        };
        let y = rect.center().y - galley.size().y / 2.0;
        painter.galley(Pos2::new(left, y), galley, colour);

        if resp.has_focus() && self.keyboard {
            painter.rect_stroke(rect, RADIUS, Stroke::new(2.0, FOCUS), StrokeKind::Inside);
        }

        RowOutcome {
            clicked: resp.clicked(),
            arrow: arrow_clicked,
        }
    }

    /// The NEF files directly in `folder`, if its listing has arrived.
    pub fn count(&self, folder: &Path) -> Option<usize> {
        match self.listings.get(folder) {
            Some(Listing::Read { nefs, .. }) => Some(*nefs),
            _ => None,
        }
    }

    /// Takes in whatever the background threads have sent since the last frame.
    fn drain(&mut self) {
        while let Ok(msg) = self.rx.try_recv() {
            match msg {
                Msg::Roots(roots) => {
                    self.roots_busy = false;
                    if roots != self.roots {
                        self.prune(&roots);
                        self.roots = roots;
                    }
                }
                Msg::Listed(path, ticket, listing) => {
                    if self.pending.get(&path) == Some(&ticket) {
                        self.pending.remove(&path);
                        self.listings.insert(path, listing);
                    }
                }
            }
        }
    }

    /// Forgets folders on a card or drive that has gone, so they are read again when it returns.
    fn prune(&mut self, roots: &[PathBuf]) {
        let keep = |path: &PathBuf| roots.iter().any(|root| path.starts_with(root));
        self.listings.retain(|path, _| keep(path));
        self.pending.retain(|path, _| keep(path));
        self.expanded.retain(keep);
        if self.waiting.as_ref().is_some_and(|path| !keep(path)) {
            self.waiting = None;
        }
    }

    fn read_roots(&mut self) {
        self.roots_busy = true;
        self.roots_at = Some(Instant::now());
        let tx = self.tx.clone();
        let ctx = self.ctx.clone();
        thread::spawn(move || {
            let _ = tx.send(Msg::Roots(library::roots()));
            if let Some(ctx) = ctx {
                ctx.request_repaint();
            }
        });
    }

    fn request(&mut self, folder: PathBuf) {
        self.next_gen += 1;
        let ticket = self.next_gen;
        self.pending.insert(folder.clone(), ticket);
        let tx = self.tx.clone();
        let ctx = self.ctx.clone();
        thread::spawn(move || {
            let listing = list(&folder);
            let _ = tx.send(Msg::Listed(folder, ticket, listing));
            if let Some(ctx) = ctx {
                ctx.request_repaint();
            }
        });
    }
}

#[derive(Default)]
struct RowOutcome {
    clicked: bool,
    arrow: bool,
}

fn list(folder: &Path) -> Listing {
    match (library::list_folders(folder), library::list_nefs(folder)) {
        (Ok(folders), Ok(nefs)) => Listing::Read {
            folders,
            nefs: nefs.len(),
        },
        _ => Listing::Failed,
    }
}

/// The rows to draw, top to bottom: each folder, then its subfolders if it is expanded.
fn push_rows(
    listings: &HashMap<PathBuf, Listing>,
    expanded: &HashSet<PathBuf>,
    path: &Path,
    depth: usize,
    rows: &mut Vec<(PathBuf, usize)>,
) {
    rows.push((path.to_path_buf(), depth));
    if expanded.contains(path)
        && let Some(Listing::Read { folders, .. }) = listings.get(path)
    {
        for folder in folders {
            push_rows(listings, expanded, folder, depth + 1, rows);
        }
    }
}

/// The y of each row's top: rows are one gap apart, and each drive after the first has extra
/// space above it.
fn row_tops(rows: &[(PathBuf, usize)]) -> Vec<f32> {
    let mut y = 0.0;
    let mut tops = Vec::with_capacity(rows.len());
    for (i, (_, depth)) in rows.iter().enumerate() {
        if *depth == 0 && i > 0 {
            y += DRIVE_GAP;
        }
        tops.push(y);
        y += ROW + GAP;
    }
    tops
}

/// The design's chevron, 14 points of its 16 box, centred on `centre`: pointing right when
/// collapsed, down when expanded.
fn arrow(painter: &egui::Painter, centre: Pos2, expanded: bool) {
    let points: &[(f32, f32)] = if expanded {
        &[(4.6, 6.3), (8.0, 9.7), (11.4, 6.3)]
    } else {
        &[(6.3, 4.6), (9.7, 8.0), (6.3, 11.4)]
    };
    let scale = ARROW / 16.0;
    let origin = centre - Vec2::splat(8.0 * scale);
    let points: Vec<Pos2> = points
        .iter()
        .map(|&(x, y)| origin + Vec2::new(x, y) * scale)
        .collect();
    theme::round_stroke(painter, &points, false, 1.3, theme::ARROW);
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Draws one frame and says whether it asked for another at once.
    fn frame(ctx: &egui::Context, tree: &mut Tree, open: &Path) -> bool {
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(240.0, 300.0),
            )),
            ..Default::default()
        };
        let mut output = ctx.run_ui(input, |ui| {
            tree.show(ui, Some(open));
        });
        output.textures_delta.clear();
        output
            .viewport_output
            .get(&egui::ViewportId::ROOT)
            .is_some_and(|v| v.repaint_delay.is_zero())
    }

    fn read(folders: Vec<PathBuf>) -> Listing {
        Listing::Read { folders, nefs: 0 }
    }

    #[test]
    fn the_frame_that_lists_the_reveal_row_asks_for_another_and_the_wish_ends_once_scrolled() {
        // Nothing here is read from disk or by a thread, so no other frame can ask for one.
        let root = PathBuf::from("/tree-unit/root");
        let zz = root.join("zz");
        let x = zz.join("x");
        let aa: Vec<PathBuf> = (0..60).map(|i| root.join(format!("aa{i:02}"))).collect();
        let mut tree = Tree::new();
        tree.roots = vec![root.clone()];
        tree.roots_at = Some(Instant::now());
        tree.revealed = Some(x.clone());
        tree.expanded.insert(root.clone());
        tree.expanded.insert(zz.clone());
        let mut below_root = aa.clone();
        below_root.push(zz.clone());
        tree.listings.insert(root.clone(), read(below_root));
        tree.listings.insert(zz.clone(), read(Vec::new()));
        for folder in &aa {
            tree.listings.insert(folder.clone(), read(Vec::new()));
        }
        tree.reveal = Some(x.clone());
        let ctx = egui::Context::default();
        let mut quiet = 0;
        for _ in 0..3000 {
            quiet = if frame(&ctx, &mut tree, &x) {
                0
            } else {
                quiet + 1
            };
            if quiet >= 20 {
                break;
            }
        }
        assert!(
            quiet >= 20,
            "the tree kept asking for frames before the test began"
        );
        assert!(
            tree.reveal.is_some(),
            "the reveal is over before its row exists"
        );

        // The row appears in this frame, and the list changes length: it must ask for another.
        tree.listings.insert(zz.clone(), read(vec![x.clone()]));
        tree.listings.insert(x.clone(), read(Vec::new()));
        assert!(
            frame(&ctx, &mut tree, &x),
            "the frame that listed the reveal's row asked for no further frame"
        );
        assert!(
            tree.reveal.is_some(),
            "the reveal scrolled before the list was steady"
        );

        // The next frame sees the list as it was, and scrolls. Then no frame is wanted.
        frame(&ctx, &mut tree, &x);
        assert!(
            tree.reveal.is_none(),
            "the reveal did not scroll in the steady frame"
        );
        let mut quiet = 0;
        for _ in 0..3000 {
            quiet = if frame(&ctx, &mut tree, &x) {
                0
            } else {
                quiet + 1
            };
            if quiet >= 20 {
                break;
            }
        }
        assert!(
            quiet >= 20,
            "the tree kept asking for frames after it had scrolled"
        );
    }
}

#[cfg(test)]
mod drive_tests {
    use super::*;

    /// Only the top level is a drive: the gap above a drive comes with depth 0, not with the path.
    #[test]
    fn only_depth_zero_rows_get_the_drive_gap() {
        let rows = [
            (PathBuf::from("/"), 0),
            (PathBuf::from("/home"), 1),
            (PathBuf::from("/card"), 0),
        ];
        assert_eq!(
            row_tops(&rows),
            vec![0.0, ROW + GAP, 2.0 * (ROW + GAP) + DRIVE_GAP]
        );
    }
}
