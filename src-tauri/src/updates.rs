//! Updates from GitHub Releases (tauri-plugin-updater).
//!
//! Release builds check a minute after launch and then every 6 hours; the
//! endpoint, public key and `requireSignedVersion` are in tauri.conf.json
//! (`plugins.updater`). When a newer version is out, Headlamp asks:
//! "Install and Restart" or "Later". "Later" doesn't ask again for that version
//! until the next launch; the menu bar menu keeps an "Install Update…" item.
//! "Check for Updates" (search, menu bar, Settings) checks and always answers.
//! Dev builds (no build number) only check when asked.

use crate::{panel, tray, version};
use parking_lot::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;
use tauri::AppHandle;
use tauri_plugin_dialog::{DialogExt, MessageDialogButtons, MessageDialogKind};
use tauri_plugin_updater::{Update, UpdaterExt};

const FIRST_CHECK: Duration = Duration::from_secs(60);
const INTERVAL: Duration = Duration::from_secs(6 * 3600);

/// The newest update found and not installed yet.
static PENDING: Mutex<Option<Update>> = Mutex::new(None);
/// Versions the user answered "Later" to (this run only).
static DECLINED: Mutex<Vec<String>> = Mutex::new(Vec::new());
static BUSY: AtomicBool = AtomicBool::new(false);

/// Start background checks (release builds with checks enabled).
pub fn start(app: &AppHandle, enabled: bool) {
    if !enabled || version::build().is_none() {
        log::info!("updates: automatic checks off");
        return;
    }
    let app = app.clone();
    let _ = std::thread::Builder::new()
        .name("updates".into())
        .spawn(move || {
            std::thread::sleep(FIRST_CHECK);
            loop {
                tauri::async_runtime::block_on(check(&app, false));
                std::thread::sleep(INTERVAL);
            }
        });
}

/// "Check for Updates": check now and always tell the user the outcome.
pub fn check_now(app: &AppHandle) {
    let app = app.clone();
    tauri::async_runtime::spawn(async move { check(&app, true).await });
}

/// Install the pending update (menu bar "Install Update…"), or check if none.
pub fn install_or_check(app: &AppHandle) {
    if PENDING.lock().is_some() {
        let app = app.clone();
        tauri::async_runtime::spawn(async move { install(&app).await });
    } else {
        check_now(app);
    }
}

async fn check(app: &AppHandle, manual: bool) {
    if BUSY.swap(true, Ordering::SeqCst) {
        return;
    }
    let result = match app.updater() {
        Ok(u) => u.check().await.map_err(|e| e.to_string()),
        Err(e) => Err(e.to_string()),
    };
    BUSY.store(false, Ordering::SeqCst);
    match result {
        Ok(Some(update)) => {
            let ver = update.version.clone();
            let notes = update.body.clone().unwrap_or_default();
            log::info!("updates: {ver} available");
            tray::set_update_available(Some(&ver));
            *PENDING.lock() = Some(update);
            if manual || !DECLINED.lock().contains(&ver) {
                prompt(app, &ver, &notes);
            }
        }
        Ok(None) => {
            log::info!("updates: up to date");
            if manual {
                message(
                    app,
                    "Headlamp is up to date",
                    &format!("You have the newest version, {}.", version::short()),
                    false,
                );
            }
        }
        Err(e) => {
            log::warn!("updates: check failed: {e}");
            if manual {
                message(app, "Couldn't check for updates", &e, true);
            }
        }
    }
}

/// Bring the app forward so its alert isn't hidden behind other windows.
fn activate(app: &AppHandle) {
    panel::hide(app);
    panel::on_main(app, |_| {
        if let Some(mtm) = objc2_foundation::MainThreadMarker::new() {
            #[allow(deprecated)]
            objc2_app_kit::NSApplication::sharedApplication(mtm).activateIgnoringOtherApps(true);
        }
    });
}

fn prompt(app: &AppHandle, ver: &str, notes: &str) {
    activate(app);
    let mut text = format!(
        "Headlamp {ver} is available. You have {}.",
        version::short()
    );
    let notes = notes.trim();
    if !notes.is_empty() {
        let short: String = notes.chars().take(600).collect();
        text.push_str("\n\n");
        text.push_str(&short);
        if short.len() < notes.len() {
            text.push('…');
        }
    }
    let app2 = app.clone();
    let ver = ver.to_owned();
    app.dialog()
        .message(text)
        .title("Update Available")
        .kind(MessageDialogKind::Info)
        .buttons(MessageDialogButtons::OkCancelCustom(
            "Install and Restart".into(),
            "Later".into(),
        ))
        .show(move |install_now| {
            if install_now {
                tauri::async_runtime::spawn(async move { install(&app2).await });
            } else {
                DECLINED.lock().push(ver);
            }
        });
}

async fn install(app: &AppHandle) {
    let Some(update) = PENDING.lock().take() else {
        return;
    };
    let ver = update.version.clone();
    tray::set_update_progress(&format!("Downloading Headlamp {ver}…"));
    match update.download_and_install(|_, _| {}, || {}).await {
        Ok(()) => {
            log::info!("updates: installed {ver}, restarting");
            app.request_restart();
        }
        Err(e) => {
            log::warn!("updates: install of {ver} failed: {e}");
            tray::set_update_available(Some(&ver));
            *PENDING.lock() = Some(update);
            message(app, "Update failed", &e.to_string(), true);
        }
    }
}

fn message(app: &AppHandle, title: &str, text: &str, error: bool) {
    activate(app);
    app.dialog()
        .message(text)
        .title(title)
        .kind(if error {
            MessageDialogKind::Warning
        } else {
            MessageDialogKind::Info
        })
        .buttons(MessageDialogButtons::Ok)
        .show(|_| {});
}

#[cfg(test)]
mod tests {
    #[test]
    fn updater_config_parses() {
        let conf: serde_json::Value =
            serde_json::from_str(include_str!("../tauri.conf.json")).unwrap();
        let cfg: tauri_plugin_updater::Config =
            serde_json::from_value(conf["plugins"]["updater"].clone()).unwrap();
        assert!(cfg.require_signed_version, "reject downgrade tricks");
        assert_eq!(cfg.endpoints.len(), 1);
        assert_eq!(cfg.endpoints[0].scheme(), "https");
        assert!(!cfg.pubkey.is_empty());
    }
}
