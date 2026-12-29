//! Windows: the maximise button answers the hit test, so Snap Layouts appear over it. Once it
//! does, the system sends its mouse messages as non-client messages, so hover, press and click
//! are read here instead.

use std::cell::{Cell, OnceCell};

use eframe::egui::{self, Rect};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows_sys::Win32::Graphics::Gdi::ClientToScreen;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    TME_LEAVE, TME_NONCLIENT, TRACKMOUSEEVENT, TrackMouseEvent,
};
use windows_sys::Win32::UI::Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    HTMAXBUTTON, IsZoomed, SW_MAXIMIZE, SW_RESTORE, ShowWindow, WM_NCDESTROY, WM_NCHITTEST,
    WM_NCLBUTTONDBLCLK, WM_NCLBUTTONDOWN, WM_NCLBUTTONUP, WM_NCMOUSELEAVE, WM_NCMOUSEMOVE,
};

use crate::window::hits_maximise;

/// The subclass id: one per window, so any value will do.
const ID: usize = 1;

/// What the hook reads and writes. The hook runs on the UI thread, as the window does.
struct State {
    ctx: OnceCell<egui::Context>,
    /// The maximise button, in points, relative to the window's top left, from the last frame.
    button: Cell<Rect>,
    scale: Cell<f32>,
    hot: Cell<bool>,
    down: Cell<bool>,
    /// Set when the window is destroyed, after the hook has been removed.
    gone: Cell<bool>,
}

/// The subclass on the window. It is removed when the window is destroyed or when this drops.
pub struct Hook {
    hwnd: HWND,
    state: Box<State>,
}

impl Hook {
    pub fn attach(cc: &eframe::CreationContext<'_>) -> Option<Hook> {
        let handle = cc.window_handle().ok()?;
        let RawWindowHandle::Win32(raw) = handle.as_raw() else {
            return None;
        };
        let hwnd = raw.hwnd.get() as HWND;
        let state = Box::new(State {
            ctx: OnceCell::new(),
            button: Cell::new(Rect::NOTHING),
            scale: Cell::new(1.0),
            hot: Cell::new(false),
            down: Cell::new(false),
            gone: Cell::new(false),
        });
        let _ = state.ctx.set(cc.egui_ctx.clone());
        let data = &*state as *const State as usize;
        // SAFETY: `hwnd` is this app's window, on this thread. `data` points into `state`, which
        // this struct owns and which stays where it is until the hook is removed in
        // `WM_NCDESTROY` or in `Drop`.
        let ok = unsafe { SetWindowSubclass(hwnd, Some(proc), ID, data) };
        (ok != 0).then_some(Hook { hwnd, state })
    }

    /// Where the maximise button is now, and the pixels per point, for the hit test.
    pub fn place(&self, button: Rect, scale: f32) {
        self.state.button.set(button);
        self.state.scale.set(scale);
    }

    /// True while the pointer rests on the maximise button.
    pub fn hot(&self) -> bool {
        self.state.hot.get()
    }
}

impl Drop for Hook {
    fn drop(&mut self) {
        if !self.state.gone.get() {
            // SAFETY: the window has not been destroyed, so the subclass and its data are
            // still valid; removing it stops any message from reaching the state after drop.
            unsafe { RemoveWindowSubclass(self.hwnd, Some(proc), ID) };
        }
    }
}

impl State {
    fn repaint(&self) {
        if let Some(ctx) = self.ctx.get() {
            ctx.request_repaint();
        }
    }

    fn set_hot(&self, hot: bool) {
        if self.hot.get() != hot {
            self.hot.set(hot);
            self.repaint();
        }
    }
}

/// The window subclass procedure. Everything but the maximise button goes on to the system.
unsafe extern "system" fn proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
    _id: usize,
    data: usize,
) -> LRESULT {
    // SAFETY: `data` is the `State` given to `SetWindowSubclass`, which lives until the hook is
    // removed, and nothing else changes it while this runs.
    let state = unsafe { &*(data as *const State) };
    let on_button = wparam == HTMAXBUTTON as usize;
    match msg {
        WM_NCHITTEST => {
            // The low and high words of `lparam` are signed screen coordinates.
            let x = (lparam as u32 & 0xffff) as u16 as i16 as i32;
            let y = ((lparam as u32 >> 16) & 0xffff) as u16 as i16 as i32;
            let mut corner = POINT { x: 0, y: 0 };
            // SAFETY: `corner` is a valid POINT for the call to fill in.
            unsafe { ClientToScreen(hwnd, &mut corner) };
            if hits_maximise(
                (x, y),
                (corner.x, corner.y),
                state.scale.get(),
                state.button.get(),
            ) {
                return HTMAXBUTTON as LRESULT;
            }
        }
        WM_NCMOUSEMOVE => {
            if on_button {
                if !state.hot.get() {
                    let mut track = TRACKMOUSEEVENT {
                        cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                        dwFlags: TME_LEAVE | TME_NONCLIENT,
                        hwndTrack: hwnd,
                        dwHoverTime: 0,
                    };
                    // SAFETY: `track` is a fully set TRACKMOUSEEVENT, valid for the call.
                    unsafe { TrackMouseEvent(&mut track) };
                }
                state.set_hot(true);
            } else {
                state.set_hot(false);
            }
        }
        WM_NCMOUSELEAVE => {
            state.down.set(false);
            state.set_hot(false);
            return 0;
        }
        WM_NCLBUTTONDOWN | WM_NCLBUTTONDBLCLK if on_button => {
            // Swallowed, so that Windows does not draw its own button or maximise by itself.
            state.down.set(true);
            return 0;
        }
        WM_NCLBUTTONUP if state.down.get() => {
            state.down.set(false);
            if on_button {
                // SAFETY: `hwnd` is this window, which is alive while its messages arrive.
                let zoomed = unsafe { IsZoomed(hwnd) } != 0;
                let show = if zoomed { SW_RESTORE } else { SW_MAXIMIZE };
                // SAFETY: as above.
                unsafe { ShowWindow(hwnd, show) };
            }
            return 0;
        }
        WM_NCDESTROY => {
            state.gone.set(true);
            // SAFETY: the window is being destroyed; removing the subclass here is the last
            // call that uses it.
            unsafe { RemoveWindowSubclass(hwnd, Some(proc), ID) };
        }
        _ => {}
    }
    // SAFETY: passing on the arguments the system gave us, as a subclass must.
    unsafe { DefSubclassProc(hwnd, msg, wparam, lparam) }
}
