//! Global hotkeys: the main one (`config.hotkey`) toggles the panel; optional
//! ones open a feature directly (clipboard history, window commands...).

use std::str::FromStr;
use std::sync::Arc;
use std::time::Instant;
use tauri::{AppHandle, Manager};
use tauri_plugin_global_shortcut::{GlobalShortcutExt, Shortcut, ShortcutState};

use crate::{AppState, panel};

type Handler = Arc<dyn Fn(&AppHandle) + Send + Sync>;

pub fn init(app: &AppHandle) -> Result<(), Box<dyn std::error::Error>> {
    let state = app.state::<AppState>();
    // HEADLAMP_HOTKEY overrides the config (handy for running a dev build next
    // to an installed copy without the two fighting over the same hotkey).
    let main = std::env::var("HEADLAMP_HOTKEY").unwrap_or_else(|_| state.config.hotkey.clone());
    let mut bindings: Vec<(String, Handler)> = vec![(
        main,
        Arc::new(|app: &AppHandle| {
            // Capture timestamps first: they anchor the latency metrics.
            let t = Instant::now();
            let at = panel::epoch_ms();
            panel::toggle(app, t, at);
        }),
    )];
    // Dev builds set HEADLAMP_HOTKEY; don't let them grab the feature hotkeys too.
    let extras = std::env::var_os("HEADLAMP_HOTKEY").is_none();
    if extras && state.config.clipboard.enabled && !state.config.clipboard.hotkey.trim().is_empty()
    {
        bindings.push((
            state.config.clipboard.hotkey.clone(),
            Arc::new(|app: &AppHandle| open_feature(app, |s| s.clipboard.open(""))),
        ));
    }
    if extras {
        for (sc, id) in state.windows.hotkeys() {
            bindings.push((
                sc,
                Arc::new(move |app: &AppHandle| {
                    let (app, id) = (app.clone(), id.clone());
                    // AX calls can block briefly; keep them off the hotkey thread.
                    std::thread::spawn(move || {
                        let w = app.state::<AppState>().windows.clone();
                        w.run_hotkey(&app, &id);
                    });
                }),
            ));
        }
    }

    let mut parsed: Vec<(Shortcut, Handler)> = Vec::new();
    for (text, h) in bindings {
        match Shortcut::from_str(&text) {
            Ok(sc) => parsed.push((sc, h)),
            Err(e) => log::error!("hotkey: can't parse {text:?} ({e}); skipped"),
        }
    }
    if parsed.is_empty() {
        parsed.push((
            Shortcut::from_str("Alt+Space")?,
            Arc::new(|app: &AppHandle| panel::toggle(app, Instant::now(), panel::epoch_ms())),
        ));
    }
    let table = Arc::new(parsed);
    let t2 = table.clone();
    app.plugin(
        tauri_plugin_global_shortcut::Builder::new()
            .with_handler(move |app, sc, event| {
                if event.state == ShortcutState::Pressed
                    && let Some((_, h)) = t2.iter().find(|(s, _)| s == sc)
                {
                    h(app);
                }
            })
            .build(),
    )?;
    for (sc, _) in table.iter() {
        match app.global_shortcut().register(*sc) {
            Ok(()) => log::info!("hotkey: {} registered", sc.into_string()),
            Err(e) => log::error!(
                "hotkey: failed to register {}: {e} (another app may own it)",
                sc.into_string()
            ),
        }
    }
    Ok(())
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
