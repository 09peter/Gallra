#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use eframe::egui;
use gallra::app::{App, Exporter};
use gallra::cull::Place;
use gallra::theme;
use gallra::window::Chrome;
use std::collections::BTreeMap;
use std::ffi::{OsStr, OsString};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// The place is written at most this often while it changes.
const PLACE_EVERY: Duration = Duration::from_secs(2);

struct Shell {
    app: App,
    chrome: Chrome,
    /// The folder last written to the config file.
    saved: Option<PathBuf>,
    /// The place last written, and the one waiting for its turn to be written.
    saved_place: Option<(PathBuf, Place)>,
    waiting: Option<(PathBuf, Place)>,
    written: Option<Instant>,
}

impl eframe::App for Shell {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        self.app.show(ui);
        self.chrome.show(ui.ctx(), self.app.lifted());
        if let Some(folder) = self
            .app
            .folder()
            .filter(|f| Some(*f) != self.saved.as_deref())
        {
            save_folder(folder);
            self.saved = Some(folder.to_path_buf());
        }
        if let (Some(folder), Some(place)) = (self.app.folder(), self.app.place()) {
            let now = (folder.to_path_buf(), place);
            if self.saved_place.as_ref() != Some(&now) {
                self.waiting = Some(now);
            }
        }
        if let Some((folder, place)) = self.waiting.take() {
            if self.written.is_none_or(|t| t.elapsed() >= PLACE_EVERY) {
                save_place(&folder, &place);
                self.written = Some(Instant::now());
                self.saved_place = Some((folder, place));
            } else {
                self.waiting = Some((folder, place));
                ui.ctx().request_repaint_after(PLACE_EVERY);
            }
        }
    }

    /// The place is saved as the app closes, whatever the two-second limit says.
    fn on_exit(&mut self) {
        if let (Some(folder), Some(place)) = (self.app.folder(), self.app.place()) {
            save_place(folder, &place);
        }
    }

    // The clear color shows before the first frame and while resizing.
    fn clear_color(&self, _visuals: &egui::Visuals) -> [f32; 4] {
        theme::GROUND.to_normalized_gamma_f32()
    }
}

fn main() -> eframe::Result {
    let options = eframe::NativeOptions {
        viewport: viewport(),
        wgpu_options: eframe::WgpuConfiguration {
            wgpu_setup: eframe::egui_wgpu::WgpuSetup::CreateNew(gallra::render::gpu_setup()),
            ..Default::default()
        },
        ..Default::default()
    };
    let start = load_folder();
    // The place is only for the folder it was saved with.
    let place = read_place()
        .filter(|(folder, _)| Some(folder) == start.as_ref())
        .map(|(_, place)| place)
        .unwrap_or_default();
    let result = eframe::run_native(
        "Gallra",
        options,
        Box::new(move |cc| {
            let gpu = cc
                .wgpu_render_state
                .clone()
                .ok_or("no usable graphics card was found")?;
            let mut chrome = Chrome::default();
            chrome.attach(cc);
            let app = App::new(
                gpu,
                &cc.egui_ctx,
                gallra::decode::open_nef,
                start.clone(),
                place.clone(),
                exporter(cc),
            );
            Ok(Box::new(Shell {
                app,
                chrome,
                saved: start.clone(),
                saved_place: None,
                waiting: None,
                written: None,
            }))
        }),
    );
    if let Err(e) = &result {
        report(&e.to_string());
    }
    result
}

/// Exports go through DaVinci Resolve, on the systems this app offers that on. A `grade.drx`
/// next to `folder.txt` is the grade for when Resolve does not give one out.
#[cfg(any(windows, target_os = "macos"))]
fn exporter(cc: &eframe::CreationContext<'_>) -> Option<Exporter> {
    let grade = config_file().map(|f| f.with_file_name("grade.drx"));
    let owner = Owner::of(cc)?;
    Some(Exporter {
        resolve: gallra::resolve::Resolve::new(grade)?,
        pick: Box::new(move |answer| {
            // Made here, as a Mac needs its main thread for it, and waited for elsewhere.
            let folder = rfd::AsyncFileDialog::new()
                .set_title("Choose where to copy the photos")
                .set_can_create_directories(true)
                .set_parent(&owner)
                .pick_folder();
            std::thread::spawn(move || {
                answer(pollster::block_on(folder).map(|f| f.path().to_path_buf()));
            });
        }),
    })
}

#[cfg(not(any(windows, target_os = "macos")))]
fn exporter(_: &eframe::CreationContext<'_>) -> Option<Exporter> {
    None
}

/// The app's window, so that the folder dialog stays in front of it.
#[cfg(any(windows, target_os = "macos"))]
struct Owner {
    window: raw_window_handle::RawWindowHandle,
    display: raw_window_handle::RawDisplayHandle,
}

#[cfg(any(windows, target_os = "macos"))]
impl Owner {
    fn of(cc: &eframe::CreationContext<'_>) -> Option<Self> {
        use raw_window_handle::{HasDisplayHandle, HasWindowHandle};
        Some(Self {
            window: cc.window_handle().ok()?.as_raw(),
            display: cc.display_handle().ok()?.as_raw(),
        })
    }
}

#[cfg(any(windows, target_os = "macos"))]
impl raw_window_handle::HasWindowHandle for Owner {
    fn window_handle(
        &self,
    ) -> Result<raw_window_handle::WindowHandle<'_>, raw_window_handle::HandleError> {
        // SAFETY: this is the app's only window, and the app owns this struct, so the window
        // outlives it.
        Ok(unsafe { raw_window_handle::WindowHandle::borrow_raw(self.window) })
    }
}

#[cfg(any(windows, target_os = "macos"))]
impl raw_window_handle::HasDisplayHandle for Owner {
    fn display_handle(
        &self,
    ) -> Result<raw_window_handle::DisplayHandle<'_>, raw_window_handle::HandleError> {
        // SAFETY: as for the window.
        Ok(unsafe { raw_window_handle::DisplayHandle::borrow_raw(self.display) })
    }
}

/// Maximised, at least 960 x 640. Windows and Linux draw their own title bar; a Mac keeps its
/// system buttons over a transparent title bar.
fn viewport() -> egui::ViewportBuilder {
    let v = egui::ViewportBuilder::default()
        .with_title("Gallra")
        .with_inner_size([1280.0, 800.0])
        .with_min_inner_size([960.0, 640.0])
        .with_maximized(true);
    if cfg!(target_os = "macos") {
        v.with_titlebar_shown(false)
            .with_title_shown(false)
            .with_fullsize_content_view(true)
    } else {
        v.with_decorations(false)
    }
}

/// Shows why the app cannot start, since a Windows app without a console shows nothing.
fn report(message: &str) {
    eprintln!("Gallra cannot start: {message}");
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const NO_WINDOW: u32 = 0x0800_0000;
        let _ = std::process::Command::new("powershell")
            .args([
                "-NoProfile",
                "-Command",
                "Add-Type -AssemblyName PresentationFramework; [System.Windows.MessageBox]::Show($env:GALLRA_ERROR, 'Gallra')",
            ])
            .env("GALLRA_ERROR", message)
            .creation_flags(NO_WINDOW)
            .status();
    }
    #[cfg(target_os = "macos")]
    {
        let _ = std::process::Command::new("osascript")
            .args([
                "-e",
                "on run argv",
                "-e",
                "display dialog (item 1 of argv) with title \"Gallra\" buttons {\"OK\"} with icon stop",
                "-e",
                "end run",
            ])
            .arg(message)
            .status();
    }
}

/// `%APPDATA%\Gallra\folder.txt`, `~/Library/Application Support/Gallra/folder.txt` on a Mac,
/// or `$XDG_CONFIG_HOME` (else `~/.config`) `/Gallra/folder.txt` elsewhere.
fn config_file() -> Option<PathBuf> {
    let dir = if cfg!(windows) {
        PathBuf::from(std::env::var_os("APPDATA")?)
    } else if cfg!(target_os = "macos") {
        PathBuf::from(std::env::var_os("HOME")?).join("Library/Application Support")
    } else {
        match std::env::var_os("XDG_CONFIG_HOME").filter(|v| !v.is_empty()) {
            Some(dir) => PathBuf::from(dir),
            None => PathBuf::from(std::env::var_os("HOME")?).join(".config"),
        }
    };
    Some(dir.join("Gallra").join("folder.txt"))
}

/// The saved folder. A missing or unreadable file means no folder.
fn load_folder() -> Option<PathBuf> {
    let bytes = fs::read(config_file()?).ok()?;
    Some(PathBuf::from(from_bytes(&bytes))).filter(|p| !p.as_os_str().is_empty())
}

/// Failures are ignored: the app carries on without remembering the folder.
fn save_folder(folder: &Path) {
    if let Some(file) = config_file() {
        if let Some(dir) = file.parent() {
            let _ = fs::create_dir_all(dir);
        }
        let _ = fs::write(file, to_bytes(folder.as_os_str()));
    }
}

/// `place.txt` next to `folder.txt`. Failures are ignored, as for the folder.
fn save_place(folder: &Path, place: &Place) {
    let Some(file) = config_file().map(|f| f.with_file_name("place.txt")) else {
        return;
    };
    if let Some(dir) = file.parent() {
        let _ = fs::create_dir_all(dir);
    }
    // Written beside the file and renamed, so that a crash never leaves half a place.
    let temp = file.with_extension("tmp");
    if fs::write(&temp, place_bytes(folder, place)).is_ok() {
        let _ = fs::rename(temp, file);
    }
}

/// The saved place and the folder it belongs to. A missing or damaged file means no place.
fn read_place() -> Option<(PathBuf, Place)> {
    let file = config_file()?.with_file_name("place.txt");
    parse_place(&fs::read(file).ok()?)
}

/// Layout: the folder as a block, the filter level, the number of photos, then per photo its
/// level and its file name as a block. A block is a 4-byte little-endian length and the bytes.
fn place_bytes(folder: &Path, place: &Place) -> Vec<u8> {
    let mut bytes = Vec::new();
    put_block(&mut bytes, &to_bytes(folder.as_os_str()));
    bytes.push(place.min_stars);
    bytes.push(place.photos.len() as u8);
    for (level, name) in &place.photos {
        bytes.push(*level);
        put_block(&mut bytes, &to_bytes(name));
    }
    bytes
}

fn parse_place(mut bytes: &[u8]) -> Option<(PathBuf, Place)> {
    let folder = PathBuf::from(from_bytes(take_block(&mut bytes)?));
    let min_stars = take_byte(&mut bytes)?;
    let count = take_byte(&mut bytes)?;
    let mut photos = BTreeMap::new();
    for _ in 0..count {
        let level = take_byte(&mut bytes)?;
        let name = from_bytes(take_block(&mut bytes)?);
        photos.insert(level, name);
    }
    let levels_ok = min_stars <= 5 && photos.keys().all(|&level| level <= 5);
    (bytes.is_empty() && levels_ok && !folder.as_os_str().is_empty())
        .then_some((folder, Place { min_stars, photos }))
}

fn put_block(bytes: &mut Vec<u8>, block: &[u8]) {
    bytes.extend_from_slice(&(block.len() as u32).to_le_bytes());
    bytes.extend_from_slice(block);
}

fn take<'a>(bytes: &mut &'a [u8], n: usize) -> Option<&'a [u8]> {
    let head = bytes.get(..n)?;
    *bytes = &bytes[n..];
    Some(head)
}

fn take_byte(bytes: &mut &[u8]) -> Option<u8> {
    take(bytes, 1).map(|b| b[0])
}

fn take_block<'a>(bytes: &mut &'a [u8]) -> Option<&'a [u8]> {
    let len: [u8; 4] = take(bytes, 4)?.try_into().ok()?;
    take(bytes, u32::from_le_bytes(len) as usize)
}

// Names are stored as their raw bytes, so names that are not valid Unicode survive.
#[cfg(unix)]
fn to_bytes(text: &OsStr) -> Vec<u8> {
    use std::os::unix::ffi::OsStrExt;
    text.as_bytes().to_vec()
}

#[cfg(unix)]
fn from_bytes(bytes: &[u8]) -> OsString {
    use std::os::unix::ffi::OsStrExt;
    OsStr::from_bytes(bytes).to_os_string()
}

#[cfg(windows)]
fn to_bytes(text: &OsStr) -> Vec<u8> {
    use std::os::windows::ffi::OsStrExt;
    text.encode_wide().flat_map(u16::to_le_bytes).collect()
}

#[cfg(windows)]
fn from_bytes(bytes: &[u8]) -> OsString {
    use std::os::windows::ffi::OsStringExt;
    let wide: Vec<u16> = bytes
        .as_chunks::<2>()
        .0
        .iter()
        .map(|c| u16::from_le_bytes(*c))
        .collect();
    OsString::from_wide(&wide)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_place_survives_a_round_trip_with_names_that_are_not_unicode() {
        let mut photos = BTreeMap::new();
        photos.insert(0, OsString::from("DSC_0419.NEF"));
        photos.insert(2, name_with_bad_bytes());
        let place = Place {
            min_stars: 2,
            photos,
        };
        let parsed = parse_place(&place_bytes(Path::new("D:\\Picks\\June"), &place));
        assert_eq!(parsed, Some((PathBuf::from("D:\\Picks\\June"), place)));
    }

    #[cfg(unix)]
    fn name_with_bad_bytes() -> OsString {
        use std::os::unix::ffi::OsStringExt;
        OsString::from_vec(vec![b'a', 0xff, b'.', b'N', b'E', b'F'])
    }

    #[cfg(not(unix))]
    fn name_with_bad_bytes() -> OsString {
        OsString::from("DSC_0002.NEF")
    }

    #[test]
    fn a_damaged_or_cut_off_place_is_no_place() {
        let mut photos = BTreeMap::new();
        photos.insert(1, OsString::from("DSC_0007.NEF"));
        let bytes = place_bytes(
            Path::new("/card"),
            &Place {
                min_stars: 1,
                photos,
            },
        );
        assert!(parse_place(&[]).is_none());
        for cut in 0..bytes.len() {
            assert!(parse_place(&bytes[..cut]).is_none(), "cut at {cut} parsed");
        }
        let mut extra = bytes.clone();
        extra.push(0);
        assert!(parse_place(&extra).is_none());
        let mut bad_level = bytes.clone();
        // The level byte sits before the 4-byte length and the name, whose size depends on the OS.
        let level_at = bytes.len() - to_bytes(OsStr::new("DSC_0007.NEF")).len() - 4 - 1;
        bad_level[level_at] = 9;
        assert!(parse_place(&bad_level).is_none());
    }
}
