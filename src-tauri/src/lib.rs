//! Headlamp: a fast, extensible macOS launcher. See AGENTS.md for the map.

mod ai;
mod answers;
mod bench;
mod clipboard;
mod commands;
mod config;
pub mod extensions;
pub(crate) mod files;
mod frecency;
mod hotkey;
mod hyper;
mod metrics;
mod panel;
mod platform;
mod providers;
pub mod scripts;
mod search;
mod settings;
mod tray;
mod updates;
mod version;
mod windows;

use parking_lot::{Mutex, RwLock};
use std::sync::Arc;
use std::time::Duration;
use tauri::{ActivationPolicy, Manager};

use config::Config;
use frecency::Frecency;
use metrics::Metrics;
use providers::{Registry, apps::AppsProvider};
use search::SearchEngine;

/// Shared state, managed by Tauri (`app.state::<AppState>()`).
pub struct AppState {
    /// Live config: settings changes write here and to config.json.
    pub config: RwLock<Config>,
    pub registry: Registry,
    pub engine: SearchEngine,
    pub frecency: Mutex<Frecency>,
    pub metrics: Metrics,
    /// Concrete handle for provider-specific actions (tray "Rescan").
    pub apps: Arc<AppsProvider>,
    /// Extension host: sessions, views, preferences (see extensions/gui.rs).
    pub extensions: Arc<extensions::gui::GuiHost>,
    /// Clipboard history (watcher, store, view).
    pub clipboard: Arc<clipboard::ClipboardProvider>,
    /// Window management (hotkeys call into it).
    pub windows: Arc<windows::WindowsProvider>,
    /// Inline answers (settings update its options live).
    pub answers: Arc<answers::AnswersProvider>,
    /// File search (settings update its options live).
    pub files: Arc<files::FilesProvider>,
    /// Script Commands (settings change the folders live).
    pub scripts: Arc<scripts::ScriptsProvider>,
}

/// `headlamp --version`
pub fn print_version() {
    use std::io::Write;
    let _ = writeln!(std::io::stdout(), "Headlamp {}", version::long());
}

/// `headlamp login-item [status|on|off]`
pub fn login_item_cli(args: &[String]) -> i32 {
    platform::login_item::cli(args)
}

pub fn run() {
    env_logger::Builder::from_env(
        env_logger::Env::default().default_filter_or("info,headlamp_lib=info"),
    )
    .format_timestamp_millis()
    .init();

    tauri::Builder::default()
        .plugin(tauri_nspanel::init())
        .plugin(tauri_plugin_updater::Builder::new().build())
        .plugin(tauri_plugin_dialog::init())
        // WebKit calls scheme handlers on the main thread: answer from a
        // worker so slow work (Quick Look thumbnails, icon rendering) never
        // freezes the panel.
        .register_asynchronous_uri_scheme_protocol("icon", |ctx, req, responder| {
            let app = ctx.app_handle().clone();
            tauri::async_runtime::spawn_blocking(move || {
                let path = req.uri().path().to_owned();
                let res = if path.starts_with("/ext/") {
                    extensions_icon(&app, &path)
                } else if let Some(route) = path.strip_prefix("/file/") {
                    file_image(route)
                } else if let Some(script) = path.strip_prefix("/script/") {
                    script_icon(&app, script)
                } else if path.starts_with("/clip/") {
                    clipboard_image(&app, &path)
                } else {
                    providers::apps::handle_icon_request(&req)
                };
                responder.respond(res);
            });
        })
        .invoke_handler(tauri::generate_handler![
            commands::search,
            commands::activate,
            commands::hide,
            commands::copy_text,
            commands::report_metric,
            commands::metrics_summary,
            settings::settings_get,
            settings::settings_keymap,
            settings::settings_set_hotkey,
            settings::settings_set_keymap,
            settings::settings_set_action_shortcut,
            settings::hotkeys_suspend,
            settings::settings_set_answers,
            settings::settings_set_hyper,
            settings::settings_login_item,
            settings::settings_set_login_item,
            settings::settings_open_login_items,
            settings::settings_set_file_search,
            settings::settings_request_accessibility,
            settings::settings_check_updates,
            settings::settings_extensions,
            settings::settings_close,
            settings::settings_save_extension_prefs,
            settings::settings_ext_scan,
            settings::settings_ext_install,
            settings::settings_ext_update,
            settings::settings_ext_remove,
            settings::settings_ext_default_parent,
            settings::settings_ext_create,
            settings::settings_reveal,
            settings::settings_scripts,
            settings::settings_set_script_folders,
            settings::settings_pick_folder,
            settings::settings_create_script,
            settings::settings_open_script,
            extensions::gui::ext_query,
            extensions::gui::ext_action,
            extensions::gui::ext_pop,
            extensions::gui::ext_end,
            extensions::gui::ext_retry,
            extensions::gui::ext_open_log,
        ])
        .setup(|app| {
            app.set_activation_policy(ActivationPolicy::Accessory);
            let handle = app.handle().clone();
            {
                // SIGTERM (e.g. scripts/build.sh --install) quits cleanly, stopping extensions.
                let h = handle.clone();
                platform::signals::on_terminate(move || h.exit(0));
            }

            let config = Config::load_or_create(&app.path().app_config_dir()?);
            let apps = AppsProvider::new(
                config.expanded_app_dirs(),
                Duration::from_secs(config.rescan_interval_secs.max(30)),
            );
            providers::apps::start_background(&apps);
            let (ext_host, ext_provider) = extensions::init(&handle, config.expanded_dev_paths());
            let clip = clipboard::ClipboardProvider::new(
                config.clipboard.clone(),
                &app.path().app_data_dir()?,
                ext_host.clone(),
            );
            ext_host.set_action_overrides(config.action_shortcuts.clone());
            let wins = windows::WindowsProvider::new(ext_host.clone());
            let ai = ai::AiProvider::new(
                ext_host.clone(),
                &app.path().app_config_dir()?,
                &app.path().app_data_dir()?,
            );
            let answers = answers::AnswersProvider::new(config.answers.clone());
            let files = files::FilesProvider::new(config.file_search.clone(), ext_host.clone());
            let scripts = scripts::ScriptsProvider::new(
                &handle,
                ext_host.clone(),
                config.expanded_script_folders(),
                app.path().app_cache_dir()?.join("script-icons"),
            );
            if config.hyper.enabled {
                let hyper = config.hyper.clone();
                std::thread::spawn(move || {
                    let _ = hyper::apply(&hyper);
                });
            } else {
                // Clean up a mapping left behind if Headlamp didn't quit cleanly.
                std::thread::spawn(|| {
                    let _ = hyper::apply(&Default::default());
                });
            }
            let registry = Registry::new(vec![
                apps.clone(),
                ext_provider,
                scripts.clone(),
                clip.clone(),
                wins.clone(),
                ai,
                answers.clone(),
                files.clone(),
                settings::SettingsProvider::new(),
            ]);
            for p in registry.iter() {
                p.start(&handle);
            }
            let frecency = Frecency::load(app.path().app_data_dir()?.join("frecency.json"));

            app.manage(AppState {
                config: RwLock::new(config),
                registry,
                engine: SearchEngine::new(),
                frecency: Mutex::new(frecency),
                metrics: Metrics::default(),
                apps,
                extensions: ext_host,
                clipboard: clip,
                windows: wins,
                answers,
                files,
                scripts,
            });

            panel::init(&handle)?;
            tray::init(&handle)?;
            updates::start(
                &handle,
                app.state::<AppState>().config.read().check_for_updates,
            );
            hotkey::init(&handle)?;
            bench::maybe_start(&handle);
            Ok(())
        })
        .build(tauri::generate_context!())
        .expect("error while building Headlamp")
        .run(|app, event| {
            if let tauri::RunEvent::Exit = event
                && let Some(state) = app.try_state::<AppState>()
            {
                state.extensions.runtime().stop_all();
                scripts::run::stop_all();
                hyper::shutdown();
            }
        });
}

/// `icon://localhost/ext/<extension id>/<percent-encoded relative path>`
fn extensions_icon(app: &tauri::AppHandle, path: &str) -> tauri::http::Response<Vec<u8>> {
    use tauri::http::{Response, StatusCode, header};
    let found = path.strip_prefix("/ext/").and_then(|rest| {
        let (id, rel) = rest.split_once('/')?;
        let rel = percent_encoding::percent_decode_str(rel)
            .decode_utf8_lossy()
            .into_owned();
        app.try_state::<AppState>()?.extensions.icon_bytes(id, &rel)
    });
    match found {
        Some((bytes, mime)) => Response::builder()
            .status(StatusCode::OK)
            .header(header::CONTENT_TYPE, mime)
            .header(header::ACCESS_CONTROL_ALLOW_ORIGIN, "*")
            .body(bytes)
            .unwrap(),
        None => Response::builder()
            .status(StatusCode::NOT_FOUND)
            .body(Vec::new())
            .unwrap(),
    }
}

/// `icon://localhost/script/<percent-encoded script path>`: a loaded script's icon.
fn script_icon(app: &tauri::AppHandle, path: &str) -> tauri::http::Response<Vec<u8>> {
    use tauri::http::{Response, StatusCode, header};
    let path = percent_encoding::percent_decode_str(path)
        .decode_utf8_lossy()
        .into_owned();
    let found = app.try_state::<AppState>().and_then(|s| {
        let script = s.scripts.find(std::path::Path::new(&path))?;
        s.scripts.icons.bytes(&script)
    });
    match found {
        Some((bytes, mime)) => Response::builder()
            .status(StatusCode::OK)
            .header(header::CONTENT_TYPE, mime)
            .body(bytes)
            .unwrap(),
        None => Response::builder()
            .status(StatusCode::NOT_FOUND)
            .body(Vec::new())
            .unwrap(),
    }
}

/// `icon://localhost/clip/<entry id>/<thumb|full>`: clipboard history images.
fn clipboard_image(app: &tauri::AppHandle, path: &str) -> tauri::http::Response<Vec<u8>> {
    use tauri::http::{Response, StatusCode, header};
    let found = path.strip_prefix("/clip/").and_then(|rest| {
        let (id, which) = rest.split_once('/')?;
        app.try_state::<AppState>()?
            .clipboard
            .image(id.parse().ok()?, which == "thumb")
    });
    match found {
        Some(bytes) => Response::builder()
            .status(StatusCode::OK)
            .header(header::CONTENT_TYPE, "image/png")
            .header(header::CACHE_CONTROL, "no-store")
            .body(bytes)
            .unwrap(),
        None => Response::builder()
            .status(StatusCode::NOT_FOUND)
            .body(Vec::new())
            .unwrap(),
    }
}

/// `icon://localhost/file/<icon|thumb>/<path>`: file search icons and previews.
fn file_image(route: &str) -> tauri::http::Response<Vec<u8>> {
    use tauri::http::{Response, StatusCode, header};
    match files::preview::handle(route) {
        Some(bytes) => Response::builder()
            .status(StatusCode::OK)
            .header(header::CONTENT_TYPE, "image/png")
            .header(header::CACHE_CONTROL, "max-age=300")
            .body(bytes)
            .unwrap(),
        None => Response::builder()
            .status(StatusCode::NOT_FOUND)
            .body(Vec::new())
            .unwrap(),
    }
}
