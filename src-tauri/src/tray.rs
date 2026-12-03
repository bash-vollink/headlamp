//! Menu bar icon. The app has no Dock icon (Accessory policy), so this is the
//! only visible handle besides the hotkey.

use tauri::image::Image;
use tauri::menu::{Menu, MenuItem, PredefinedMenuItem};
use tauri::tray::TrayIconBuilder;
use tauri::{AppHandle, Manager};

use crate::{AppState, panel};

const ICON: &[u8] = include_bytes!("../icons/tray/tray-template@2x.png");

pub fn init(app: &AppHandle) -> tauri::Result<()> {
    let hotkey = app.state::<AppState>().config.hotkey.clone();
    let open = MenuItem::with_id(
        app,
        "open",
        format!("Open Headlamp  ({hotkey})"),
        true,
        None::<&str>,
    )?;
    let rescan = MenuItem::with_id(app, "rescan", "Rescan Applications", true, None::<&str>)?;
    let config = MenuItem::with_id(app, "config", "Open Config Folder", true, None::<&str>)?;
    let quit = MenuItem::with_id(app, "quit", "Quit Headlamp", true, Some("CmdOrCtrl+Q"))?;
    let sep = || PredefinedMenuItem::separator(app);
    let menu = Menu::with_items(app, &[&open, &sep()?, &rescan, &config, &sep()?, &quit])?;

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
