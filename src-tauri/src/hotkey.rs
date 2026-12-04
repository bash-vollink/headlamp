//! Global hotkeys. Every binding comes from config (`Config::global_hotkeys`):
//! the launcher toggle, Clipboard History, window commands and any other
//! command in the search. `apply` re-registers them after a settings change,
//! so hotkeys update without a restart.

use parking_lot::RwLock;
use std::str::FromStr;
use std::sync::OnceLock;
use std::time::Instant;
use tauri::{AppHandle, Manager};
use tauri_plugin_global_shortcut::{GlobalShortcutExt, Shortcut, ShortcutState};

use crate::config::{CLIPBOARD, LAUNCHER};
use crate::providers::{Outcome, split_global_id};
use crate::{AppState, panel};

/// Registered (shortcut, target) pairs; the plugin handler looks targets up here.
static TABLE: OnceLock<RwLock<Vec<(Shortcut, String)>>> = OnceLock::new();

fn table() -> &'static RwLock<Vec<(Shortcut, String)>> {
    TABLE.get_or_init(|| RwLock::new(Vec::new()))
}

/// Parse a shortcut in tauri-plugin-global-shortcut syntax ("Alt+Space").
pub fn parse(text: &str) -> Result<Shortcut, String> {
    Shortcut::from_str(text.trim()).map_err(|e| format!("can't read {text:?} as a shortcut ({e})"))
}

pub fn init(app: &AppHandle) -> Result<(), Box<dyn std::error::Error>> {
    app.plugin(
        tauri_plugin_global_shortcut::Builder::new()
            .with_handler(move |app, sc, event| {
                if event.state != ShortcutState::Pressed {
                    return;
                }
                let target = table()
                    .read()
                    .iter()
                    .find(|(s, _)| s == sc)
                    .map(|(_, t)| t.clone());
                if let Some(t) = target {
                    dispatch(app, &t);
                }
            })
            .build(),
    )?;
    let errors = apply(app);
    if table().read().is_empty() {
        // Never leave the user without a way to open the panel.
        log::warn!("hotkey: nothing registered ({errors:?}); falling back to Alt+Space");
        let sc = Shortcut::from_str("Alt+Space")?;
        app.global_shortcut().register(sc)?;
        table().write().push((sc, LAUNCHER.into()));
    }
    Ok(())
}

/// (Re-)register every hotkey from the current config. Returns (target, error)
/// for the ones that couldn't be parsed or registered.
pub fn apply(app: &AppHandle) -> Vec<(String, String)> {
    let state = app.state::<AppState>();
    let mut wanted = state.config.read().global_hotkeys();
    // HEADLAMP_HOTKEY overrides the launcher key (handy for running a dev build
    // next to an installed copy) and keeps the dev build off the other hotkeys.
    if let Ok(main) = std::env::var("HEADLAMP_HOTKEY") {
        wanted = vec![(LAUNCHER.into(), main)];
    }
    let gs = app.global_shortcut();
    let _ = gs.unregister_all();
    let mut errors = Vec::new();
    let mut registered = Vec::new();
    for (target, text) in wanted {
        let sc = match parse(&text) {
            Ok(sc) => sc,
            Err(e) => {
                log::error!("hotkey: {target}: {e}; skipped");
                errors.push((target, e));
                continue;
            }
        };
        if registered.iter().any(|(s, _)| *s == sc) {
            let e = format!("{text} is already used by another command");
            log::error!("hotkey: {target}: {e}");
            errors.push((target, e));
            continue;
        }
        match gs.register(sc) {
            Ok(()) => {
                log::info!("hotkey: {} → {target}", sc.into_string());
                registered.push((sc, target));
            }
            Err(e) => {
                let e = format!("{text} couldn't be registered ({e}); another app may own it");
                log::error!("hotkey: {target}: {e}");
                errors.push((target, e));
            }
        }
    }
    *table().write() = registered;
    errors
}

/// Stop all global hotkeys (while the settings view records a new one).
pub fn suspend(app: &AppHandle) {
    let _ = app.global_shortcut().unregister_all();
    table().write().clear();
}

fn dispatch(app: &AppHandle, target: &str) {
    match target {
        LAUNCHER => {
            // Capture timestamps first: they anchor the latency metrics.
            let t = Instant::now();
            let at = panel::epoch_ms();
            panel::toggle(app, t, at);
        }
        CLIPBOARD => open_feature(app, |s| s.clipboard.open("")),
        _ => {
            let (app, target) = (app.clone(), target.to_owned());
            // Providers may block briefly (AX calls, extension start); stay off
            // the hotkey thread.
            std::thread::spawn(move || {
                if let Some(op) = target.strip_prefix("win:") {
                    let w = app.state::<AppState>().windows.clone();
                    w.run_hotkey(&app, op);
                } else {
                    run_command(&app, &target);
                }
            });
        }
    }
}

/// Activate any search item by global id, as if chosen in the panel.
pub fn run_command(app: &AppHandle, id: &str) {
    let state = app.state::<AppState>();
    let Some((pid, item)) = split_global_id(id) else {
        return;
    };
    let Some(provider) = state.registry.get(pid).cloned() else {
        log::warn!("hotkey: no provider for {id}");
        return;
    };
    match provider.activate(app, item) {
        // Show the panel only if there's something to show: a view (extension,
        // clipboard, AI...) or Settings. No-view commands just run.
        Ok(Outcome::KeepOpen) if pid == "settings" || state.extensions.has_session() => {
            show_panel(app)
        }
        Ok(Outcome::KeepOpen) => {}
        Ok(Outcome::Hide) => panel::hide(app),
        Err(e) => {
            log::info!("hotkey: {id} failed: {e}");
            state
                .extensions
                .toast("failure", "Hotkey command failed", Some(e), "Headlamp");
            show_panel(app);
        }
    }
    if provider.record_frecency(item) {
        state.frecency.lock().record(id);
    }
}

/// Show the panel (after a feature started its view). Any thread.
pub fn show_panel(app: &AppHandle) {
    let t = Instant::now();
    let at = panel::epoch_ms();
    panel::on_main(app, move |app| {
        if !panel::is_visible(app) {
            panel::show(app, t, at, false);
        }
    });
}

/// Start a feature's view, then show the panel (or just switch if it's open).
fn open_feature(app: &AppHandle, start: impl FnOnce(&AppState) + Send + 'static) {
    let t = Instant::now();
    let at = panel::epoch_ms();
    panel::on_main(app, move |app| {
        start(&app.state::<AppState>());
        if !panel::is_visible(app) {
            panel::show(app, t, at, false);
        }
    });
}
