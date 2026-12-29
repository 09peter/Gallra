//! Turns sensor data into a screen image on the graphics card.
//!
//! For every output pixel, in this order:
//!
//! 1. Subtract `black` and divide by `white - black`, per position in the 2x2 block.
//! 2. Multiply by `wb`, and clamp to 1 from above, so blown highlights stay white. Values
//!    below 0 (sensor noise under black) are kept, so they average out.
//! 3. Interpolate the missing colors.
//! 4. Multiply by [`srgb_from_camera`], then by `2^baseline_ev`.
//! 5. Clamp to 0..=1, apply the sRGB transfer curve, then the look (see [`look`]).
//!
//! Interpolation is Malvar-He-Cutler (5x5) at 100%. When the photo is scaled down, average
//! all the sensor pixels an output pixel covers, so that fine detail does not shimmer.
//!
//! In monochrome, steps 2 and 4 leave out the white balance and the matrix, and all three
//! outputs are [`MONO`] of the camera's channels. Colored stage light can push the color far
//! outside sRGB, where step 5 cuts it to flat areas, while the sensor still holds the detail.

use crate::decode::{RawPhoto, Shot};
use eframe::wgpu;

/// Format of the rendered texture: sRGB-encoded values, transparent outside the photo.
pub const FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;

/// How the window sets up the graphics card: as eframe does, except that the device may use the
/// adapter's largest texture, so that photos wider than 8,192 pixels fit.
pub fn gpu_setup() -> eframe::egui_wgpu::WgpuSetupCreateNew {
    let mut setup = eframe::egui_wgpu::WgpuSetupCreateNew {
        power_preference: wgpu::PowerPreference::HighPerformance,
        ..eframe::egui_wgpu::WgpuSetupCreateNew::without_display_handle()
    };
    let eframe_device = setup.device_descriptor.clone();
    setup.device_descriptor = std::sync::Arc::new(move |adapter: &wgpu::Adapter| {
        let mut desc = eframe_device(adapter);
        desc.required_limits.max_texture_dimension_2d = adapter.limits().max_texture_dimension_2d;
        desc
    });
    setup
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum View {
    /// The whole upright photo, centered and as large as fits.
    Fit,
    /// One sensor pixel per output pixel. `origin` is the upright pixel at the output's top left
    /// corner. Outside the photo the output is transparent.
    Actual { origin: [f32; 2] },
}

const XYZ_FROM_SRGB: [[f32; 3]; 3] = [
    [0.4124564, 0.3575761, 0.1804375],
    [0.2126729, 0.7151522, 0.0721750],
    [0.0193339, 0.119192, 0.9503041],
];

/// Linear sRGB from white-balanced camera RGB, one row per output channel.
///
/// Multiply `xyz_to_cam` by the sRGB-to-XYZ (D65) matrix, scale each row to sum to 1, and
/// invert. Camera white then maps to sRGB white.
pub fn srgb_from_camera(xyz_to_cam: [[f32; 3]; 3]) -> [[f32; 3]; 3] {
    let cam_from_srgb: [[f32; 3]; 3] = std::array::from_fn(|i| {
        std::array::from_fn(|j| (0..3).map(|k| xyz_to_cam[i][k] * XYZ_FROM_SRGB[k][j]).sum())
    });
    let m = cam_from_srgb.map(|row| {
        let sum: f32 = row.iter().sum();
        row.map(|v| v / sum)
    });
    let [[a, b, c], [d, e, f], [g, h, i]] = m;
    let det = a * (e * i - f * h) - b * (d * i - f * g) + c * (d * h - e * g);
    [
        [(e * i - f * h), (c * h - b * i), (b * f - c * e)],
        [(f * g - d * i), (a * i - c * g), (c * d - a * f)],
        [(d * h - e * g), (b * g - a * h), (a * e - b * d)],
    ]
    .map(|row| row.map(|v| v / det))
}

/// Camera channel (0 R, 1 G, 2 B) of each position in the 2x2 block: R G / G B.
const CHANNEL_OF_POSITION: [usize; 4] = [0, 1, 1, 2];

/// Brightens the mid tones like the camera's JPEG: adds `LIFT * v * (1 - v)` to each encoded
/// value. Its slope is finite at black, so noise in the shadows is not amplified.
const LIFT: f32 = 0.5;
/// Share of the S-curve added to the lift: the camera's contrast. Its soft top keeps the
/// highlights' detail.
const CONTRAST: f32 = 0.35;

/// The fixed look, the same for every photo: for linear sRGB in 0..=1 (after the matrix), the
/// value the shader writes, in 0..=1. Black stays 0 and white stays 1. Per channel, so a grey
/// stays grey.
pub fn look(linear: [f32; 3]) -> [f32; 3] {
    linear.map(|c| {
        let c = c.clamp(0.0, 1.0);
        let v = if c <= 0.0031308 {
            12.92 * c
        } else {
            1.055 * c.powf(1.0 / 2.4) - 0.055
        };
        let w = v + LIFT * v * (1.0 - v);
        (1.0 - CONTRAST) * w + CONTRAST * w * w * (3.0 - 2.0 * w)
    })
}

/// Share of the camera's R, G and B in the monochrome view: that of their photosites, so grey is
/// the light the sensor collected, whatever its color.
const MONO: [f32; 3] = [0.25, 0.5, 0.25];

/// Floats the shader reads: see the layout comment in `render.wgsl`. Padded to whole vec4s.
const PARAMS: usize = 32;

/// The compiled shader. Create it once.
pub struct Renderer {
    pipeline: wgpu::RenderPipeline,
    layout: wgpu::BindGroupLayout,
}

/// A photo in graphics memory. Upload it once, then render any number of views.
pub struct GpuPhoto {
    view: wgpu::TextureView,
    /// Every shader parameter except the view, which `render` fills in.
    base: [f32; PARAMS],
    /// The same for the monochrome view.
    mono: [f32; PARAMS],
    /// The camera's notes on the shot, from the file the photo was read from.
    pub shot: Shot,
}

impl GpuPhoto {
    /// Width and height of the upright photo, after its orientation is applied.
    pub fn size(&self) -> [u32; 2] {
        [self.base[24] as u32, self.base[25] as u32]
    }
}

impl Renderer {
    pub fn new(device: &wgpu::Device) -> Self {
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("render"),
            source: wgpu::ShaderSource::Wgsl(include_str!("render.wgsl").into()),
        });
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: None,
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Uint,
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
            ],
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: None,
            bind_group_layouts: &[Some(&layout)],
            immediate_size: 0,
        });
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: None,
            layout: Some(&pipeline_layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs"),
                compilation_options: Default::default(),
                buffers: &[],
            },
            primitive: Default::default(),
            depth_stencil: None,
            multisample: Default::default(),
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format: FORMAT,
                    blend: None,
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            multiview_mask: None,
            cache: None,
        });
        Self { pipeline, layout }
    }

    pub fn upload(&self, device: &wgpu::Device, queue: &wgpu::Queue, photo: &RawPhoto) -> GpuPhoto {
        let (w, h) = (photo.width, photo.height);
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: None,
            size: wgpu::Extent3d {
                width: w,
                height: h,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::R16Uint,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        let mut bytes = Vec::with_capacity(photo.cfa.len() * 2);
        for sample in &photo.cfa {
            bytes.extend_from_slice(&sample.to_ne_bytes());
        }
        queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture: &texture,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            &bytes,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(w * 2),
                rows_per_image: Some(h),
            },
            wgpu::Extent3d {
                width: w,
                height: h,
                depth_or_array_layers: 1,
            },
        );

        let exposure = 2f32.powf(photo.baseline_ev);
        let matrix = srgb_from_camera(photo.xyz_to_cam);
        let mut base = [0f32; PARAMS];
        base[0..4].copy_from_slice(&photo.black);
        for (pos, gain) in base[4..8].iter_mut().enumerate() {
            *gain = photo.wb[CHANNEL_OF_POSITION[pos]] / (photo.white - photo.black[pos]);
        }
        for (r, row) in matrix.iter().enumerate() {
            for (c, v) in row.iter().enumerate() {
                base[8 + 4 * r + c] = v * exposure;
            }
        }
        base[23] = f32::from(photo.orientation);
        base[28] = LIFT;
        base[29] = CONTRAST;
        let (w, h) = (w as f32, h as f32);
        // Orientations 5 to 8 turn the photo a quarter turn, so it is taller than wide.
        let (uw, uh) = if photo.orientation >= 5 {
            (h, w)
        } else {
            (w, h)
        };
        base[24..28].copy_from_slice(&[uw, uh, w, h]);

        let mut mono = base;
        for pos in 0..4 {
            mono[4 + pos] = 1.0 / (photo.white - photo.black[pos]);
        }
        for row in 0..3 {
            for (c, share) in MONO.iter().enumerate() {
                mono[8 + 4 * row + c] = share * exposure;
            }
        }

        let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
        GpuPhoto {
            view,
            base,
            mono,
            shot: photo.shot.clone(),
        }
    }

    /// Renders `view` into a new `size[0]` x `size[1]` texture with the photo's orientation
    /// applied, in grey if `mono`. The texture can be sampled and copied from.
    pub fn render(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        photo: &GpuPhoto,
        view: View,
        size: [u32; 2],
        mono: bool,
    ) -> wgpu::Texture {
        let [ow, oh] = size.map(|s| s.max(1));
        let (out_w, out_h) = (ow as f32, oh as f32);
        let (uw, uh) = (photo.base[24], photo.base[25]);
        let (origin, scale) = match view {
            View::Fit => {
                let scale = (out_w / uw).min(out_h / uh);
                let origin = [
                    uw / 2.0 - out_w / (2.0 * scale),
                    uh / 2.0 - out_h / (2.0 * scale),
                ];
                (origin, scale)
            }
            View::Actual { origin } => (origin, 1.0),
        };
        // Each call has its own parameters, so concurrent renders cannot overwrite each other.
        let mut params = if mono { photo.mono } else { photo.base };
        params[20..23].copy_from_slice(&[origin[0], origin[1], scale]);
        let bytes: Vec<u8> = params.iter().flat_map(|v| v.to_ne_bytes()).collect();
        let params_buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: None,
            size: bytes.len() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        queue.write_buffer(&params_buffer, 0, &bytes);
        let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: None,
            layout: &self.layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(&photo.view),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: params_buffer.as_entire_binding(),
                },
            ],
        });

        let target = device.create_texture(&wgpu::TextureDescriptor {
            label: None,
            size: wgpu::Extent3d {
                width: ow,
                height: oh,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: FORMAT,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                | wgpu::TextureUsages::TEXTURE_BINDING
                | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let target_view = target.create_view(&wgpu::TextureViewDescriptor::default());
        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: None,
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &target_view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            pass.set_pipeline(&self.pipeline);
            pass.set_bind_group(0, &bind_group, &[]);
            pass.draw(0..3, 0..1);
        }
        queue.submit([encoder.finish()]);
        target
    }
}
