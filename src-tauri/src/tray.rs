//! Menu bar icon. The app has no Dock icon (Accessory policy), so this is the
//! only visible handle besides the hotkey.

use std::sync::OnceLock;
use tauri::image::Image;
use tauri::menu::{Menu, MenuItem, PredefinedMenuItem};
use tauri::tray::TrayIconBuilder;
use tauri::{AppHandle, Manager};

use crate::{AppState, panel};

const ICON: &[u8] = include_bytes!("../icons/tray/tray-template@2x.png");

static CLIP_ITEM: OnceLock<MenuItem<tauri::Wry>> = OnceLock::new();
static OPEN_ITEM: OnceLock<MenuItem<tauri::Wry>> = OnceLock::new();
static UPDATE_ITEM: OnceLock<MenuItem<tauri::Wry>> = OnceLock::new();

/// "Install Update 0.3.0…" when one is waiting, else "Check for Updates…".
pub fn set_update_available(version: Option<&str>) {
    if let Some(item) = UPDATE_ITEM.get() {
        let _ = item.set_text(match version {
            Some(v) => format!("Install Update {v}…"),
            None => "Check for Updates…".into(),
        });
        let _ = item.set_enabled(true);
    }
}

/// Show download progress in the update item (disabled meanwhile).
pub fn set_update_progress(text: &str) {
    if let Some(item) = UPDATE_ITEM.get() {
        let _ = item.set_text(text);
        let _ = item.set_enabled(false);
    }
}

fn open_label(hotkey: &str) -> String {
    format!("Open Headlamp  ({hotkey})")
}

/// Keep the "Open Headlamp (…)" label in sync after a settings change.
pub fn set_launcher_hotkey(hotkey: &str) {
    if let Some(item) = OPEN_ITEM.get() {
        let _ = item.set_text(open_label(hotkey));
    }
}

fn clip_label(paused: bool) -> &'static str {
    if paused {
        "Resume Clipboard History"
    } else {
        "Pause Clipboard History"
    }
}

/// Keep the tray item's label in sync when pausing from a command.
pub fn set_clipboard_paused(_app: &AppHandle, paused: bool) {
    if let Some(item) = CLIP_ITEM.get() {
        let _ = item.set_text(clip_label(paused));
    }
}

pub fn init(app: &AppHandle) -> tauri::Result<()> {
    let hotkey = app.state::<AppState>().config.read().hotkey.clone();
    let open = MenuItem::with_id(app, "open", open_label(&hotkey), true, None::<&str>)?;
    let _ = OPEN_ITEM.set(open.clone());
    let settings = MenuItem::with_id(app, "settings", "Settings…", true, None::<&str>)?;
    let rescan = MenuItem::with_id(app, "rescan", "Rescan Applications", true, None::<&str>)?;
    let state = app.state::<AppState>();
    let clip = MenuItem::with_id(
        app,
        "clip-pause",
        clip_label(state.clipboard.is_paused()),
        state.config.read().clipboard.enabled,
        None::<&str>,
    )?;
    let _ = CLIP_ITEM.set(clip.clone());
    let config = MenuItem::with_id(app, "config", "Open Config Folder", true, None::<&str>)?;
    let quit = MenuItem::with_id(app, "quit", "Quit Headlamp", true, Some("CmdOrCtrl+Q"))?;
    let about = MenuItem::with_id(
        app,
        "version",
        format!("Headlamp {}", crate::version::short()),
        false,
        None::<&str>,
    )?;
    let update = MenuItem::with_id(app, "update", "Check for Updates…", true, None::<&str>)?;
    let _ = UPDATE_ITEM.set(update.clone());
    let sep = || PredefinedMenuItem::separator(app);
    let menu = Menu::with_items(
        app,
        &[
            &open,
            &settings,
            &sep()?,
            &clip,
            &rescan,
            &config,
            &sep()?,
            &about,
            &update,
            &quit,
        ],
    )?;

    TrayIconBuilder::with_id("main")
        .icon_templated(Image::from_bytes(ICON)?)
        .tooltip("Headlamp")
        .menu(&menu)
        .show_menu_on_left_click(true)
        .on_menu_event(|app, event| match event.id.as_ref() {
            "open" => {
                let t = std::time::Instant::now();
                let at = panel::epoch_ms();
                panel::on_main(app, move |app| panel::show(app, t, at, false));
            }
            "settings" => {
                crate::settings::open(app);
            }
            "update" => crate::updates::install_or_check(app),
            "clip-pause" => {
                let clip = app.state::<AppState>().clipboard.clone();
                clip.set_paused(app, !clip.is_paused());
            }
            "rescan" => {
                let apps = app.state::<AppState>().apps.clone();
                std::thread::spawn(move || apps.rescan());
            }
            "config" => {
                if let Ok(dir) = app.path().app_config_dir() {
                    let _ = std::process::Command::new("/usr/bin/open").arg(dir).spawn();
                }
            }
            "quit" => {
                app.state::<AppState>().metrics.log_all();
                app.exit(0);
            }
            _ => {}
        })
        .build(app)?;
    Ok(())
}
