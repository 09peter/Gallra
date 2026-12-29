//! The GPU that a test file shares. Each test file is its own process and creates one instance
//! here, once, and never drops it: the system's Vulkan loader crashes when one thread closes an
//! instance while another thread uses its own. Tests take clones of these handles.
//! Every test file uses only part of this module, so unused items are allowed.
#![allow(dead_code)]

use std::sync::{Arc, LazyLock};

use eframe::{egui, egui_wgpu, wgpu};

struct Shared {
    instance: wgpu::Instance,
    adapter: wgpu::Adapter,
    device: wgpu::Device,
    queue: wgpu::Queue,
}

static SHARED: LazyLock<Shared> = LazyLock::new(|| {
    let instance = wgpu::Instance::default();
    let adapter =
        pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions::default()))
            .expect("no usable GPU adapter");
    let (device, queue) =
        pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor::default()))
            .expect("GPU adapter refused a device");
    Shared {
        instance,
        adapter,
        device,
        queue,
    }
});

/// A clone of the shared device and queue.
pub fn device() -> (wgpu::Device, wgpu::Queue) {
    (SHARED.device.clone(), SHARED.queue.clone())
}

/// A render state as a window gives one, on the shared GPU, with its own egui renderer for
/// `format`.
pub fn render_state(format: wgpu::TextureFormat) -> egui_wgpu::RenderState {
    let s = &*SHARED;
    let renderer =
        egui_wgpu::Renderer::new(&s.device, format, egui_wgpu::RendererOptions::default());
    egui_wgpu::RenderState {
        adapter: s.adapter.clone(),
        available_adapters: Vec::new(),
        instance: s.instance.clone(),
        device: s.device.clone(),
        queue: s.queue.clone(),
        target_format: format,
        renderer: Arc::new(egui::mutex::RwLock::new(renderer)),
    }
}
