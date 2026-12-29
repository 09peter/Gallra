//! The photo area: the current photo fitted to the free part of the window, or at 100% over all of it.

use crate::loader::Slot;
use crate::render::{GpuPhoto, Renderer, View};
use crate::window;
use eframe::{egui, egui_wgpu, wgpu};
use std::sync::Arc;

const BACKGROUND: egui::Color32 = egui::Color32::from_rgb(0x14, 0x14, 0x14);
const MAIN: egui::Color32 = egui::Color32::from_rgb(0xeb, 0xeb, 0xeb);

pub struct PhotoArea {
    gpu: egui_wgpu::RenderState,
    zoomed: bool,
    mono: bool,
    /// The spot at 100%, as a share of the upright photo's width and height, at the middle of `free`.
    center: [f32; 2],
    /// What is on screen: the photo, view, size and monochrome it was rendered for, and its texture id.
    shown: Option<Shown>,
}

struct Shown {
    photo: Arc<GpuPhoto>,
    view: View,
    size: [u32; 2],
    mono: bool,
    id: egui::TextureId,
}

impl PhotoArea {
    pub fn new(gpu: egui_wgpu::RenderState) -> Self {
        Self {
            gpu,
            zoomed: false,
            mono: false,
            center: [0.5, 0.5],
            shown: None,
        }
    }

    /// Paints the photo on `ui`, which covers the whole window. `free` is the part nothing
    /// covers. `name` is the file name, which the error text for a failed photo uses.
    ///
    /// - Fitted into `free`, centred between its sides, and in the height of the whole window
    ///   but never above `free`'s top. At 100% one photo pixel per physical pixel over all of `ui`.
    /// - A click at Fit zooms in with the clicked spot of the photo staying under the pointer,
    ///   as far as the edges allow. A click on the photo at 100% goes back to Fit. A click on
    ///   the empty space beside the photo does nothing.
    /// - Dragging at 100% moves the photo with the pointer and stops at the edges of `free`.
    /// - Zoom and its spot, a share of the width and height, stay when the photo changes.
    /// - A photo that is still loading shows plain ground, never the previous photo.
    pub fn show(
        &mut self,
        ui: &mut egui::Ui,
        renderer: &Renderer,
        photo: &Slot<Arc<GpuPhoto>>,
        name: &str,
        free: egui::Rect,
    ) {
        let rect = ui.available_rect_before_wrap();
        let response = ui.allocate_rect(rect, egui::Sense::click_and_drag());
        ui.painter().rect_filled(rect, 0.0, BACKGROUND);

        // Whole physical pixels, so the texture lands on the screen grid without resampling.
        let ppp = ui.ctx().pixels_per_point();
        let to_px = |r: egui::Rect| {
            egui::Rect::from_min_max(
                (r.min.to_vec2() * ppp).round().to_pos2(),
                (r.max.to_vec2() * ppp).round().to_pos2(),
            )
        };
        let (whole, free_px) = (to_px(rect), to_px(free));
        // The ground drags the window, but a photo that is not loaded does not.
        if !matches!(photo, Slot::Ready(_)) {
            window::drag(&response);
        }

        match photo {
            Slot::Loading => {}
            Slot::Failed(_) => {
                ui.painter().text(
                    free.center(),
                    egui::Align2::CENTER_CENTER,
                    format!("Can't read {name}."),
                    egui::FontId::proportional(14.0),
                    MAIN,
                );
            }
            Slot::Ready(photo) => {
                let size = photo.size().map(|v| v.max(1) as f32);
                let shown = self.layout(whole, free_px, size);
                // At Fit the ground around the photo drags the window; the photo is for clicks.
                let press = ui.ctx().input(|i| i.pointer.press_origin());
                let on_photo = press.is_some_and(|p| shown.contains((p.to_vec2() * ppp).to_pos2()));
                if !self.zoomed && !on_photo {
                    window::drag(&response);
                }
                self.input(&response, shown, free_px, size, ppp);

                // The state may have changed with the input, so lay out again.
                let shown = self.layout(whole, free_px, size);
                let (view, drawn) = if self.zoomed {
                    let drawn = shown.intersect(whole);
                    let at = drawn.min - shown.min;
                    (
                        View::Actual {
                            origin: [at.x, at.y],
                        },
                        drawn,
                    )
                } else {
                    (View::Fit, shown)
                };
                let dims = [drawn.width(), drawn.height()];
                if dims.iter().any(|v| *v < 1.0) {
                    return;
                }
                let dims = dims.map(|v| v as u32);
                let stale = self.shown.as_ref().is_none_or(|s| {
                    !Arc::ptr_eq(&s.photo, photo)
                        || s.view != view
                        || s.size != dims
                        || s.mono != self.mono
                });
                if stale {
                    self.render(renderer, photo, view, dims);
                }
                if let Some(shown) = &self.shown {
                    let logical = egui::Rect::from_min_max(
                        (drawn.min.to_vec2() / ppp).to_pos2(),
                        (drawn.max.to_vec2() / ppp).to_pos2(),
                    );
                    let uv = egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0));
                    ui.painter()
                        .image(shown.id, logical, uv, egui::Color32::WHITE);
                }
            }
        }
    }

    /// The Z key: 100% at the last spot (the middle at first), or back to Fit.
    pub fn toggle_zoom(&mut self) {
        self.zoomed = !self.zoomed;
    }

    /// The B key: the photo in monochrome, or back in color. Stays on for every photo and folder.
    pub fn toggle_mono(&mut self) {
        self.mono = !self.mono;
    }

    pub fn mono(&self) -> bool {
        self.mono
    }

    pub fn zoomed(&self) -> bool {
        self.zoomed
    }

    /// Back to Fit and the middle, for a newly opened folder.
    pub fn reset(&mut self) {
        self.zoomed = false;
        self.center = [0.5, 0.5];
    }

    /// Where the photo is drawn, in physical pixels: fitted in `free`, or at 100% over `whole`.
    fn layout(&self, whole: egui::Rect, free: egui::Rect, [uw, uh]: [f32; 2]) -> egui::Rect {
        if self.zoomed {
            let x = start(uw, span_x(free), self.center[0]).round();
            let y = start(uh, span_y(free), self.center[1]).round();
            egui::Rect::from_min_size(egui::pos2(x, y), egui::vec2(uw, uh))
        } else {
            let s = (free.width() / uw).min(free.height() / uh);
            let (w, h) = ((uw * s).round(), (uh * s).round());
            let x = free.left() + ((free.width() - w) / 2.0).round();
            let y = (whole.center().y - h / 2.0).round().max(free.top());
            egui::Rect::from_min_size(egui::pos2(x, y), egui::vec2(w, h))
        }
    }

    /// Clicks and drags, in physical pixels. `shown` is where the photo is drawn now.
    fn input(
        &mut self,
        response: &egui::Response,
        shown: egui::Rect,
        free: egui::Rect,
        [uw, uh]: [f32; 2],
        ppp: f32,
    ) {
        if shown.width() < 1.0 || shown.height() < 1.0 {
            return;
        }
        if response.clicked() {
            let Some(pointer) = response.interact_pointer_pos() else {
                return;
            };
            let at = (pointer.to_vec2() * ppp).to_pos2();
            if !shown.contains(at) {
                return;
            }
            if self.zoomed {
                self.zoomed = false;
            } else {
                // The spot under the pointer, as a share of the photo; at 100% it stays there.
                let spot = [
                    (at.x - shown.left()) / shown.width(),
                    (at.y - shown.top()) / shown.height(),
                ];
                self.center = [
                    share(uw, span_x(free), at.x - spot[0] * uw, self.center[0]),
                    share(uh, span_y(free), at.y - spot[1] * uh, self.center[1]),
                ];
                self.zoomed = true;
            }
        } else if self.zoomed && response.dragged() {
            let delta = response.drag_delta() * ppp;
            let (sx, sy) = (span_x(free), span_y(free));
            self.center = [
                share(
                    uw,
                    sx,
                    start(uw, sx, self.center[0]) + delta.x,
                    self.center[0],
                ),
                share(
                    uh,
                    sy,
                    start(uh, sy, self.center[1]) + delta.y,
                    self.center[1],
                ),
            ];
        }
    }

    fn render(&mut self, renderer: &Renderer, photo: &Arc<GpuPhoto>, view: View, size: [u32; 2]) {
        let (device, queue) = (&self.gpu.device, &self.gpu.queue);
        let texture = renderer.render(device, queue, photo, view, size, self.mono);
        let texture_view = texture.create_view(&wgpu::TextureViewDescriptor::default());
        let mut egui_renderer = self.gpu.renderer.write();
        let id = match &self.shown {
            Some(shown) => {
                egui_renderer.update_egui_texture_from_wgpu_texture(
                    device,
                    &texture_view,
                    wgpu::FilterMode::Nearest,
                    shown.id,
                );
                shown.id
            }
            None => egui_renderer.register_native_texture(
                device,
                &texture_view,
                wgpu::FilterMode::Nearest,
            ),
        };
        self.shown = Some(Shown {
            photo: Arc::clone(photo),
            view,
            size,
            mono: self.mono,
            id,
        });
    }
}

fn span_x(free: egui::Rect) -> (f32, f32) {
    (free.left(), free.right())
}

fn span_y(free: egui::Rect) -> (f32, f32) {
    (free.top(), free.bottom())
}

/// Where a photo `len` long starts along the span `lo..hi`, given its spot's share at the
/// span's middle. A photo shorter than the span is centred and does not move.
fn start(len: f32, (lo, hi): (f32, f32), share: f32) -> f32 {
    if len < hi - lo {
        (lo + hi - len) / 2.0
    } else {
        clamp_start(len, (lo, hi), (lo + hi) / 2.0 - share * len)
    }
}

/// `at`, moved into the range where the photo still covers the span: its edges may reach the
/// span's edges and no further.
fn clamp_start(len: f32, (lo, hi): (f32, f32), at: f32) -> f32 {
    at.clamp(hi - len, lo)
}

/// The share that puts the photo's start at `at`, clamped as `start` clamps. A photo shorter
/// than the span keeps `old`.
fn share(len: f32, (lo, hi): (f32, f32), at: f32, old: f32) -> f32 {
    if len < hi - lo {
        old
    } else {
        ((lo + hi) / 2.0 - clamp_start(len, (lo, hi), at)) / len
    }
}
