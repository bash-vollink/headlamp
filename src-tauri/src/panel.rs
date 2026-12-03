//! The launcher window: a Tauri webview window converted to a non-activating
//! NSPanel (tauri-nspanel). It is created hidden at startup and only ever
//! shown/hidden, so the webview stays loaded and showing is instant.
//!
//! All AppKit calls must happen on the main thread: use `on_main`.

// `panel_event!` requires explicit `-> ()` return types.
#![allow(clippy::unused_unit)]

use objc2_app_kit::NSScreen;
use serde::Serialize;
use std::time::{Instant, SystemTime, UNIX_EPOCH};
use tauri::{AppHandle, Emitter, Manager};
use tauri_nspanel::{
    CollectionBehavior, ManagerExt, PanelLevel, StyleMask, WebviewWindowExt, tauri_panel,
};

use crate::AppState;

pub const LABEL: &str = "main";

/// Fraction of the screen height between the top of the screen and the panel.
const TOP_OFFSET: f64 = 0.22;

// Note: this macro also imports MainThreadMarker, NSEvent, NSPoint, NSRect, etc.
// into this module, which the code below relies on.
tauri_panel! {
    panel!(LauncherPanel {
        config: {
            can_become_key_window: true,
            can_become_main_window: false,
            is_floating_panel: true
        }
    })

    panel_event!(LauncherPanelEvents {
        window_did_resign_key(notification: &NSNotification) -> ()
    })
}

/// Payload of the `panel:shown` event.
#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Shown {
    /// Wall-clock ms (Unix epoch, fractional) when the trigger fired. The UI compares
    /// it with `performance.timeOrigin + performance.now()` after painting.
    pub triggered_at: f64,
    pub bench: bool,
}

pub fn init(app: &AppHandle) -> tauri::Result<()> {
    let window = app
        .get_webview_window(LABEL)
        .expect("main window in tauri.conf.json");
    let panel = window.to_panel::<LauncherPanel>()?;

    // Above normal and floating windows, including over full-screen apps.
    panel.set_level(PanelLevel::Status.value());
    // Take keyboard focus without activating the app (the frontmost app keeps
    // its menu bar, and focus returns to it when we hide).
    panel
        .add_style_mask(StyleMask::empty().nonactivating_panel().into())
        .expect("nonactivating panel style");
    panel.set_collection_behavior(
        CollectionBehavior::new()
            .full_screen_auxiliary()
            .can_join_all_spaces()
            .transient()
            .ignores_cycle()
            .into(),
    );
    panel.set_hides_on_deactivate(false);

    let handler = LauncherPanelEvents::new();
    let handle = app.clone();
    handler.window_did_resign_key(move |_| {
        log::debug!("panel: resigned key");
        hide(&handle)
    });
    panel.set_event_handler(Some(handler.as_ref()));
    Ok(())
}

/// Run `f` on the main thread: inline if we're already there, else dispatched.
pub fn on_main<F: FnOnce(&AppHandle) + Send + 'static>(app: &AppHandle, f: F) {
    if MainThreadMarker::new().is_some() {
        f(app);
    } else {
        let a = app.clone();
        let _ = app.run_on_main_thread(move || f(&a));
    }
}

pub fn is_visible(app: &AppHandle) -> bool {
    app.get_webview_panel(LABEL)
        .map(|p| p.is_visible())
        .unwrap_or(false)
}

pub fn toggle(app: &AppHandle, triggered: Instant, triggered_at: f64) {
    on_main(app, move |app| {
        if is_visible(app) {
            hide(app);
        } else {
            show(app, triggered, triggered_at, false);
        }
    });
}

/// Must be called on the main thread.
pub fn show(app: &AppHandle, triggered: Instant, triggered_at: f64, bench: bool) {
    let Ok(panel) = app.get_webview_panel(LABEL) else {
        return;
    };
    position_on_mouse_screen(&panel);
    // Tell the UI first so it can reset state while the window is ordered in.
    let _ = app.emit_to(
        LABEL,
        "panel:shown",
        Shown {
            triggered_at,
            bench,
        },
    );
    panel.show_and_make_key();
    let ms = triggered.elapsed().as_secs_f64() * 1000.0;
    app.state::<AppState>().metrics.record("show_native_ms", ms);
}

/// Hide the panel. Safe to call from any thread.
pub fn hide(app: &AppHandle) {
    on_main(app, |app| {
        let Ok(panel) = app.get_webview_panel(LABEL) else {
            return;
        };
        if panel.is_visible() {
            log::debug!("panel: hide");
            panel.hide();
            let _ = app.emit_to(LABEL, "panel:hidden", ());
        }
    });
}

/// Center horizontally on the screen under the mouse, near the top (like Spotlight).
fn position_on_mouse_screen(panel: &tauri_nspanel::PanelHandle<tauri::Wry>) {
    let Some(mtm) = MainThreadMarker::new() else {
        return;
    };
    let mouse = NSEvent::mouseLocation();
    let screens = NSScreen::screens(mtm);
    let screen = screens
        .iter()
        .find(|s| contains(s.frame(), mouse))
        .or_else(|| NSScreen::mainScreen(mtm));
    let Some(screen) = screen else { return };
    let f = screen.frame();
    let ns = panel.as_panel();
    let size = ns.frame().size;
    let x = f.origin.x + (f.size.width - size.width) / 2.0;
    let top = f.origin.y + f.size.height * (1.0 - TOP_OFFSET);
    ns.setFrameTopLeftPoint(NSPoint::new(x.round(), top.round()));
}

fn contains(r: NSRect, p: NSPoint) -> bool {
    p.x >= r.origin.x
        && p.x < r.origin.x + r.size.width
        && p.y >= r.origin.y
        && p.y < r.origin.y + r.size.height
}

pub fn epoch_ms() -> f64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs_f64() * 1000.0)
        .unwrap_or(0.0)
}
