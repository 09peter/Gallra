//! The whole window: it connects the folder tree, the filmstrip, the photo and the keyboard.

use crate::cull::{Culler, Photo, Place};
use crate::decode::RawPhoto;
use crate::export;
use crate::library;
use crate::loader::{Loader, Slot};
use crate::overlay::{
    self, ExportAction, ExportDialog, Message, MoveAction, MoveDialog, PromptAction,
};
use crate::panel::{self, Action, Panel};
use crate::photo::PhotoArea;
use crate::picks::{self, Moved};
use crate::ratings;
use crate::render::Renderer;
use crate::resolve::{Resolve, State};
use crate::theme::{self, Seg};
use crate::window;
use eframe::egui::{self, Event, Frame, Key, Modifiers, Sense};
use eframe::egui_wgpu;
use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread;
use std::time::{Duration, Instant, SystemTime};

/// How often the open folder is checked for still being there.
const CHECK_EVERY: Duration = Duration::from_secs(2);
/// A move or undo the system refuses, as when a photo is still open, is tried this often.
const TRIES: u32 = 20;
const TRY_WAIT: Duration = Duration::from_millis(100);

/// Where the culler goes after a load: the filter level, and the photo to select if it is there.
#[derive(Clone, Default)]
struct Target {
    min: u8,
    select: Option<PathBuf>,
}

/// One step of the undo history, kept across folders.
#[derive(Clone)]
enum Step {
    /// A rating: the photo's stars before it, and where the user was before it.
    Rate {
        folder: PathBuf,
        path: PathBuf,
        stars: u8,
        back: Target,
    },
    /// A move, and where the user was before it.
    Move {
        folder: PathBuf,
        moved: Moved,
        back: Target,
    },
}

/// A NEF file as a check last saw it. A new one is shown only once its size and time were the
/// same in two checks in a row, so that a file still being copied never shows half-finished.
#[derive(Clone)]
struct Seen {
    path: PathBuf,
    size: u64,
    time: Option<SystemTime>,
    shown: bool,
}

/// What a check found in the open folder, read in the background.
struct Scan {
    /// The folder as this check saw it, for the next check to compare with.
    seen: Arc<Vec<Seen>>,
    /// Photos that show now but did not before, with their stars. Only these are read.
    added: Vec<(PathBuf, u8)>,
    /// Some shown photo is no longer in the folder.
    removed: bool,
    /// Shown photos whose size or time changed: the loader reads them again.
    changed: Vec<PathBuf>,
}

/// A folder being read in the background.
struct Loading {
    /// Where to go in the folder: `None` for the place it was left at.
    target: Option<Target>,
    /// The folder the app was started with: when it is gone, the app shows the first screen.
    launch: bool,
}

/// A move or an undo running in the background. While one runs nothing else acts.
enum Op {
    Moving {
        folder: PathBuf,
        subfolder: String,
        count: usize,
        back: Target,
        select: Option<PathBuf>,
    },
    Undoing(Step),
}

/// What an export needs from the system.
pub struct Exporter {
    pub resolve: Resolve,
    /// Asks for a folder with the system's own dialog, and gives the answer to the function once
    /// there is one: `None` when the user cancels. Called on the interface thread, and must not
    /// wait there.
    pub pick: Box<dyn Fn(Answer)>,
}

pub type Answer = Box<dyn FnOnce(Option<PathBuf>) + Send>;

/// How far an export is. The user can go on culling while the photos are copied.
enum Export {
    /// The dialog is open, and Resolve is asked whether it is ready.
    Checking { nefs: Vec<PathBuf> },
    /// The system asks for the folder.
    Picking { nefs: Vec<PathBuf>, state: State },
    /// Copying, or making the project. `line` is the message for it, if it is still on screen.
    Running { line: String },
}

enum Fail {
    Gone,
    Unreadable,
}

enum Msg {
    Listed {
        serial: u64,
        result: Result<(Vec<Seen>, Vec<Photo>), Fail>,
    },
    Checked {
        folder: PathBuf,
        serial: u64,
        result: Result<Scan, Fail>,
    },
    Moved(Result<Moved, String>),
    Undone(Result<(), String>),
    /// Answers for the export with this number. One that was cancelled meanwhile has another.
    ResolveChecked(u64, Result<State, String>),
    Picked(u64, Option<PathBuf>),
    ExportStep(String),
    Exported(Result<String, String>),
}

pub struct App {
    ctx: egui::Context,
    tx: Sender<Msg>,
    rx: Receiver<Msg>,
    loader: Loader,
    renderer: Renderer,
    photo: PhotoArea,
    panel: Panel,
    folder: Option<PathBuf>,
    culler: Option<Culler>,
    /// The open folder is gone, or could not be read.
    gone: bool,
    unreadable: bool,
    loading: Option<Loading>,
    /// Bumped on every load, so that an answer for an earlier load is dropped.
    serial: u64,
    checked: Option<Instant>,
    checking: bool,
    history: Vec<Step>,
    /// The place of each folder opened in this session, kept while the app runs.
    places: HashMap<PathBuf, Place>,
    /// The NEF files of the open folder as the last check saw them.
    seen: Arc<Vec<Seen>>,
    /// Ctrl+Z presses not yet acted on. They wait while a folder opens or a move runs.
    undos: usize,
    op: Option<Op>,
    dialog: Option<MoveDialog>,
    /// `None` where Resolve does not run. E and its button are not there then.
    exporter: Option<Exporter>,
    export: Option<Export>,
    export_dialog: Option<ExportDialog>,
    /// Bumped on every export, so that an answer for a cancelled one is dropped.
    exports: u64,
    message: Option<Message>,
    /// The message offers Undo of the newest history step. Dropped as soon as that changes.
    offered: bool,
    /// The end-of-pass prompt was closed with Esc.
    prompt_hidden: bool,
    /// The photo is on screen at 100%, so it runs under the panel and the window buttons.
    lifted: bool,
}

impl App {
    /// `open` reads a photo, normally [`crate::decode::open_nef`]. `start` is the folder to
    /// open at once, the one that was open when the app last closed.
    pub fn new(
        gpu: egui_wgpu::RenderState,
        ctx: &egui::Context,
        open: impl Fn(&Path) -> anyhow::Result<RawPhoto> + Send + Sync + 'static,
        start: Option<PathBuf>,
        place: Place,
        exporter: Option<Exporter>,
    ) -> Self {
        theme::install(ctx);
        let (tx, rx) = mpsc::channel();
        let wake = ctx.clone();
        let mut app = Self {
            ctx: ctx.clone(),
            tx,
            rx,
            loader: Loader::new(gpu.clone(), open, move || wake.request_repaint()),
            renderer: Renderer::new(&gpu.device),
            photo: PhotoArea::new(gpu),
            panel: Panel::default(),
            folder: None,
            culler: None,
            gone: false,
            unreadable: false,
            loading: None,
            serial: 0,
            checked: None,
            checking: false,
            history: Vec::new(),
            places: HashMap::new(),
            seen: Arc::new(Vec::new()),
            undos: 0,
            op: None,
            dialog: None,
            exporter,
            export: None,
            export_dialog: None,
            exports: 0,
            message: None,
            offered: false,
            prompt_hidden: false,
            lifted: false,
        };
        if let Some(folder) = start {
            app.places.insert(folder.clone(), place);
            app.load(folder, None, true);
        }
        app
    }

    /// Draws one frame and handles its keys and clicks.
    pub fn show(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        let window = ui.max_rect();
        self.poll();
        self.check_folder(&ctx);
        if self.culler.as_ref().is_some_and(|c| !c.pass_ended()) {
            self.prompt_hidden = false;
        }
        self.keys(&ctx);
        self.pump();

        // Photos the filmstrip shows; none while busy, so that nothing is held open for a move.
        let folder = self.folder.clone().unwrap_or_default();
        let busy = self.busy();
        let (shown, current) = match &self.culler {
            Some(c) if !busy => (
                c.showing().into_iter().map(|p| p.path.as_path()).collect(),
                c.position(),
            ),
            _ => (Vec::new(), None),
        };
        self.loader.show(&folder, &shown, current);

        let shot = self
            .shown_path()
            .and_then(|path| match self.loader.photo(&path) {
                Slot::Ready(photo) => Some(photo.shot.clone()),
                _ => None,
            });
        // The photo runs under the panel only at 100%, and only while one is on screen.
        self.lifted = self.photo.zoomed() && shot.is_some();
        egui::CentralPanel::default()
            .frame(Frame::new().fill(theme::GROUND))
            .show(ui, |ui| self.photo_area(ui));

        // The panel is drawn over the photo, on the whole window.
        let mut over = ui.new_child(egui::UiBuilder::new().max_rect(window));
        let state = panel::State {
            folder: self.folder.as_deref(),
            culler: self.culler.as_ref().filter(|_| !busy),
            shot: shot.as_ref(),
            // Hidden while the folder is read again, so Undo appears once, where the list ends.
            message: self
                .message
                .as_ref()
                .filter(|_| self.loading.is_none())
                .map(|m| panel::Note {
                    text: m.text(),
                    undo: m.undo(),
                }),
            lifted: self.lifted,
        };
        let loader = &self.loader;
        let action = self.panel.show(&mut over, &state, |p| loader.thumbnail(p));
        let over_note = self.panel.note_hovered(&ctx);
        if let Some(action) = action {
            self.panel_action(action);
        }
        // A message after a move goes after its time, and an error only when it is closed. Its
        // time does not run while the folder is read again, so it stays ten seconds on screen.
        let paused = over_note || self.loading.is_some();
        if self
            .message
            .as_mut()
            .is_some_and(|m| m.expired(&ctx, paused))
        {
            self.clear_message();
        }

        let action = match (&mut self.dialog, &self.culler) {
            (Some(dialog), Some(culler)) => dialog.show(&ctx, culler),
            _ => None,
        };
        match action {
            Some(MoveAction::Cancel) => self.dialog = None,
            Some(MoveAction::Move {
                min_stars,
                subfolder,
            }) if !busy => self.start_move(min_stars, subfolder),
            _ => {}
        }
        let action = match (&mut self.export_dialog, &self.culler) {
            (Some(dialog), Some(culler)) => dialog.show(&ctx, culler),
            _ => None,
        };
        match action {
            Some(ExportAction::Cancel) => self.cancel_export(),
            Some(ExportAction::Export(min_stars)) => self.start_export(min_stars),
            None => {}
        }
    }

    /// The open folder, for the next start.
    pub fn folder(&self) -> Option<&Path> {
        self.folder.as_deref()
    }

    /// The place in the open folder, to save. `None` while no photos of a folder are open.
    pub fn place(&self) -> Option<Place> {
        self.culler.as_ref().map(Culler::place)
    }

    /// The photos of the open folder. `None` while there is none, or it is still being read.
    pub fn culler(&self) -> Option<&Culler> {
        self.culler.as_ref()
    }

    /// Whether the photo area is at 100%.
    pub fn zoomed(&self) -> bool {
        self.photo.zoomed()
    }

    /// Whether the photo area is in monochrome.
    pub fn mono(&self) -> bool {
        self.photo.mono()
    }

    /// Whether the folder tree shows instead of the filmstrip.
    pub fn folders_shown(&self) -> bool {
        self.panel.folders_shown()
    }

    /// Whether the photo is on screen at 100%: the window's buttons and the panel are drawn over it.
    pub fn lifted(&self) -> bool {
        self.lifted
    }

    fn busy(&self) -> bool {
        self.loading.is_some() || self.op.is_some()
    }

    /// Starts reading `folder` in the background. The answer comes through [`Self::poll`].
    fn load(&mut self, folder: PathBuf, target: Option<Target>, launch: bool) {
        self.remember();
        self.serial += 1;
        self.loading = Some(Loading { target, launch });
        self.folder = Some(folder.clone());
        self.culler = None;
        self.gone = false;
        self.unreadable = false;
        self.dialog = None;
        self.cancel_export();
        self.photo.reset();
        let (tx, ctx, serial) = (self.tx.clone(), self.ctx.clone(), self.serial);
        thread::spawn(move || {
            let _ = tx.send(Msg::Listed {
                serial,
                result: list(&folder),
            });
            ctx.request_repaint();
        });
    }

    /// Keeps the place of the open folder, for when the user comes back to it.
    fn remember(&mut self) {
        if let (Some(folder), Some(culler)) = (&self.folder, &self.culler) {
            self.places.insert(folder.clone(), culler.place());
        }
    }

    /// Runs `job` in the background and sends its answer.
    fn background(&self, job: impl FnOnce() -> Msg + Send + 'static) {
        let (tx, ctx) = (self.tx.clone(), self.ctx.clone());
        thread::spawn(move || {
            let _ = tx.send(job());
            ctx.request_repaint();
        });
    }

    fn poll(&mut self) {
        while let Ok(msg) = self.rx.try_recv() {
            match msg {
                Msg::Listed { serial, result } => self.listed(serial, result),
                Msg::Checked {
                    folder,
                    serial,
                    result,
                } => self.checked(folder, serial, result),
                Msg::Moved(result) => self.moved(result),
                Msg::Undone(result) => self.undone(result),
                Msg::ResolveChecked(id, result) => self.resolve_checked(id, result),
                Msg::Picked(id, folder) => self.picked(id, folder),
                Msg::ExportStep(line) => self.export_step(line),
                Msg::Exported(result) => {
                    self.export = None;
                    match result {
                        Ok(line) => self.say(line, false),
                        Err(reason) => {
                            self.say(failure_text("Couldn't finish the export.", &reason), false)
                        }
                    }
                }
            }
        }
    }

    fn listed(&mut self, serial: u64, result: Result<(Vec<Seen>, Vec<Photo>), Fail>) {
        if serial != self.serial {
            return;
        }
        let Some(loading) = self.loading.take() else {
            return;
        };
        match result {
            Ok((seen, photos)) => {
                let mut culler = Culler::new(photos);
                let mut place = self
                    .folder
                    .as_ref()
                    .and_then(|folder| self.places.get(folder))
                    .cloned()
                    .unwrap_or_default();
                // Undo and moves say the level and the photo on it; the other levels stay.
                if let Some(target) = &loading.target {
                    place.min_stars = target.min;
                    match &target.select {
                        Some(path) => {
                            let name = path.file_name().unwrap_or_default().to_os_string();
                            place.photos.insert(target.min, name)
                        }
                        None => place.photos.remove(&target.min),
                    };
                }
                culler.set_place(&place);
                self.seen = Arc::new(seen);
                self.culler = Some(culler);
            }
            Err(Fail::Gone) if loading.launch => self.folder = None,
            Err(Fail::Gone) => {
                self.gone = true;
                self.panel.show_folders();
            }
            Err(Fail::Unreadable) => self.unreadable = true,
        }
    }

    /// Every [`CHECK_EVERY`], in the background, the open folder is listed and compared with
    /// the last check. Nothing is checked while a move or an undo runs.
    fn check_folder(&mut self, ctx: &egui::Context) {
        let Some(folder) = self.folder.clone() else {
            return;
        };
        if !self.checking && !self.busy() && self.checked.is_none_or(|t| t.elapsed() >= CHECK_EVERY)
        {
            self.checking = true;
            self.checked = Some(Instant::now());
            let (serial, seen) = (self.serial, self.seen.clone());
            self.background(move || Msg::Checked {
                result: scan(&folder, &seen),
                folder,
                serial,
            });
        }
        let wait = self
            .checked
            .map_or(CHECK_EVERY, |t| CHECK_EVERY.saturating_sub(t.elapsed()));
        ctx.request_repaint_after(wait);
    }

    fn checked(&mut self, folder: PathBuf, serial: u64, result: Result<Scan, Fail>) {
        self.checking = false;
        if self.folder.as_ref() != Some(&folder) {
            return;
        }
        match result {
            Err(Fail::Gone) if !self.gone => {
                // Whatever was still loading for it is dropped with the generation.
                self.remember();
                self.serial += 1;
                self.loading = None;
                self.culler = None;
                self.dialog = None;
                self.cancel_export();
                self.gone = true;
                self.panel.show_folders();
            }
            Err(_) => {}
            Ok(_) if self.gone => {
                if !self.busy() {
                    self.load(folder, None, false);
                }
            }
            // An answer from before a rating, a move, an undo or a load brings nothing back.
            Ok(scan) if serial == self.serial && self.culler.is_some() && !self.busy() => {
                self.loader.forget(&scan.changed);
                let changed = !scan.added.is_empty() || scan.removed;
                self.seen = scan.seen;
                if changed {
                    self.refresh(scan.added);
                }
            }
            Ok(_) => {}
        }
    }

    /// Gives the open folder the photos `self.seen` now lists as shown. The stars of photos that
    /// were there already are the culler's, since they may have been rated since.
    fn refresh(&mut self, added: Vec<(PathBuf, u8)>) {
        let Some(culler) = self.culler.as_mut() else {
            return;
        };
        let mut stars: HashMap<PathBuf, u8> = culler
            .photos()
            .iter()
            .map(|p| (p.path.clone(), p.stars))
            .collect();
        stars.extend(added);
        let photos = self
            .seen
            .iter()
            .filter(|s| s.shown)
            .map(|s| Photo {
                path: s.path.clone(),
                stars: stars.get(&s.path).copied().unwrap_or(0),
            })
            .collect();
        culler.refresh(photos);
    }

    fn keys(&mut self, ctx: &egui::Context) {
        let events = ctx.input(|i| i.events.clone());
        let focused = ctx.memory(|m| m.focused().is_some());
        for event in events {
            if let Event::Key {
                key,
                physical_key,
                pressed: true,
                repeat,
                modifiers,
            } = event
            {
                self.key(key, physical_key, repeat, modifiers, focused);
            }
        }
    }

    fn key(
        &mut self,
        key: Key,
        physical: Option<Key>,
        repeat: bool,
        mods: Modifiers,
        focused: bool,
    ) {
        // A dialog takes every key while it is open.
        if self.dialog.is_some() || self.export_dialog.is_some() {
            return;
        }
        // Ctrl on a Mac is not the undo key, so Ctrl with anything there does nothing either.
        if mods.command || mods.ctrl || mods.mac_cmd {
            if key == Key::Z && mods.command && !repeat {
                self.drop_offer();
                self.undos += 1;
                self.panel.show_photos();
            }
            return;
        }
        if repeat
            && !matches!(
                key,
                Key::ArrowLeft | Key::ArrowRight | Key::Space | Key::Backspace
            )
        {
            return;
        }
        if key == Key::F {
            self.toggle_folders();
            return;
        }
        // A focused tree or filmstrip widget owns Enter and Space.
        if self.busy() || (focused && matches!(key, Key::Enter | Key::Space)) {
            return;
        }
        // Esc closes the message first, and the question only when there is none.
        if key == Key::Escape && self.message.is_some() {
            self.clear_message();
            return;
        }
        // On a layout whose digit row needs Shift, the unshifted keys are other characters, so
        // the position of the key decides there.
        if let Some(stars) = digit(key).or_else(|| physical.and_then(digit)) {
            self.rate(stars);
            return;
        }
        let prompt = self.culler.as_ref().is_some_and(|c| c.pass_ended()) && !self.prompt_hidden;
        match key {
            Key::ArrowRight | Key::Space => {
                if let Some(c) = &mut self.culler {
                    c.advance();
                }
                self.photo_changed();
            }
            Key::ArrowLeft | Key::Backspace => {
                if let Some(c) = &mut self.culler {
                    c.back();
                }
                self.photo_changed();
            }
            Key::Z => self.photo.toggle_zoom(),
            Key::B => self.photo.toggle_mono(),
            Key::Enter if prompt => self.next_pass(),
            Key::Escape if prompt => self.prompt_hidden = true,
            Key::M => self.open_dialog(),
            Key::E => self.open_export(),
            _ => {}
        }
    }

    /// After a key that moves to another photo: an offer of Undo goes, and the filmstrip shows.
    fn photo_changed(&mut self) {
        self.drop_offer();
        self.panel.show_photos();
    }

    /// Rates the current photo and saves it at once. A failed save puts the old stars back.
    fn rate(&mut self, stars: u8) {
        let (Some(folder), Some(culler)) = (self.folder.clone(), self.culler.as_mut()) else {
            return;
        };
        let Some((path, old)) = culler.current().map(|p| (p.path.clone(), p.stars)) else {
            return;
        };
        if !path.is_file() {
            self.say(
                format!(
                    "Couldn't save the rating for {}. The photo is no longer there.",
                    stem(&path)
                ),
                false,
            );
            return;
        }
        let back = Target {
            min: culler.min_stars(),
            select: Some(path.clone()),
        };
        let Some(change) = culler.rate(stars) else {
            return;
        };
        match ratings::write_rating(&change.path, change.stars) {
            Ok(()) => {
                self.serial += 1;
                // A saved rating ends the message, errors included, but not how far an export is.
                if !self.shows_export() {
                    self.clear_message();
                }
                self.panel.show_photos();
                self.history.push(Step::Rate {
                    folder,
                    path,
                    stars: old,
                    back,
                });
            }
            Err(e) => {
                let _ = culler.undo();
                self.say(
                    failure_text(
                        &format!("Couldn't save the rating for {}.", stem(&change.path)),
                        &format!("{e:#}"),
                    ),
                    false,
                );
            }
        }
    }

    fn next_pass(&mut self) {
        if let Some(c) = &mut self.culler {
            c.next_pass();
        }
    }

    fn open_dialog(&mut self) {
        // The copies are made from where the photos are now.
        if self.busy() || self.export.is_some() {
            return;
        }
        if let (Some(folder), Some(culler)) = (self.folder.clone(), self.culler.as_ref()) {
            self.dialog = Some(MoveDialog::new(folder, culler));
        }
    }

    fn open_export(&mut self) {
        if self.busy() || self.export.is_some() || self.exporter.is_none() {
            return;
        }
        self.export_dialog = self.culler.as_ref().map(ExportDialog::new);
    }

    /// Closes the dialog, and drops an export that has not started to copy.
    fn cancel_export(&mut self) {
        self.export_dialog = None;
        if !matches!(self.export, Some(Export::Running { .. })) {
            self.export = None;
        }
    }

    /// Asks Resolve first, so that the user never chooses a folder for nothing.
    fn start_export(&mut self, min_stars: u8) {
        let (Some(exporter), Some(culler), Some(dialog)) =
            (&self.exporter, &self.culler, &mut self.export_dialog)
        else {
            return;
        };
        let photos = culler.photos().iter();
        let nefs = photos
            .filter(|p| p.stars >= min_stars)
            .map(|p| p.path.clone())
            .collect();
        dialog.wait();
        self.exports += 1;
        self.export = Some(Export::Checking { nefs });
        let (id, resolve) = (self.exports, exporter.resolve.clone());
        self.background(move || {
            Msg::ResolveChecked(id, resolve.check().map_err(|e| format!("{e:#}")))
        });
    }

    fn resolve_checked(&mut self, id: u64, result: Result<State, String>) {
        if id != self.exports {
            return;
        }
        let Some(Export::Checking { nefs }) = self.export.take() else {
            return;
        };
        match (result, &self.exporter) {
            (Ok(state), Some(exporter)) => {
                self.export = Some(Export::Picking { nefs, state });
                let (tx, ctx) = (self.tx.clone(), self.ctx.clone());
                (exporter.pick)(Box::new(move |folder| {
                    let _ = tx.send(Msg::Picked(id, folder));
                    ctx.request_repaint();
                }));
            }
            (Err(reason), _) => {
                if let Some(dialog) = &mut self.export_dialog {
                    dialog.failed(Some(reason));
                }
            }
            _ => {}
        }
    }

    fn picked(&mut self, id: u64, folder: Option<PathBuf>) {
        if id != self.exports {
            return;
        }
        let Some(Export::Picking { nefs, state }) = self.export.take() else {
            return;
        };
        let (Some(parent), Some(exporter)) = (folder, &self.exporter) else {
            // Cancelled in the system's dialog: back to ours.
            if let Some(dialog) = &mut self.export_dialog {
                dialog.failed(None);
            }
            return;
        };
        self.export_dialog = None;
        let resolve = exporter.resolve.clone();
        let (tx, ctx) = (self.tx.clone(), self.ctx.clone());
        self.background(move || {
            let step = |line| {
                let _ = tx.send(Msg::ExportStep(line));
                ctx.request_repaint();
            };
            Msg::Exported(
                export::run(&resolve, state, &nefs, &parent, step).map_err(|e| format!("{e:#}")),
            )
        });
        let line = "Copying…".to_owned();
        self.say(line.clone(), false);
        self.export = Some(Export::Running { line });
    }

    /// Replaces the line of the step before, unless the user closed it or another took its place.
    fn export_step(&mut self, next: String) {
        let showing = self.shows_export();
        if let Some(Export::Running { line }) = &mut self.export {
            *line = next.clone();
            if showing {
                self.message = Some(Message::new(next, false));
            }
        }
    }

    /// Whether the message on screen says how far an export is.
    fn shows_export(&self) -> bool {
        match (&self.export, &self.message) {
            (Some(Export::Running { line }), Some(message)) => message.text() == line,
            _ => false,
        }
    }

    /// F and the folder button. An error keeps the filmstrip; other messages are closed first.
    fn toggle_folders(&mut self) {
        match &self.message {
            Some(message) if !message.undo() && !self.shows_export() => {}
            Some(_) => {
                self.clear_message();
                self.panel.swap();
            }
            None => self.panel.swap(),
        }
    }

    fn panel_action(&mut self, action: Action) {
        match action {
            Action::Select(i) => {
                if let Some(c) = &mut self.culler {
                    c.go_to(i);
                }
            }
            Action::Filter(min) => {
                if let Some(c) = &mut self.culler
                    && c.min_stars() != min
                {
                    c.set_min_stars(min);
                }
            }
            Action::MovePicks => self.open_dialog(),
            Action::Open(path) => {
                if !self.busy() {
                    self.load(path, None, false);
                }
            }
            Action::Undo => {
                self.drop_offer();
                self.undos += 1;
            }
            Action::CloseNote => self.clear_message(),
            Action::Folders => self.toggle_folders(),
        }
    }

    fn start_move(&mut self, min_stars: u8, subfolder: String) {
        let (Some(folder), Some(culler)) = (self.folder.clone(), self.culler.as_ref()) else {
            return;
        };
        self.serial += 1;
        let photos = culler.photos();
        let current = culler.current().map(|p| p.path.clone());
        let nefs: Vec<PathBuf> = photos
            .iter()
            .filter(|p| p.stars >= min_stars)
            .map(|p| p.path.clone())
            .collect();
        // The photo kept on screen, or else the next one that stays.
        let select = current.as_ref().and_then(|cur| {
            let moved: HashSet<&Path> = nefs.iter().map(PathBuf::as_path).collect();
            let at = photos.iter().position(|p| &p.path == cur)?;
            photos[at..]
                .iter()
                .chain(photos[..at].iter().rev())
                .find(|p| !moved.contains(p.path.as_path()))
                .map(|p| p.path.clone())
        });
        let back = Target {
            min: culler.min_stars(),
            select: current,
        };
        let count = nefs.len();
        self.op = Some(Op::Moving {
            folder: folder.clone(),
            subfolder: subfolder.clone(),
            count,
            back,
            select,
        });
        self.background(move || {
            Msg::Moved(
                retry(|| picks::move_picks(&folder, &nefs, &subfolder))
                    .map_err(|e| format!("{e:#}")),
            )
        });
    }

    fn moved(&mut self, result: Result<Moved, String>) {
        match (self.op.take(), result) {
            (
                Some(Op::Moving {
                    folder,
                    subfolder,
                    count,
                    back,
                    select,
                }),
                Ok(moved),
            ) => {
                self.panel.refresh(&folder);
                self.panel.refresh(&folder.join(&subfolder));
                self.drop_offer();
                self.history.push(Step::Move {
                    folder: folder.clone(),
                    moved,
                    back,
                });
                let word = if count == 1 { "photo" } else { "photos" };
                self.say(format!("Moved {count} {word} to {subfolder}."), true);
                self.load(folder, Some(Target { min: 0, select }), false);
            }
            (Some(Op::Moving { .. }), Err(reason)) => match &mut self.dialog {
                Some(dialog) => dialog.failed(failure_text("Couldn't move the picks.", &reason)),
                // The dialog was cancelled while the move ran, so the reason goes in a message.
                None => self.say(failure_text("Couldn't move the picks.", &reason), false),
            },
            (other, _) => self.op = other,
        }
    }

    fn undone(&mut self, result: Result<(), String>) {
        match (self.op.take(), result) {
            (Some(Op::Undoing(step)), Ok(())) => {
                if let Step::Move {
                    folder,
                    moved,
                    back,
                } = &step
                {
                    self.panel.refresh(folder);
                    if let Some(dir) = moved.files.first().and_then(|(_, to)| to.parent()) {
                        self.panel.refresh(dir);
                    }
                    self.load(folder.clone(), Some(back.clone()), false);
                }
            }
            (Some(Op::Undoing(step)), Err(reason)) => {
                self.say(failure_text("Couldn't undo the move.", &reason), false);
                self.history.push(step);
                // As with a rating, later steps wait until this one is undone.
                self.undos = 0;
            }
            (other, _) => self.op = other,
        }
    }

    /// Acts on the queued Ctrl+Z presses, one at a time, once nothing is busy.
    fn pump(&mut self) {
        // Undoing a move takes the photos away from an export that is copying them.
        let copying = matches!(self.export, Some(Export::Running { .. }));
        while self.undos > 0
            && !self.busy()
            && !(copying && matches!(self.history.last(), Some(Step::Move { .. })))
        {
            self.undos -= 1;
            let Some(step) = self.history.pop() else {
                self.undos = 0;
                return;
            };
            self.drop_offer();
            self.undo(step);
        }
    }

    fn undo(&mut self, step: Step) {
        self.serial += 1;
        match step {
            Step::Rate {
                folder,
                path,
                stars,
                back,
            } => {
                // A photo deleted since the rating: nothing to write, and the step is dropped.
                if !path.is_file() && folder.is_dir() {
                    self.say(
                        format!(
                            "Couldn't undo the rating for {}. The photo is no longer there.",
                            stem(&path)
                        ),
                        false,
                    );
                    return;
                }
                if let Err(e) = ratings::write_rating(&path, stars) {
                    self.say(
                        failure_text(
                            &format!("Couldn't undo the rating for {}.", stem(&path)),
                            &format!("{e:#}"),
                        ),
                        false,
                    );
                    self.history.push(Step::Rate {
                        folder,
                        path,
                        stars,
                        back,
                    });
                    // Later steps wait until this one is undone.
                    self.undos = 0;
                    return;
                }
                let same = self.folder.as_deref() == Some(folder.as_path());
                match self.culler.as_mut() {
                    Some(c) if same => {
                        c.restore(&path, stars);
                        c.set_min_stars(back.min);
                        if let Some(select_path) = &back.select {
                            select(c, select_path);
                        }
                    }
                    _ => self.load(folder, Some(back), false),
                }
            }
            Step::Move {
                folder,
                moved,
                back,
            } => {
                let job = moved.clone();
                self.op = Some(Op::Undoing(Step::Move {
                    folder,
                    moved,
                    back,
                }));
                self.background(move || {
                    Msg::Undone(retry(|| picks::undo_move(&job)).map_err(|e| format!("{e:#}")))
                });
            }
        }
    }

    /// The path of the photo on screen. `None` while an operation runs or no photo is current.
    fn shown_path(&self) -> Option<PathBuf> {
        self.culler
            .as_ref()
            .filter(|_| self.op.is_none())
            .and_then(|c| c.current())
            .map(|p| p.path.clone())
    }

    /// The photo area: the photo, or one line of text when there is none to show.
    fn photo_area(&mut self, ui: &mut egui::Ui) {
        let area = Panel::free(ui.max_rect());
        let Some(path) = self.shown_path() else {
            // Ground around nothing still drags the window.
            let ground = ui.allocate_rect(ui.max_rect(), Sense::click_and_drag());
            window::drag(&ground);
            if let Some(parts) = self.empty_text() {
                let width = theme::line_width(ui.ctx(), &parts, theme::TITLE);
                let left = area.center().x - width / 2.0;
                let y = area.center().y;
                let colour = theme::MAIN_TEXT;
                theme::draw_line(ui.painter(), left, y, &parts, theme::TITLE, colour);
            }
            return;
        };
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        let slot = self.loader.photo(&path);
        self.photo.show(ui, &self.renderer, &slot, &name, area);

        let prompt = self
            .culler
            .as_ref()
            .filter(|c| c.pass_ended() && !self.prompt_hidden)
            .and_then(|c| overlay::pass_ended(ui, area, c, self.exporter.is_some()));
        match prompt {
            Some(PromptAction::NextPass) => self.next_pass(),
            Some(PromptAction::MovePicks) => self.open_dialog(),
            Some(PromptAction::Export) => self.open_export(),
            Some(PromptAction::Close) => self.prompt_hidden = true,
            None => {}
        }
    }

    fn say(&mut self, text: String, undo: bool) {
        self.message = Some(Message::new(text, undo));
        self.offered = undo;
        self.panel.show_photos();
    }

    fn clear_message(&mut self) {
        self.message = None;
        self.offered = false;
    }

    /// Removes the message if it offers Undo, since the history changed under it.
    fn drop_offer(&mut self) {
        if self.offered {
            self.clear_message();
        }
    }

    /// What the photo area says when no photo shows. The filter's stars are drawn.
    fn empty_text(&self) -> Option<Vec<Seg>> {
        let plain = |text: &str| Some(vec![Seg::Text(text.to_owned())]);
        if self.folder.is_none() {
            return plain("Choose a folder on the left.");
        }
        if self.gone {
            return plain("This folder is no longer available.");
        }
        if self.unreadable {
            return plain("Can't read this folder.");
        }
        if self.busy() {
            return None;
        }
        let culler = self.culler.as_ref()?;
        if culler.count(0) == 0 {
            return plain("No photos in this folder.");
        }
        Some(vec![
            Seg::Text("No photos with ".to_owned()),
            Seg::Stars(culler.min_stars()),
            Seg::Text(" yet.".to_owned()),
        ])
    }
}

/// A message that ends in a reason from the system. The reason reads as a sentence: its first
/// letter is capital and it ends with a full stop, as the rest of the messages do.
pub fn failure_text(what: &str, reason: &str) -> String {
    let reason = reason.trim();
    let mut chars = reason.chars();
    let Some(first) = chars.next() else {
        return what.to_owned();
    };
    let mut sentence: String = first.to_uppercase().chain(chars).collect();
    if !sentence.ends_with(['.', '!', '?']) {
        sentence.push('.');
    }
    format!("{what} {sentence}")
}

/// The photos of a folder with their stars, read here so the interface thread does not wait.
fn list(folder: &Path) -> Result<(Vec<Seen>, Vec<Photo>), Fail> {
    let paths = library::list_nefs(folder).map_err(|_| failure(folder))?;
    let (mut seen, mut photos) = (Vec::new(), Vec::new());
    for path in paths {
        let Ok(meta) = fs::metadata(&path) else {
            continue;
        };
        seen.push(Seen {
            path: path.clone(),
            size: meta.len(),
            time: meta.modified().ok(),
            shown: true,
        });
        // A sidecar that cannot be read counts as no stars.
        let stars = ratings::read_rating(&path).unwrap_or(0);
        photos.push(Photo { path, stars });
    }
    Ok((seen, photos))
}

/// Makes `attempt` again for a short while, since a file another thread holds open cannot move.
fn retry<T>(mut attempt: impl FnMut() -> anyhow::Result<T>) -> anyhow::Result<T> {
    let mut tries = 0;
    loop {
        match attempt() {
            Ok(value) => return Ok(value),
            Err(e) if tries >= TRIES => return Err(e),
            Err(_) => {
                tries += 1;
                thread::sleep(TRY_WAIT);
            }
        }
    }
}

/// The folder's NEF files as they are now, compared with the last check. Runs in the background.
fn scan(folder: &Path, prev: &[Seen]) -> Result<Scan, Fail> {
    let paths = library::list_nefs(folder).map_err(|_| failure(folder))?;
    let old: HashMap<&Path, &Seen> = prev.iter().map(|s| (s.path.as_path(), s)).collect();
    let listed: HashSet<&Path> = paths.iter().map(PathBuf::as_path).collect();
    let mut seen = Vec::with_capacity(paths.len());
    let (mut added, mut changed) = (Vec::new(), Vec::new());
    for path in &paths {
        let Ok(meta) = fs::metadata(path) else {
            continue;
        };
        let (size, time) = (meta.len(), meta.modified().ok());
        // Stable for two checks in a row: shown from now on.
        let shown = match old.get(path.as_path()) {
            None => false,
            Some(before) => {
                let stable = before.size == size && before.time == time;
                if stable && !before.shown {
                    added.push((path.clone(), ratings::read_rating(path).unwrap_or(0)));
                }
                if before.shown && !stable {
                    changed.push(path.clone());
                }
                before.shown || stable
            }
        };
        seen.push(Seen {
            path: path.clone(),
            size,
            time,
            shown,
        });
    }
    let removed = prev
        .iter()
        .any(|s| s.shown && !listed.contains(s.path.as_path()));
    Ok(Scan {
        seen: Arc::new(seen),
        added,
        removed,
        changed,
    })
}

/// Why a folder could not be listed: it is gone, or it is there but cannot be read.
fn failure(folder: &Path) -> Fail {
    if folder.is_dir() {
        Fail::Unreadable
    } else {
        Fail::Gone
    }
}

fn select(culler: &mut Culler, path: &Path) {
    let at = culler.showing().iter().position(|p| p.path == path);
    if let Some(i) = at {
        culler.go_to(i);
    }
}

fn digit(key: Key) -> Option<u8> {
    match key {
        Key::Num0 => Some(0),
        Key::Num1 => Some(1),
        Key::Num2 => Some(2),
        Key::Num3 => Some(3),
        Key::Num4 => Some(4),
        Key::Num5 => Some(5),
        _ => None,
    }
}

fn stem(path: &Path) -> String {
    path.file_stem()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned()
}
