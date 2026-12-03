//! Window management: move and resize the focused window of the frontmost app
//! (halves, quarters, thirds, maximize, center, restore, other displays).
//! Uses the Accessibility API; all geometry lives in `geometry.rs`.

pub mod ax;
pub mod geometry;

use crate::extensions::gui::{GuiHost, NativeAction, NativeHandler, NativeUi};
use crate::platform::paste;
use crate::providers::{Item, Outcome, Provider, ProviderResult};
use geometry::{Op, Rect, Screen};
use objc2_app_kit::{NSScreen, NSWorkspace};
use objc2_foundation::MainThreadMarker;
use parking_lot::Mutex;
use serde_json::{Value, json};
use std::collections::HashMap;
use std::sync::{Arc, Weak, mpsc};
use std::time::Duration;
use tauri::AppHandle;

const SOURCE: &str = "Window Management";

pub struct WindowsProvider {
    gui: Arc<GuiHost>,
    catalog: Arc<Vec<Item>>,
    /// Frame before the last change, per (pid, window title), for "Restore".
    previous: Mutex<HashMap<(i32, String), Rect>>,
    hotkeys: HashMap<String, String>,
    me: Weak<WindowsProvider>,
}

impl WindowsProvider {
    pub fn new(gui: Arc<GuiHost>, hotkeys: HashMap<String, String>) -> Arc<Self> {
        let catalog = Op::ALL
            .iter()
            .map(|(_, id, title, kw)| Item {
                id: (*id).into(),
                title: (*title).into(),
                subtitle: Some(match hotkeys.get(*id) {
                    Some(h) => format!("Window Management · {h}"),
                    None => "Window Management".into(),
                }),
                keywords: kw.split(' ').map(str::to_owned).collect(),
                icon: Some("text:🪟".into()),
                kind: "Command",
            })
            .collect();
        Arc::new_cyclic(|me| Self {
            gui,
            catalog: Arc::new(catalog),
            previous: Mutex::new(HashMap::new()),
            hotkeys,
            me: me.clone(),
        })
    }

    /// (shortcut, op id) pairs from config.
    pub fn hotkeys(&self) -> Vec<(String, String)> {
        self.hotkeys
            .iter()
            .filter(|(id, sc)| Op::from_id(id).is_some() && !sc.trim().is_empty())
            .map(|(id, sc)| (sc.clone(), id.clone()))
            .collect()
    }

    /// Move the focused window. Errors are user-facing sentences.
    pub fn perform(&self, app: &AppHandle, op: Op) -> Result<(), String> {
        let front = NSWorkspace::sharedWorkspace()
            .frontmostApplication()
            .ok_or("no frontmost app")?;
        let pid = front.processIdentifier();
        if pid as u32 == std::process::id() {
            return Err(
                "Headlamp itself is frontmost; switch to the window you want to move".into(),
            );
        }
        let win = ax::Element::focused_window(pid)?;
        let current = win.frame()?;
        let key = (pid, win.title().unwrap_or_default());
        let target = if op == Op::Restore {
            self.previous
                .lock()
                .remove(&key)
                .ok_or("there's no earlier size to restore for this window")?
        } else {
            let screens = screens(app);
            geometry::target(op, current, &screens).ok_or("no displays found")?
        };
        if op != Op::Restore {
            self.previous.lock().insert(key, current);
        }
        log::debug!("windows: {op:?} → {target:?}");
        win.set_frame(target)
    }

    /// Hotkey entry point: run, or explain in the panel what's missing.
    pub fn run_hotkey(&self, app: &AppHandle, id: &str) {
        let Some(op) = Op::from_id(id) else { return };
        if !paste::is_trusted() {
            self.open_explainer(op, None);
            crate::hotkey::show_panel(app);
            return;
        }
        if let Err(e) = self.perform(app, op) {
            log::info!("windows: {id} failed: {e}");
            self.open_explainer(op, Some(e));
            crate::hotkey::show_panel(app);
        }
    }

    fn open_explainer(&self, op: Op, error: Option<String>) {
        let Some(me) = self.me.upgrade() else { return };
        let view = explainer_view(op, error.as_deref());
        self.gui
            .start_native(SOURCE, SOURCE, Arc::new(Explainer { provider: me }), view);
    }
}

/// All displays in AX coordinates. AppKit wants the main thread.
fn screens(app: &AppHandle) -> Vec<Screen> {
    fn read(mtm: MainThreadMarker) -> Vec<Screen> {
        let all = NSScreen::screens(mtm);
        let Some(primary_h) = all.iter().next().map(|s| s.frame().size.height) else {
            return Vec::new();
        };
        let conv = |r: objc2_foundation::NSRect| {
            geometry::from_cocoa(
                Rect::new(r.origin.x, r.origin.y, r.size.width, r.size.height),
                primary_h,
            )
        };
        all.iter()
            .map(|s| Screen {
                frame: conv(s.frame()),
                visible: conv(s.visibleFrame()),
            })
            .collect()
    }
    if let Some(mtm) = MainThreadMarker::new() {
        return read(mtm);
    }
    let (tx, rx) = mpsc::channel();
    let _ = app.run_on_main_thread(move || {
        let _ = tx.send(read(MainThreadMarker::new().expect("main thread")));
    });
    rx.recv_timeout(Duration::from_secs(2)).unwrap_or_default()
}

impl Provider for WindowsProvider {
    fn id(&self) -> &'static str {
        "win"
    }

    fn catalog(&self) -> Option<Arc<Vec<Item>>> {
        Some(self.catalog.clone())
    }

    fn activate(&self, app: &AppHandle, item_id: &str) -> ProviderResult<Outcome> {
        let op = Op::from_id(item_id).ok_or_else(|| format!("unknown window command {item_id}"))?;
        if !paste::is_trusted() {
            self.open_explainer(op, None);
            return Ok(Outcome::KeepOpen);
        }
        match self.perform(app, op) {
            Ok(()) => Ok(Outcome::Hide),
            Err(e) => {
                self.gui
                    .toast("failure", "Couldn't move the window", Some(e), SOURCE);
                Ok(Outcome::KeepOpen)
            }
        }
    }
}

struct Explainer {
    provider: Arc<WindowsProvider>,
}

impl NativeHandler for Explainer {
    fn action(&self, ui: &NativeUi, a: &NativeAction) -> Result<(), String> {
        match a.action_id.as_str() {
            "open-ax" => {
                paste::request_trust();
                let _ = std::process::Command::new("/usr/bin/open")
                    .arg("x-apple.systempreferences:com.apple.preference.security?Privacy_Accessibility")
                    .spawn();
                Ok(())
            }
            "retry" => {
                let op = a
                    .view_id
                    .as_deref()
                    .and_then(|v| v.strip_prefix("win:"))
                    .and_then(Op::from_id)
                    .ok_or("unknown command")?;
                if !paste::is_trusted() {
                    ui.toast(
                        "failure",
                        "Still no Accessibility permission",
                        Some("Enable Headlamp in System Settings, then try again".into()),
                    );
                    return Ok(());
                }
                match self.provider.perform(ui.app(), op) {
                    Ok(()) => {
                        ui.end();
                        ui.close_panel();
                        Ok(())
                    }
                    Err(e) => {
                        ui.render(explainer_view(op, Some(&e)));
                        Ok(())
                    }
                }
            }
            other => Err(format!("unknown action {other}")),
        }
    }
}

fn explainer_view(op: Op, error: Option<&str>) -> Value {
    let id = Op::ALL
        .iter()
        .find(|(o, ..)| *o == op)
        .map(|(_, id, ..)| *id)
        .unwrap_or("");
    let markdown = match error {
        Some(e) if paste::is_trusted() => format!(
            "## Couldn't move the window\n\n{e}.\n\nSome windows (full-screen apps, system dialogs, some games) can't be moved by other apps."
        ),
        _ => "## Window management needs Accessibility permission\n\nHeadlamp moves windows of other apps through the macOS Accessibility API, which needs your permission.\n\n1. Choose **Open Settings** (↵).\n2. Turn on **Headlamp** (add it with **+** from /Applications if it's missing).\n3. Come back and choose **Try Again** (⌘↵).".into(),
    };
    json!({
        "type": "detail",
        "id": format!("win:{id}"),
        "title": "Window Management",
        "markdown": markdown,
        "actions": [
            { "id": "open-ax", "title": "Open Settings" },
            { "id": "retry", "title": "Try Again", "shortcut": { "key": "enter", "modifiers": ["cmd"] } },
        ],
    })
}
