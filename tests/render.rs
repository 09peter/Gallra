mod common;

use std::time::Instant;

use eframe::wgpu;
use gallra::decode::RawPhoto;
use gallra::render::{GpuPhoto, Renderer, View, look, srgb_from_camera};

const XYZ_TO_SRGB: [[f32; 3]; 3] = [
    [3.2404542, -1.5371385, -0.4985314],
    [-0.969266, 1.8760108, 0.041556],
    [0.0556434, -0.2040259, 1.0572252],
];

fn gpu() -> (wgpu::Device, wgpu::Queue) {
    common::device()
}

fn photo(width: u32, height: u32, cfa: Vec<u16>, orientation: u8) -> RawPhoto {
    RawPhoto {
        width,
        height,
        cfa,
        black: [0.0; 4],
        white: 65535.0,
        wb: [1.0; 3],
        xyz_to_cam: XYZ_TO_SRGB,
        baseline_ev: 0.0,
        orientation,
        shot: Default::default(),
    }
}

fn render_pixels(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    renderer: &Renderer,
    photo: &GpuPhoto,
    view: View,
    size: [u32; 2],
) -> Vec<[u8; 4]> {
    let texture = renderer.render(device, queue, photo, view, size, false);
    read_back(device, queue, &texture, size)
}

/// Reads a rendered texture back as RGBA bytes, row by row.
fn read_back(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    texture: &wgpu::Texture,
    size: [u32; 2],
) -> Vec<[u8; 4]> {
    let [w, h] = size;
    let row = (w * 4).next_multiple_of(256);
    let buffer = device.create_buffer(&wgpu::BufferDescriptor {
        label: None,
        size: u64::from(row) * u64::from(h),
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
    encoder.copy_texture_to_buffer(
        wgpu::TexelCopyTextureInfo {
            texture,
            mip_level: 0,
            origin: wgpu::Origin3d::ZERO,
            aspect: wgpu::TextureAspect::All,
        },
        wgpu::TexelCopyBufferInfo {
            buffer: &buffer,
            layout: wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(row),
                rows_per_image: Some(h),
            },
        },
        wgpu::Extent3d {
            width: w,
            height: h,
            depth_or_array_layers: 1,
        },
    );
    queue.submit([encoder.finish()]);
    let (tx, rx) = std::sync::mpsc::channel();
    buffer.slice(..).map_async(wgpu::MapMode::Read, move |r| {
        tx.send(r).ok();
    });
    device
        .poll(wgpu::PollType::wait_indefinitely())
        .expect("GPU poll failed");
    rx.recv()
        .expect("map callback never ran")
        .expect("map failed");
    let data = buffer.slice(..).get_mapped_range().expect("mapped range");
    let mut out = Vec::with_capacity((w * h) as usize);
    for y in 0..h as usize {
        for x in 0..w as usize {
            let i = y * row as usize + x * 4;
            out.push([data[i], data[i + 1], data[i + 2], data[i + 3]]);
        }
    }
    out
}

#[test]
fn srgb_from_camera_undoes_the_srgb_matrix() {
    let m = srgb_from_camera(XYZ_TO_SRGB);
    for (i, row) in m.iter().enumerate() {
        for (j, v) in row.iter().enumerate() {
            let want = if i == j { 1.0 } else { 0.0 };
            assert!((v - want).abs() < 1e-3, "m[{i}][{j}] = {v}");
        }
    }
}

#[test]
fn even_grey_renders_at_18_percent_with_any_matrix() {
    let (device, queue) = gpu();
    let renderer = Renderer::new(&device);
    let value = (0.18 * 65535.0) as u16;
    let mut p = photo(64, 64, vec![value; 64 * 64], 1);
    p.xyz_to_cam = [[0.8, 0.1, 0.1], [0.1, 0.9, 0.0], [0.0, 0.1, 0.7]];
    let gp = renderer.upload(&device, &queue, &p);

    // 100% and scaled down (4 samples per pixel) must both land on the same grey.
    for (view, size) in [
        (
            View::Actual {
                origin: [24.0, 24.0],
            },
            [16, 16],
        ),
        (View::Fit, [16, 16]),
    ] {
        for px in render_pixels(&device, &queue, &renderer, &gp, view, size) {
            let want = look([0.18; 3])[0] * 255.0;
            for c in &px[..3] {
                assert!((f32::from(*c) - want).abs() <= 1.5, "{px:?} from {view:?}");
            }
            assert_eq!(px[3], 255);
        }
    }
}

#[test]
fn saturated_photo_renders_white() {
    let (device, queue) = gpu();
    let renderer = Renderer::new(&device);
    let p = photo(32, 32, vec![u16::MAX; 32 * 32], 1);
    let gp = renderer.upload(&device, &queue, &p);
    for px in render_pixels(&device, &queue, &renderer, &gp, View::Fit, [8, 8]) {
        assert_eq!(px, [255, 255, 255, 255]);
    }
}

#[test]
fn one_bright_sample_survives_a_big_reduction() {
    let (device, queue) = gpu();
    let renderer = Renderer::new(&device);
    // Only the sample at (39, 39), a blue position, is bright.
    let mut cfa = vec![0u16; 40 * 40];
    cfa[39 * 40 + 39] = u16::MAX;
    let gp = renderer.upload(&device, &queue, &photo(40, 40, cfa, 1));
    let px = render_pixels(&device, &queue, &renderer, &gp, View::Fit, [1, 1]);
    // One of 400 blue samples: linear 1/400, which the look takes to about 12 of 255.
    let want = look([0.0, 0.0, 1.0 / 400.0])[2] * 255.0;
    assert!(
        (f32::from(px[0][2]) - want).abs() <= 1.5 && px[0][0] == 0,
        "{:?}, expected about {want}",
        px[0]
    );
}

#[test]
fn orientation_moves_the_bright_corner_as_tiff_says() {
    let (device, queue) = gpu();
    let renderer = Renderer::new(&device);
    // An 8x8 sensor with its bright 4x4 block in the top-left corner.
    let cfa: Vec<u16> = (0..64)
        .map(|i| if i % 8 < 4 && i / 8 < 4 { u16::MAX } else { 0 })
        .collect();
    // Quadrant the block lands in, as (right, bottom), for orientations 1 to 8.
    let expected = [
        (0, 0),
        (1, 0),
        (1, 1),
        (0, 1),
        (0, 0),
        (1, 0),
        (1, 1),
        (0, 1),
    ];
    for (orientation, &(right, bottom)) in expected.iter().enumerate() {
        let gp = renderer.upload(
            &device,
            &queue,
            &photo(8, 8, cfa.clone(), orientation as u8 + 1),
        );
        let px = render_pixels(&device, &queue, &renderer, &gp, View::Fit, [8, 8]);
        for (qx, qy) in [(0usize, 0usize), (1, 0), (0, 1), (1, 1)] {
            let (x, y) = (1 + 5 * qx, 1 + 5 * qy);
            let bright = px[y * 8 + x][0] > 200;
            assert_eq!(
                bright,
                (qx, qy) == (right, bottom),
                "orientation {}",
                orientation + 1
            );
        }
    }
}

/// Not part of the normal run. `cargo test --release -- --ignored --nocapture` prints timings.
#[test]
#[ignore]
fn full_size_timings() {
    let (device, queue) = gpu();
    let renderer = Renderer::new(&device);
    let (w, h) = (6064u32, 4040u32);
    let p = photo(w, h, (0..w * h).map(|i| (i % 65536) as u16).collect(), 1);
    let start = Instant::now();
    let gp = renderer.upload(&device, &queue, &p);
    device.poll(wgpu::PollType::wait_indefinitely()).ok();
    eprintln!("upload: {:?}", start.elapsed());
    for _ in 0..3 {
        let start = Instant::now();
        let t = renderer.render(
            &device,
            &queue,
            &gp,
            View::Actual {
                origin: [24.0, 24.0],
            },
            [1920, 1080],
            false,
        );
        device.poll(wgpu::PollType::wait_indefinitely()).ok();
        eprintln!("render 100% 1920x1080: {:?}", start.elapsed());
        drop(t);
    }
}

#[test]
fn size_follows_orientation() {
    let (device, queue) = gpu();
    let renderer = Renderer::new(&device);
    let upright = renderer.upload(&device, &queue, &photo(64, 32, vec![0; 64 * 32], 1));
    assert_eq!(upright.size(), [64, 32]);
    let turned = renderer.upload(&device, &queue, &photo(64, 32, vec![0; 64 * 32], 6));
    assert_eq!(turned.size(), [32, 64]);
}

#[test]
fn concurrent_renders_use_their_own_parameters() {
    let (device, queue) = gpu();
    let renderer = Renderer::new(&device);
    // Same samples, different white levels: each photo's parameters give its own grey. A
    // photo drawn with another photo's parameters comes out the wrong grey.
    let photos: Vec<GpuPhoto> = [30000f32, 35000.0, 40000.0, 45000.0, 50000.0]
        .iter()
        .map(|&white| {
            let mut p = photo(32, 32, vec![20000; 32 * 32], 1);
            p.white = white;
            renderer.upload(&device, &queue, &p)
        })
        .collect();
    let expected: Vec<Vec<[u8; 4]>> = photos
        .iter()
        .map(|p| render_pixels(&device, &queue, &renderer, p, View::Fit, [8, 8]))
        .collect();

    // Threads only render; the textures are read back afterwards, so the renders overlap.
    const THREADS: usize = 8;
    const ROUNDS: usize = 200;
    let barrier = std::sync::Barrier::new(THREADS);
    let rendered: Vec<(usize, wgpu::Texture)> = std::thread::scope(|s| {
        let handles: Vec<_> = (0..THREADS)
            .map(|t| {
                let (device, queue, renderer) = (&device, &queue, &renderer);
                let (photos, barrier) = (&photos, &barrier);
                s.spawn(move || {
                    let mut out = Vec::new();
                    for i in 0..ROUNDS {
                        let k = (t + i) % photos.len();
                        barrier.wait();
                        out.push((
                            k,
                            renderer.render(device, queue, &photos[k], View::Fit, [8, 8], false),
                        ));
                    }
                    out
                })
            })
            .collect();
        handles
            .into_iter()
            .flat_map(|h| h.join().expect("render thread panicked"))
            .collect()
    });
    for (n, (k, texture)) in rendered.iter().enumerate() {
        let got = read_back(&device, &queue, texture, [8, 8]);
        assert!(
            got == expected[*k],
            "render {n}, photo {k}: first pixel {:?}, expected {:?}",
            got[0],
            expected[*k][0]
        );
    }
}

#[test]
fn monochrome_shows_detail_that_colored_light_flattens_in_color() {
    let (device, queue) = gpu();
    let renderer = Renderer::new(&device);
    // Blue light only: 0.6 of saturation on the left half, 0.9 on the right. The white balance
    // doubles both past 1.
    let level = |x: u32| if x < 32 { 0.6f32 } else { 0.9 };
    let cfa = (0..64 * 64)
        .map(|i| (i % 64, i / 64))
        .map(|(x, y)| {
            if x % 2 == 1 && y % 2 == 1 {
                (level(x) * 65535.0) as u16
            } else {
                0
            }
        })
        .collect();
    let mut raw = photo(64, 64, cfa, 1);
    raw.wb = [1.5, 1.0, 2.0];
    let gp = renderer.upload(&device, &queue, &raw);
    let [color, mono] = [false, true].map(|mono| {
        let t = renderer.render(&device, &queue, &gp, View::Fit, [8, 8], mono);
        let px = read_back(&device, &queue, &t, [8, 8]);
        // One pixel in the middle of each half.
        [px[34], px[38]]
    });
    assert_eq!(color[0], color[1], "both halves clip to one blue in color");
    for (px, x) in mono.into_iter().zip([0, 63]) {
        assert!(px[0] == px[1] && px[1] == px[2], "not grey: {px:?}");
        let want = look([level(x) / 4.0; 3])[0] * 255.0;
        assert!(
            (f32::from(px[0]) - want).abs() <= 1.0,
            "{px:?}, want {want}"
        );
    }
}

#[test]
fn look_keeps_black_and_white() {
    assert_eq!(look([0.0; 3]), [0.0; 3]);
    for c in look([1.0; 3]) {
        assert!((c - 1.0).abs() < 1e-6);
    }
}

#[test]
fn look_keeps_greys_grey_and_increases_strictly() {
    let mut last = 0.0;
    for i in 0..=1024 {
        let v = i as f32 / 1024.0;
        let [r, g, b] = look([v; 3]);
        assert!(
            (r - g).abs() * 255.0 <= 1.0 && (g - b).abs() * 255.0 <= 1.0,
            "grey {v}"
        );
        if i > 0 {
            assert!(r > last, "not increasing at {v}");
        }
        last = r;
    }
}

#[test]
fn shader_matches_look_on_greys() {
    let (device, queue) = gpu();
    let renderer = Renderer::new(&device);
    for v in [0.02f32, 0.18, 0.5, 0.9] {
        let mut p = photo(16, 16, vec![(v * 65535.0) as u16; 16 * 16], 1);
        p.xyz_to_cam = [[0.8, 0.1, 0.1], [0.1, 0.9, 0.0], [0.0, 0.1, 0.7]];
        let gp = renderer.upload(&device, &queue, &p);
        let want = look([v; 3]).map(|c| c * 255.0);
        for px in render_pixels(&device, &queue, &renderer, &gp, View::Fit, [8, 8]) {
            for k in 0..3 {
                assert!(
                    (f32::from(px[k]) - want[k]).abs() <= 1.5,
                    "grey {v}: {px:?}, expected {want:?}"
                );
            }
        }
    }
}

#[test]
fn noise_around_black_averages_to_black() {
    let (device, queue) = gpu();
    let renderer = Renderer::new(&device);
    // Black level 2000, with noise of 300 counts either side, on every position.
    let mut seed = 7u32;
    let cfa: Vec<u16> = (0..64 * 64)
        .map(|_| {
            seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
            (2000 + (seed >> 16) % 601) as u16 - 300
        })
        .collect();
    let mut p = photo(64, 64, cfa, 1);
    p.black = [2000.0; 4];
    let gp = renderer.upload(&device, &queue, &p);
    // Eight by eight samples per output pixel: the noise averages before the clamp at 0. Each
    // pixel still carries a few of 255 of noise, so the check is on the mean over the image.
    let pixels = render_pixels(&device, &queue, &renderer, &gp, View::Fit, [8, 8]);
    for k in 0..3 {
        let mean = pixels.iter().map(|px| f32::from(px[k])).sum::<f32>() / pixels.len() as f32;
        assert!(mean <= 2.0, "noise lifted black: channel {k} mean {mean}");
    }
}

#[test]
fn a_device_from_gpu_setup_renders_a_photo_wider_than_8192() {
    let gpu = common::render_state(wgpu::TextureFormat::Rgba8Unorm);
    let limit = gpu.adapter.limits().max_texture_dimension_2d;
    if limit < 8256 {
        eprintln!("SKIPPED: this adapter allows textures only {limit} wide");
        return;
    }
    let setup = gallra::render::gpu_setup();
    let desc = (setup.device_descriptor)(&gpu.adapter);
    assert_eq!(desc.required_limits.max_texture_dimension_2d, limit);
    let (device, queue) =
        pollster::block_on(gpu.adapter.request_device(&desc)).expect("adapter refused the device");
    let renderer = Renderer::new(&device);
    let (w, h) = (8256, 64);
    let value = (0.18 * 65535.0) as u16;
    let gp = renderer.upload(
        &device,
        &queue,
        &photo(w, h, vec![value; (w * h) as usize], 1),
    );
    let want = look([0.18; 3])[0] * 255.0;
    for px in render_pixels(
        &device,
        &queue,
        &renderer,
        &gp,
        View::Actual {
            origin: [24.0, 24.0],
        },
        [16, 16],
    ) {
        for c in &px[..3] {
            assert!((f32::from(*c) - want).abs() <= 1.5, "{px:?}");
        }
        assert_eq!(px[3], 255);
    }
}
