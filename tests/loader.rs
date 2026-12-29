mod common;

use eframe::{egui_wgpu, wgpu};
use gallra::decode::RawPhoto;
use gallra::loader::{Loader, Slot};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, mpsc};

const XYZ_TO_SRGB: [[f32; 3]; 3] = [
    [3.2404542, -1.5371385, -0.4985314],
    [-0.969266, 1.8760108, 0.041556],
    [0.0556434, -0.2040259, 1.0572252],
];

fn gpu() -> egui_wgpu::RenderState {
    common::render_state(wgpu::TextureFormat::Rgba8Unorm)
}

fn synthetic() -> RawPhoto {
    RawPhoto {
        width: 4,
        height: 4,
        cfa: vec![1000; 16],
        black: [0.0; 4],
        white: 65535.0,
        wb: [1.0; 3],
        xyz_to_cam: XYZ_TO_SRGB,
        baseline_ev: 0.0,
        orientation: 1,
        shot: Default::default(),
    }
}

fn names(n: usize) -> Vec<PathBuf> {
    (0..n)
        .map(|i| PathBuf::from(format!("/photos/p{i}.NEF")))
        .collect()
}

fn refs(paths: &[PathBuf]) -> Vec<&Path> {
    paths.iter().map(PathBuf::as_path).collect()
}

/// A loader whose `wake` sends on the returned channel.
fn loader(
    open: impl Fn(&Path) -> anyhow::Result<RawPhoto> + Send + Sync + 'static,
) -> (Loader, mpsc::Receiver<()>) {
    let (wake_tx, wake_rx) = mpsc::channel();
    let wake = move || {
        let _ = wake_tx.send(());
    };
    (Loader::new(gpu(), open, wake), wake_rx)
}

/// Shows the list and waits for a wake-up until `done` holds, at most 100 times.
fn settle(
    loader: &mut Loader,
    wakes: &mpsc::Receiver<()>,
    folder: &Path,
    photos: &[&Path],
    current: Option<usize>,
    done: impl Fn(&Loader) -> bool,
) {
    loader.show(folder, photos, current);
    for _ in 0..100 {
        if done(loader) {
            return;
        }
        wakes.recv().expect("loader stopped");
        loader.show(folder, photos, current);
    }
    panic!("loader did not settle");
}

#[test]
fn photo_and_thumbnail_are_made_once() {
    let opened = Arc::new(Mutex::new(0));
    let count = opened.clone();
    let (mut loader, wakes) = loader(move |_| {
        *count.lock().unwrap() += 1;
        Ok(synthetic())
    });
    let paths = names(1);
    let folder = Path::new("/photos");
    settle(&mut loader, &wakes, folder, &refs(&paths), Some(0), |l| {
        matches!(l.photo(&paths[0]), Slot::Ready(_))
            && matches!(l.thumbnail(&paths[0]), Slot::Ready(_))
    });
    assert_eq!(*opened.lock().unwrap(), 1);
}

#[test]
fn wanted_photos_are_opened_before_any_thumbnail() {
    // Each open waits for a release, so only the freed worker picks, one step at a time.
    let (opened_tx, opened) = mpsc::channel::<PathBuf>();
    let (release_tx, release_rx) = mpsc::channel::<()>();
    let release_rx = Mutex::new(release_rx);
    let (mut loader, _wakes) = loader(move |path| {
        opened_tx.send(path.to_path_buf()).unwrap();
        let _ = release_rx.lock().unwrap().recv();
        Ok(synthetic())
    });
    let paths = names(10);
    loader.show(Path::new("/photos"), &refs(&paths), Some(5));
    // The window for current 5 is 2..=9: three behind, the current one and eight ahead.
    let window: Vec<PathBuf> = (2..10).map(|i| paths[i].clone()).collect();
    let mut opens: Vec<PathBuf> = (0..2).map(|_| opened.recv().unwrap()).collect();
    for _ in 2..8 {
        release_tx.send(()).unwrap();
        opens.push(opened.recv().unwrap());
    }
    for p in &opens {
        assert!(
            window.contains(p),
            "{p:?} opened before the window was done"
        );
    }
    release_tx.send(()).unwrap();
    let next = opened.recv().unwrap();
    assert!(
        next == paths[0] || next == paths[1],
        "thumbnail came too early: {next:?}"
    );
}

#[test]
fn panicking_open_fails_and_the_worker_carries_on() {
    let bad = names(2)[0].clone();
    let (mut loader, wakes) = loader(move |path| {
        if path == bad {
            panic!("broken file");
        }
        Ok(synthetic())
    });
    let paths = names(2);
    settle(
        &mut loader,
        &wakes,
        Path::new("/photos"),
        &refs(&paths),
        Some(0),
        |l| {
            matches!(l.photo(&paths[1]), Slot::Ready(_))
                && matches!(l.photo(&paths[0]), Slot::Failed(_))
        },
    );
}

#[test]
fn photos_leaving_the_window_give_up_their_memory() {
    let (mut loader, wakes) = loader(|_| Ok(synthetic()));
    let paths = names(10);
    let folder = Path::new("/photos");
    settle(&mut loader, &wakes, folder, &refs(&paths), Some(0), |l| {
        matches!(l.photo(&paths[0]), Slot::Ready(_))
    });
    loader.show(folder, &refs(&paths), Some(9));
    assert!(matches!(loader.photo(&paths[0]), Slot::Loading));
}

#[test]
fn changing_folder_forgets_thumbnails() {
    let (mut loader, wakes) = loader(|_| Ok(synthetic()));
    let paths = names(1);
    settle(
        &mut loader,
        &wakes,
        Path::new("/a"),
        &refs(&paths),
        Some(0),
        |l| matches!(l.thumbnail(&paths[0]), Slot::Ready(_)),
    );
    loader.show(Path::new("/b"), &[], None);
    assert!(matches!(loader.thumbnail(&paths[0]), Slot::Loading));
}

#[test]
fn dropping_the_loader_does_not_wait_for_a_slow_file() {
    let (entered_tx, entered) = mpsc::channel::<()>();
    let (_never_tx, never_rx) = mpsc::channel::<()>();
    let never_rx = Mutex::new(never_rx);
    let (mut loader, _wakes) = loader(move |_| {
        entered_tx.send(()).unwrap();
        let _ = never_rx.lock().unwrap().recv();
        Ok(synthetic())
    });
    let paths = names(1);
    loader.show(Path::new("/photos"), &refs(&paths), Some(0));
    entered.recv().unwrap();
    drop(loader);
}
