//! Opens photos in the background, so that the next one is ready before it is asked for.
//!
//! What is wanted, most urgent first: the current photo, the next [`AHEAD`] photos, the
//! previous [`BEHIND`] photos, then a thumbnail for every other photo, nearest to the current
//! one first. A worker that becomes free always takes the most urgent photo that is missing
//! at that moment, so moving or changing folder takes effect at once and old wishes are
//! forgotten. A file is never opened twice for the same result: opening a wanted photo also
//! makes its thumbnail.

use crate::decode::RawPhoto;
use crate::render::{GpuPhoto, Renderer, View};
use eframe::{egui, egui_wgpu, wgpu};
use std::collections::{HashMap, HashSet};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::thread;

/// Photos kept ready after and before the current one.
pub const AHEAD: usize = 8;
pub const BEHIND: usize = 3;

/// Pixels of a thumbnail: twice the 156 x 104 points it is drawn at in the filmstrip.
pub const THUMBNAIL: [u32; 2] = [312, 208];

/// Each decoder already spreads over every core with rayon, so two photos in flight keep the
/// next one ready without starving the interface thread on a shared machine.
const WORKERS: usize = 2;

#[derive(Debug, Clone, PartialEq)]
pub enum Slot<T> {
    Loading,
    Ready(T),
    /// Why the photo could not be opened. It is not tried again until the folder is reopened.
    Failed(String),
}

pub struct Loader {
    shared: Arc<Shared>,
    gpu: egui_wgpu::RenderState,
    /// The folder, and the photos and current one the wish list was made for.
    folder: PathBuf,
    listed: Vec<PathBuf>,
    current: Option<usize>,
    /// Textures dropped in the last frame, and in the frame before. egui may still draw a
    /// texture in the frame it is dropped, so each list is freed one frame later.
    retiring: Vec<egui::TextureId>,
    retired: Vec<egui::TextureId>,
}

/// Everything the workers and the interface thread share.
struct Shared {
    state: Mutex<State>,
    ready: Condvar,
}

#[derive(Default)]
struct State {
    stop: bool,
    /// Bumped on a folder change, so that work started for the old folder is thrown away.
    generation: u64,
    /// Most urgent first. Photos come before thumbnails.
    want: Vec<Want>,
    /// Paths a worker is opening right now.
    busy: HashSet<PathBuf>,
    photos: HashMap<PathBuf, Slot<Arc<GpuPhoto>>>,
    thumbs: HashMap<PathBuf, Thumb>,
    /// Thumbnails rendered but not yet registered with egui.
    pending: Vec<PathBuf>,
}

struct Want {
    path: PathBuf,
    photo: bool,
}

enum Thumb {
    Pending(wgpu::Texture),
    Ready(egui::TextureId),
    Failed(String),
}

fn lock(shared: &Shared) -> MutexGuard<'_, State> {
    shared.state.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Loader {
    /// `open` reads a photo, normally [`crate::decode::open_nef`]. `wake` is called from a
    /// worker each time something became ready or failed.
    pub fn new(
        gpu: egui_wgpu::RenderState,
        open: impl Fn(&Path) -> anyhow::Result<RawPhoto> + Send + Sync + 'static,
        wake: impl Fn() + Send + Sync + 'static,
    ) -> Self {
        let shared = Arc::new(Shared {
            state: Mutex::default(),
            ready: Condvar::new(),
        });
        let renderer = Arc::new(Renderer::new(&gpu.device));
        let (open, wake) = (Arc::new(open), Arc::new(wake));
        for _ in 0..WORKERS {
            let (shared, renderer, open, wake) =
                (shared.clone(), renderer.clone(), open.clone(), wake.clone());
            let (device, queue) = (gpu.device.clone(), gpu.queue.clone());
            thread::spawn(move || {
                work(&shared, &device, &queue, &renderer, &*open, &*wake);
            });
        }
        Self {
            shared,
            gpu,
            folder: PathBuf::new(),
            listed: Vec::new(),
            current: None,
            retiring: Vec::new(),
            retired: Vec::new(),
        }
    }

    /// Says what is on screen: the photos of the filmstrip in order, and the current one.
    /// Call it at the start of every frame; it is cheap when nothing changed and never blocks.
    ///
    /// Photos outside the wanted range give up their graphics memory. Thumbnails stay while
    /// their photo is in `folder`, even when the filter hides it.
    pub fn show(&mut self, folder: &Path, photos: &[&Path], current: Option<usize>) {
        for id in std::mem::take(&mut self.retired) {
            self.gpu.renderer.write().free_texture(&id);
        }
        self.retired = std::mem::take(&mut self.retiring);

        let mut st = lock(&self.shared);
        if folder != self.folder {
            self.folder = folder.to_path_buf();
            self.listed.clear();
            st.generation += 1;
            st.want.clear();
            st.photos.clear();
            st.pending.clear();
            for (_, thumb) in st.thumbs.drain() {
                if let Thumb::Ready(id) = thumb {
                    self.retiring.push(id);
                }
            }
        }
        if self.current != current
            || !self
                .listed
                .iter()
                .map(PathBuf::as_path)
                .eq(photos.iter().copied())
        {
            self.current = current;
            self.listed = photos.iter().map(|p| p.to_path_buf()).collect();
            let want = plan(photos, current);
            let State { photos: map, .. } = &mut *st;
            map.retain(|path, slot| {
                matches!(slot, Slot::Failed(_)) || want.iter().any(|w| w.photo && w.path == *path)
            });
            st.want = want;
            self.shared.ready.notify_all();
        }

        for path in std::mem::take(&mut st.pending) {
            if let Some(Thumb::Pending(texture)) = st.thumbs.remove(&path) {
                let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
                let id = self.gpu.renderer.write().register_native_texture(
                    &self.gpu.device,
                    &view,
                    wgpu::FilterMode::Linear,
                );
                st.thumbs.insert(path, Thumb::Ready(id));
            }
        }
    }

    pub fn photo(&self, path: &Path) -> Slot<Arc<GpuPhoto>> {
        lock(&self.shared)
            .photos
            .get(path)
            .cloned()
            .unwrap_or(Slot::Loading)
    }

    /// Drops what was read for each of `paths`, so they are read again when wanted. For files
    /// that changed. All of them at once: a second call would throw away the read the first
    /// one started. Work in progress is thrown away too, since it may have read the old file.
    pub fn forget(&mut self, paths: &[PathBuf]) {
        if paths.is_empty() {
            return;
        }
        let mut st = lock(&self.shared);
        st.generation += 1;
        for path in paths {
            st.photos.remove(path);
            if let Some(Thumb::Ready(id)) = st.thumbs.remove(path) {
                self.retiring.push(id);
            }
        }
        // The wish list is unchanged, so only the workers can notice the photos are missing again.
        self.shared.ready.notify_all();
    }

    /// The whole upright photo fitted into [`THUMBNAIL`], transparent around it.
    pub fn thumbnail(&self, path: &Path) -> Slot<egui::TextureId> {
        match lock(&self.shared).thumbs.get(path) {
            Some(Thumb::Ready(id)) => Slot::Ready(*id),
            Some(Thumb::Failed(reason)) => Slot::Failed(reason.clone()),
            _ => Slot::Loading,
        }
    }
}

impl Drop for Loader {
    /// Workers stop after their current file; the drop does not wait for it.
    fn drop(&mut self) {
        lock(&self.shared).stop = true;
        self.shared.ready.notify_all();
    }
}

/// The wish list: the current photo, then the next [`AHEAD`] and the previous [`BEHIND`]
/// photos, then a thumbnail for every other photo, nearest to the current one first.
fn plan(photos: &[&Path], current: Option<usize>) -> Vec<Want> {
    let n = photos.len();
    let mut window = Vec::new();
    let mut rest: Vec<usize> = (0..n).collect();
    if let Some(c) = current.filter(|&c| c < n) {
        let lo = c.saturating_sub(BEHIND);
        let hi = (c + AHEAD).min(n - 1);
        window.extend(std::iter::once(c).chain(c + 1..=hi).chain((lo..c).rev()));
        rest.retain(|&i| i < lo || i > hi);
        rest.sort_by_key(|&i| i.abs_diff(c));
    }
    window
        .into_iter()
        .map(|i| (i, true))
        .chain(rest.into_iter().map(|i| (i, false)))
        .map(|(i, photo)| Want {
            path: photos[i].to_path_buf(),
            photo,
        })
        .collect()
}

/// The most urgent path that is missing and not being opened. Marks it as busy.
fn pick(st: &mut State) -> Option<(PathBuf, u64)> {
    let path = st
        .want
        .iter()
        .find(|w| {
            !st.busy.contains(&w.path)
                && (!st.thumbs.contains_key(&w.path)
                    || (w.photo && !st.photos.contains_key(&w.path)))
        })?
        .path
        .clone();
    st.busy.insert(path.clone());
    Some((path, st.generation))
}

fn work(
    shared: &Shared,
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    renderer: &Renderer,
    open: &dyn Fn(&Path) -> anyhow::Result<RawPhoto>,
    wake: &dyn Fn(),
) {
    loop {
        let (path, generation) = {
            let mut st = lock(shared);
            loop {
                if st.stop {
                    return;
                }
                if let Some(job) = pick(&mut st) {
                    break job;
                }
                st = shared
                    .ready
                    .wait(st)
                    .unwrap_or_else(PoisonError::into_inner);
            }
        };

        let made = catch_unwind(AssertUnwindSafe(|| -> anyhow::Result<_> {
            let raw = open(&path)?;
            let photo = renderer.upload(device, queue, &raw);
            drop(raw);
            let thumb = renderer.render(device, queue, &photo, View::Fit, THUMBNAIL, false);
            Ok((Arc::new(photo), thumb))
        }))
        .unwrap_or_else(|_| Err(anyhow::anyhow!("decoder panicked")))
        .map_err(|e| format!("{e:#}"));

        let mut st = lock(shared);
        st.busy.remove(&path);
        if generation == st.generation {
            match made {
                Ok((photo, thumb)) => {
                    if st
                        .want
                        .iter()
                        .take_while(|w| w.photo)
                        .any(|w| w.path == path)
                    {
                        st.photos.insert(path.clone(), Slot::Ready(photo));
                    }
                    if !st.thumbs.contains_key(&path) {
                        st.thumbs.insert(path.clone(), Thumb::Pending(thumb));
                        st.pending.push(path);
                    }
                }
                Err(reason) => {
                    st.photos
                        .entry(path.clone())
                        .or_insert(Slot::Failed(reason.clone()));
                    st.thumbs.entry(path).or_insert(Thumb::Failed(reason));
                }
            }
        }
        drop(st);
        wake();
    }
}
