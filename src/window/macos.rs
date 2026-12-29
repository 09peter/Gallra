//! macOS: the system's three buttons sit in the panel, lower and further in than they are by
//! default. The system resets them after a resize and when it changes full screen, so they are
//! put back every frame where they have moved.

use objc2::MainThreadMarker;
use objc2::rc::Retained;
use objc2_app_kit::{NSApplication, NSView, NSWindow, NSWindowButton};
use objc2_foundation::{NSPoint, NSRect, NSSize, NSString, NSUserDefaults};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};

/// The close button's left edge, from the window's left edge, in points.
const LEFT: f64 = 22.0;
/// The buttons' centres, from the top of the window, in points.
const CENTRE_Y: f64 = 30.0;

/// The system's buttons of one window, with the spacing it gave them.
pub struct Lights {
    window: Retained<NSWindow>,
    /// Each button's left edge, relative to the close button's.
    spacing: [f64; 3],
}

const KINDS: [NSWindowButton; 3] = [
    NSWindowButton::CloseButton,
    NSWindowButton::MiniaturizeButton,
    NSWindowButton::ZoomButton,
];

impl Lights {
    pub fn attach(cc: &eframe::CreationContext<'_>) -> Option<Lights> {
        let handle = cc.window_handle().ok()?;
        let RawWindowHandle::AppKit(raw) = handle.as_raw() else {
            return None;
        };
        // SAFETY: the view belongs to the window eframe created, which is alive while the app
        // runs; the reference is used only here, to fetch the window.
        let view: &NSView = unsafe { raw.ns_view.cast::<NSView>().as_ref() };
        let window = view.window()?;
        let x = |kind| {
            window
                .standardWindowButton(kind)
                .map(|b| b.frame().origin.x)
        };
        let close = x(NSWindowButton::CloseButton)?;
        let mut spacing = [0.0; 3];
        for (i, kind) in KINDS.iter().enumerate() {
            spacing[i] = x(*kind)? - close;
        }
        Some(Lights { window, spacing })
    }

    /// Moves the buttons where they belong, unless the window is in full screen, where the
    /// system keeps its own place. AppKit sends no clicks outside a view's bounds, so the title
    /// bar views that hold the buttons are made tall enough to reach the buttons first.
    pub fn place(&self, fullscreen: bool) {
        if fullscreen {
            return;
        }
        let Some(close) = self
            .window
            .standardWindowButton(NSWindowButton::CloseButton)
        else {
            return;
        };
        let height = close.frame().size.height;
        let need = CENTRE_Y + height / 2.0;
        // SAFETY: the views belong to the window this struct holds, and are only read and moved
        // here on the main thread, where egui draws.
        unsafe {
            let Some(titlebar) = close.superview() else {
                return;
            };
            let Some(container) = titlebar.superview() else {
                return;
            };
            reach_top(&container, need);
            reach_top(&titlebar, need);
            // The buttons are placed in the title bar view, which starts where its container does.
            let offset = container.frame().origin.x + titlebar.frame().origin.x;
            let bar_height = titlebar.frame().size.height;
            let top = CENTRE_Y - height / 2.0;
            for (kind, dx) in KINDS.iter().zip(self.spacing) {
                let Some(button) = self.window.standardWindowButton(*kind) else {
                    continue;
                };
                let frame = button.frame();
                let y = if titlebar.isFlipped() {
                    top
                } else {
                    bar_height - top - frame.size.height
                };
                let at = NSPoint::new(LEFT + dx - offset, y);
                if (frame.origin.x - at.x).abs() > 0.5 || (frame.origin.y - at.y).abs() > 0.5 {
                    button.setFrameOrigin(at);
                }
            }
        }
    }
}

/// Makes `view` at least `need` points tall, kept at the top of its superview, if there is one.
fn reach_top(view: &NSView, need: f64) {
    // SAFETY: `view` is a live view on the main thread, as the caller guarantees; its superview
    // is read and the view moved only there.
    unsafe {
        let Some(parent) = view.superview() else {
            return;
        };
        let frame = view.frame();
        let height = frame.size.height.max(need);
        let y = if parent.isFlipped() {
            0.0
        } else {
            parent.bounds().size.height - height
        };
        if (frame.origin.y - y).abs() > 0.5 || (frame.size.height - height).abs() > 0.5 {
            let target = NSRect::new(
                NSPoint::new(frame.origin.x, y),
                NSSize::new(frame.size.width, height),
            );
            view.setFrame(target);
        }
    }
}

/// A double click on the window's background: what the system setting for a title bar says.
pub fn double_click() {
    let Some(mtm) = MainThreadMarker::new() else {
        return;
    };
    let Some(window) = NSApplication::sharedApplication(mtm).keyWindow() else {
        return;
    };
    let key = NSString::from_str("AppleActionOnDoubleClick");
    let action = NSUserDefaults::standardUserDefaults().stringForKey(&key);
    match action.as_deref().map(|a| a.to_string()).as_deref() {
        Some("Minimize") => window.miniaturize(None),
        Some("None") => {}
        _ => window.performZoom(None),
    }
}
