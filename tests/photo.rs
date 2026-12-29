//! The photo area, run through egui without a window, on small synthetic photos.

mod common;

use std::sync::Arc;

use eframe::egui::{self, Event, Modifiers, PointerButton, Pos2, RawInput, Rect, Shape, vec2};
use eframe::{egui_wgpu, wgpu};
use gallra::decode::RawPhoto;
use gallra::loader::Slot;
use gallra::photo::PhotoArea;
use gallra::render::{GpuPhoto, Renderer};

const XYZ_TO_SRGB: [[f32; 3]; 3] = [
    [3.2404542, -1.5371385, -0.4985314],
    [-0.969266, 1.8760108, 0.041556],
    [0.0556434, -0.2040259, 1.0572252],
];

/// A GPU that the area can draw with, as a real window would give it.
fn render_state() -> egui_wgpu::RenderState {
    common::render_state(wgpu::TextureFormat::Bgra8Unorm)
}

/// A grey photo of `width` x `height` samples, uploaded to the GPU of `gpu`.
fn photo(
    gpu: &egui_wgpu::RenderState,
    renderer: &Renderer,
    width: u32,
    height: u32,
) -> Slot<Arc<GpuPhoto>> {
    let raw = RawPhoto {
        width,
        height,
        cfa: vec![30_000; (width * height) as usize],
        black: [0.0; 4],
        white: 65535.0,
        wb: [1.0; 3],
        xyz_to_cam: XYZ_TO_SRGB,
        baseline_ev: 0.0,
        orientation: 1,
        shot: Default::default(),
    };
    Slot::Ready(Arc::new(renderer.upload(&gpu.device, &gpu.queue, &raw)))
}

fn input(screen: Rect, events: Vec<Event>) -> RawInput {
    RawInput {
        screen_rect: Some(screen),
        events,
        ..Default::default()
    }
}

/// Runs one frame of the area in a 400 x 300 point window and returns what it painted.
fn frame(
    ctx: &egui::Context,
    area: &mut PhotoArea,
    renderer: &Renderer,
    photo: &Slot<Arc<GpuPhoto>>,
    screen: Rect,
    events: Vec<Event>,
) -> Vec<Shape> {
    frame_free(ctx, area, renderer, photo, screen, screen, events)
}

/// As `frame`, with `free` as the part of the window that nothing covers.
fn frame_free(
    ctx: &egui::Context,
    area: &mut PhotoArea,
    renderer: &Renderer,
    photo: &Slot<Arc<GpuPhoto>>,
    free: Rect,
    screen: Rect,
    events: Vec<Event>,
) -> Vec<Shape> {
    let mut output = ctx.run_ui(input(screen, events), |ui| {
        area.show(ui, renderer, photo, "DSC_0419.NEF", free);
    });
    output.textures_delta.clear();
    output
        .shapes
        .into_iter()
        .map(|clipped| clipped.shape)
        .collect()
}

fn click(at: Pos2) -> Vec<Event> {
    let press = |pressed| Event::PointerButton {
        pos: at,
        button: PointerButton::Primary,
        pressed,
        modifiers: Modifiers::NONE,
    };
    vec![Event::PointerMoved(at), press(true), press(false)]
}

fn window() -> Rect {
    Rect::from_min_size(Pos2::ZERO, vec2(400.0, 300.0))
}

#[test]
fn clicking_the_photo_zooms_in_and_clicking_again_returns_to_fit() {
    let gpu = render_state();
    let renderer = Renderer::new(&gpu.device);
    let slot = photo(&gpu, &renderer, 64, 48);
    let ctx = egui::Context::default();
    let mut area = PhotoArea::new(gpu);
    frame(&ctx, &mut area, &renderer, &slot, window(), vec![]);
    frame(
        &ctx,
        &mut area,
        &renderer,
        &slot,
        window(),
        click(Pos2::new(200.0, 150.0)),
    );
    assert!(area.zoomed());
    frame(
        &ctx,
        &mut area,
        &renderer,
        &slot,
        window(),
        click(Pos2::new(200.0, 150.0)),
    );
    assert!(!area.zoomed());
}

#[test]
fn clicking_beside_the_photo_does_nothing() {
    let gpu = render_state();
    let renderer = Renderer::new(&gpu.device);
    // 64 x 16 fits 400 points wide, so it sits in the middle third of the window.
    let slot = photo(&gpu, &renderer, 64, 16);
    let ctx = egui::Context::default();
    let mut area = PhotoArea::new(gpu);
    frame(&ctx, &mut area, &renderer, &slot, window(), vec![]);
    frame(
        &ctx,
        &mut area,
        &renderer,
        &slot,
        window(),
        click(Pos2::new(200.0, 20.0)),
    );
    assert!(!area.zoomed());
}

#[test]
fn zoom_toggles_and_reset_returns_to_fit() {
    let gpu = render_state();
    let mut area = PhotoArea::new(gpu);
    area.toggle_zoom();
    assert!(area.zoomed());
    area.reset();
    assert!(!area.zoomed());
}

#[test]
fn same_photo_keeps_one_texture_id() {
    let gpu = render_state();
    let renderer = Renderer::new(&gpu.device);
    let slot = photo(&gpu, &renderer, 64, 48);
    let ctx = egui::Context::default();
    let mut area = PhotoArea::new(gpu);
    let ids = |shapes: Vec<Shape>| -> Vec<egui::TextureId> {
        shapes
            .into_iter()
            .filter_map(|s| match s {
                Shape::Mesh(mesh) => Some(mesh.texture_id),
                _ => None,
            })
            .collect()
    };
    let first = ids(frame(&ctx, &mut area, &renderer, &slot, window(), vec![]));
    let second = ids(frame(&ctx, &mut area, &renderer, &slot, window(), vec![]));
    assert_eq!(first.len(), 1);
    assert_eq!(first, second);
}

#[test]
fn failed_photo_says_it_cannot_be_read() {
    let gpu = render_state();
    let renderer = Renderer::new(&gpu.device);
    let slot: Slot<Arc<GpuPhoto>> = Slot::Failed("damaged".into());
    let ctx = egui::Context::default();
    let mut area = PhotoArea::new(gpu);
    let shapes = frame(&ctx, &mut area, &renderer, &slot, window(), vec![]);
    let texts: Vec<String> = shapes
        .iter()
        .filter_map(|s| match s {
            Shape::Text(text) => Some(text.galley.text().to_owned()),
            _ => None,
        })
        .collect();
    assert_eq!(texts, ["Can't read DSC_0419.NEF."]);
    let colour = shapes.iter().find_map(|s| match s {
        Shape::Text(text) => Some(text.fallback_color),
        _ => None,
    });
    assert_eq!(colour, Some(egui::Color32::from_gray(0xeb)));
}

#[test]
fn tiny_and_empty_areas_do_not_panic() {
    let gpu = render_state();
    let renderer = Renderer::new(&gpu.device);
    let slot = photo(&gpu, &renderer, 64, 48);
    let ctx = egui::Context::default();
    let mut area = PhotoArea::new(gpu);
    for size in [0.0, 0.4, 1.0] {
        let screen = Rect::from_min_size(Pos2::ZERO, vec2(size, size));
        frame(&ctx, &mut area, &renderer, &slot, screen, vec![]);
        frame(
            &ctx,
            &mut area,
            &renderer,
            &slot,
            screen,
            click(Pos2::new(0.0, 0.0)),
        );
    }
}

/// The part of the window the photo is drawn on, if it is drawn.
fn picture(shapes: &[Shape]) -> Option<Rect> {
    shapes.iter().find_map(|s| match s {
        Shape::Mesh(mesh) => Some(mesh.calc_bounds()),
        _ => None,
    })
}

fn button(at: Pos2, pressed: bool) -> Event {
    Event::PointerButton {
        pos: at,
        button: PointerButton::Primary,
        pressed,
        modifiers: Modifiers::NONE,
    }
}

/// Presses at `from`, moves to `to` and lets go, one frame for each step.
fn drag(
    ctx: &egui::Context,
    area: &mut PhotoArea,
    renderer: &Renderer,
    slot: &Slot<Arc<GpuPhoto>>,
    (free, screen): (Rect, Rect),
    from: Pos2,
    to: Pos2,
) {
    let mut run = |events| frame_free(ctx, area, renderer, slot, free, screen, events);
    run(vec![Event::PointerMoved(from), button(from, true)]);
    run(vec![Event::PointerMoved(to)]);
    run(vec![button(to, false)]);
}

fn screen(width: f32, height: f32) -> Rect {
    Rect::from_min_size(Pos2::ZERO, vec2(width, height))
}

#[test]
fn fitted_photo_sits_in_the_free_area_below_the_buttons() {
    let gpu = render_state();
    let renderer = Renderer::new(&gpu.device);
    let slot = photo(&gpu, &renderer, 1500, 1000);
    let ctx = egui::Context::default();
    let mut area = PhotoArea::new(gpu);
    let win = screen(1600.0, 1000.0);
    let free = Rect::from_min_max(Pos2::new(200.0, 32.0), Pos2::new(1600.0, 1000.0));
    let shapes = frame_free(&ctx, &mut area, &renderer, &slot, free, win, vec![]);
    assert_eq!(
        picture(&shapes),
        Some(Rect::from_min_max(
            Pos2::new(200.0, 34.0),
            Pos2::new(1600.0, 967.0)
        ))
    );
}

#[test]
fn at_100_percent_the_photo_stops_at_the_free_edges() {
    let gpu = render_state();
    let renderer = Renderer::new(&gpu.device);
    let slot = photo(&gpu, &renderer, 3000, 2000);
    let ctx = egui::Context::default();
    let mut area = PhotoArea::new(gpu);
    let win = screen(1600.0, 1000.0);
    let free = Rect::from_min_max(Pos2::new(200.0, 32.0), Pos2::new(1600.0, 1000.0));
    let run =
        |area: &mut PhotoArea, events| frame_free(&ctx, area, &renderer, &slot, free, win, events);
    run(&mut area, vec![]);
    run(&mut area, click(Pos2::new(800.0, 500.0)));
    assert!(area.zoomed());

    // Dragged down and right: left and top edges at the free area's corner.
    let (from, far) = (Pos2::new(800.0, 500.0), Pos2::new(5800.0, 5500.0));
    drag(&ctx, &mut area, &renderer, &slot, (free, win), from, far);
    let shapes = run(&mut area, vec![]);
    assert_eq!(
        picture(&shapes),
        Some(Rect::from_min_max(
            Pos2::new(200.0, 32.0),
            Pos2::new(1600.0, 1000.0)
        ))
    );

    // Dragged up and left: right and bottom edges at the window's edges.
    drag(
        &ctx,
        &mut area,
        &renderer,
        &slot,
        (free, win),
        from,
        Pos2::new(-4000.0, -4000.0),
    );
    let shapes = run(&mut area, vec![]);
    assert_eq!(
        picture(&shapes),
        Some(Rect::from_min_max(Pos2::ZERO, Pos2::new(1600.0, 1000.0)))
    );
}

#[test]
fn loading_photo_draws_no_picture() {
    let gpu = render_state();
    let renderer = Renderer::new(&gpu.device);
    let slot: Slot<Arc<GpuPhoto>> = Slot::Loading;
    let ctx = egui::Context::default();
    let mut area = PhotoArea::new(gpu);
    let shapes = frame(&ctx, &mut area, &renderer, &slot, window(), vec![]);
    assert_eq!(picture(&shapes), None);
}

#[test]
fn empty_or_inverted_free_area_does_not_panic() {
    let gpu = render_state();
    let renderer = Renderer::new(&gpu.device);
    let slot = photo(&gpu, &renderer, 64, 48);
    let ctx = egui::Context::default();
    let mut area = PhotoArea::new(gpu);
    let win = window();
    let frees = [
        Rect::from_min_max(Pos2::new(300.0, 200.0), Pos2::new(100.0, 100.0)),
        Rect::from_min_size(Pos2::new(50.0, 50.0), vec2(0.0, 0.0)),
    ];
    for free in frees {
        for events in [
            vec![],
            click(Pos2::new(200.0, 150.0)),
            click(Pos2::new(200.0, 150.0)),
        ] {
            frame_free(&ctx, &mut area, &renderer, &slot, free, win, events);
        }
    }
}
