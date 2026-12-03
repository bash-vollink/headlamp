//! Global hotkey (from `config.hotkey`) that toggles the panel.

use std::str::FromStr;
use std::time::Instant;
use tauri::{AppHandle, Manager};
use tauri_plugin_global_shortcut::{GlobalShortcutExt, Shortcut, ShortcutState};

use crate::{AppState, panel};

pub fn init(app: &AppHandle) -> Result<(), Box<dyn std::error::Error>> {
    // HEADLAMP_HOTKEY overrides the config (handy for running a dev build next
    // to an installed copy without the two fighting over the same hotkey).
    let configured = std::env::var("HEADLAMP_HOTKEY")
        .unwrap_or_else(|_| app.state::<AppState>().config.hotkey.clone());
    let shortcut = Shortcut::from_str(&configured).or_else(|e| {
        log::error!("hotkey: can't parse {configured:?} ({e}); falling back to Alt+Space");
        Shortcut::from_str("Alt+Space")
    })?;

    app.plugin(
        tauri_plugin_global_shortcut::Builder::new()
            .with_handler(move |app, sc, event| {
                if event.state == ShortcutState::Pressed && *sc == shortcut {
                    // Capture timestamps first: they anchor the latency metrics.
                    let t = Instant::now();
                    let at = panel::epoch_ms();
                    panel::toggle(app, t, at);
                }
            })
            .build(),
    )?;
    if let Err(e) = app.global_shortcut().register(shortcut) {
        log::error!("hotkey: failed to register {configured:?}: {e} (another app may own it)");
    } else {
        log::info!("hotkey: {configured} registered");
    }
    Ok(())
}
