//! The filmstrip: photo frames one under another, each with its name and stars under the
//! thumbnail. The panel around it holds the filter, Move picks and the messages.

use crate::cull::Culler;
use crate::loader::Slot;
use crate::theme::{self, HOVER, MOUNT, PANEL, PORTRAIT_BOX, SECONDARY, SMALL};
use eframe::egui::{
    self, Align2, Color32, FontId, Mesh, Pos2, Rect, Sense, Shape, TextureId, Vec2,
};
use std::path::{Path, PathBuf};

/// Width of a frame, and the one-row pitch from one frame to the next (frame and 5 points).
pub const WIDTH: f32 = 168.0;
const FRAME: Vec2 = egui::vec2(WIDTH, 134.0);
const PITCH: f32 = 139.0;
const RADIUS: f32 = 8.0;
/// The thumbnail, at 6, 6 in the frame: 156 by 104, square corners.
const THUMB_AT: Vec2 = egui::vec2(6.0, 6.0);
const THUMB: Vec2 = egui::vec2(156.0, 104.0);
/// The row of name and stars, 16 high, at y 113.
const NAME_Y: f32 = 113.0;
const NAME_ROW: f32 = 16.0;
const STAR: f32 = 11.0;
const NAME_INK: Color32 = Color32::from_gray(0x11);
/// The height of the fade at the top and bottom of the strip, where frames go on.
const FADE: f32 = 16.0;

#[derive(Default)]
pub struct Filmstrip {
    /// The photo, its place and the view height the column last centred on.
    centred: Option<(PathBuf, usize, f32)>,
}

impl Filmstrip {
    /// Fills `ui` with the frames of `culler.showing()` and returns the position of the photo
    /// the user clicked. `thumbnail` is asked only for photos that are visible.
    pub fn show(
        &mut self,
        ui: &mut egui::Ui,
        culler: &Culler,
        thumbnail: impl Fn(&Path) -> Slot<TextureId>,
    ) -> Option<usize> {
        let mut clicked = None;
        let photos = culler.showing();
        let current = culler.position();
        let height = ui.available_height();

        ui.spacing_mut().item_spacing.y = 0.0;
        let mut scroll = egui::ScrollArea::vertical().auto_shrink([false, false]);
        if let Some(pos) = current {
            let key = (photos[pos].path.clone(), pos, height);
            if self.centred.as_ref() != Some(&key) {
                self.centred = Some(key);
                let range = (photos.len() as f32 * PITCH - height).max(0.0);
                let centre = (pos as f32 * PITCH + FRAME.y / 2.0 - height / 2.0).clamp(0.0, range);
                // egui springs back an offset past the range of the frame before. That range
                // can be stale here, so this frame's offset is not pulled back.
                ui.spacing_mut().scroll.kinetic.rubber_band = false;
                scroll = scroll.vertical_scroll_offset(centre);
            }
        }
        let out = scroll.show_rows(ui, PITCH, photos.len(), |ui, range| {
            for i in range {
                let (row, _) = ui.allocate_exact_size(egui::vec2(WIDTH, PITCH), Sense::hover());
                let frame = Rect::from_min_size(row.min, FRAME);
                let response = ui.interact(frame, ui.scope_id().with(i), Sense::click());
                let photo = photos[i];
                let selected = current == Some(i);
                let painter = ui.painter();
                if selected {
                    painter.rect_filled(frame, RADIUS, MOUNT);
                } else if response.hovered() {
                    painter.rect_filled(frame, RADIUS, HOVER);
                }
                let thumb = Rect::from_min_size(frame.min + THUMB_AT, THUMB);
                painter.rect_filled(thumb, 0.0, PORTRAIT_BOX);
                match thumbnail(&photo.path) {
                    Slot::Ready(texture) => {
                        let uv = Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0));
                        painter.image(texture, thumb, uv, Color32::WHITE);
                    }
                    Slot::Loading => {
                        painter.rect_filled(thumb, 0.0, HOVER);
                    }
                    Slot::Failed(_) => {
                        painter.rect_filled(thumb, 0.0, HOVER);
                        let font = FontId::proportional(SMALL);
                        painter.text(
                            thumb.center(),
                            Align2::CENTER_CENTER,
                            "Can't read",
                            font,
                            SECONDARY,
                        );
                    }
                }
                name_row(ui, frame, &photo.path, photo.stars, selected);
                theme::focus(ui, &response, frame, RADIUS);
                if response.clicked() {
                    clicked.get_or_insert(i);
                }
            }
        });

        // A fade where more frames follow, in the panel's grey.
        let view = out.inner_rect;
        let most = (out.content_size.y - view.height()).max(0.0);
        let offset = out.state.clamped_offset().y.clamp(0.0, most);
        let painter = ui.painter();
        if offset > 0.5 {
            let top = Rect::from_min_size(view.min, egui::vec2(view.width(), FADE));
            fade(painter, top, true);
        }
        if offset < most - 0.5 {
            let bottom = Rect::from_min_size(
                Pos2::new(view.left(), view.bottom() - FADE),
                egui::vec2(view.width(), FADE),
            );
            fade(painter, bottom, false);
        }
        clicked
    }
}

/// The file name at the left of the frame's bottom row and the stars at the right. A long name
/// is cut in the middle so that its number stays visible; the stars are never cut.
fn name_row(ui: &egui::Ui, frame: Rect, path: &Path, stars: u8, selected: bool) {
    let row = Rect::from_min_size(
        Pos2::new(frame.left() + THUMB_AT.x, frame.top() + NAME_Y),
        egui::vec2(THUMB.x, NAME_ROW),
    );
    let stars = stars.min(5);
    let (name_ink, stars_ink) = if selected {
        (NAME_INK, NAME_INK)
    } else {
        (SECONDARY, MOUNT)
    };
    let family = if selected {
        theme::semibold()
    } else {
        egui::FontFamily::Proportional
    };
    let font = FontId::new(SMALL, family);
    let star_width = theme::stars_width(stars, STAR);
    let room = if stars > 0 {
        THUMB.x - star_width - 8.0
    } else {
        THUMB.x
    };
    let stem = path
        .file_stem()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned();
    let name = theme::cut_middle(ui.ctx(), &stem, &font, room);
    let painter = ui.painter();
    let galley = painter.layout_no_wrap(name, font, name_ink);
    let y = row.center().y;
    painter.galley(
        Pos2::new(row.left(), y - galley.size().y / 2.0),
        galley,
        name_ink,
    );
    if stars > 0 {
        let left = row.right() - star_width;
        theme::stars(painter, Pos2::new(left, y), stars, STAR, stars_ink);
    }
}

/// A gradient across `rect`, solid in the panel's grey at the edge where the strip ends.
fn fade(painter: &egui::Painter, rect: Rect, solid_at_top: bool) {
    let (top, bottom) = if solid_at_top {
        (PANEL, Color32::TRANSPARENT)
    } else {
        (Color32::TRANSPARENT, PANEL)
    };
    let mut mesh = Mesh::default();
    mesh.colored_vertex(rect.left_top(), top);
    mesh.colored_vertex(rect.right_top(), top);
    mesh.colored_vertex(rect.right_bottom(), bottom);
    mesh.colored_vertex(rect.left_bottom(), bottom);
    mesh.add_triangle(0, 1, 2);
    mesh.add_triangle(0, 2, 3);
    painter.add(Shape::mesh(mesh));
}
