//! Headlamp: a fast, extensible macOS launcher. See AGENTS.md for the map.

mod bench;
mod commands;
mod config;
mod frecency;
mod hotkey;
mod metrics;
mod panel;
mod providers;
mod search;
mod tray;

use parking_lot::Mutex;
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
    pub config: Config,
    pub registry: Registry,
    pub engine: SearchEngine,
    pub frecency: Mutex<Frecency>,
    pub metrics: Metrics,
    /// Concrete handle for provider-specific actions (tray "Rescan").
    pub apps: Arc<AppsProvider>,
}

pub fn run() {
    env_logger::Builder::from_env(
        env_logger::Env::default().default_filter_or("info,headlamp_lib=info"),
    )
    .format_timestamp_millis()
    .init();

    tauri::Builder::default()
        .plugin(tauri_nspanel::init())
        .register_uri_scheme_protocol("icon", |_ctx, req| {
            providers::apps::handle_icon_request(&req)
        })
        .invoke_handler(tauri::generate_handler![
            commands::search,
            commands::activate,
            commands::hide,
            commands::report_metric,
            commands::metrics_summary,
        ])
        .setup(|app| {
            app.set_activation_policy(ActivationPolicy::Accessory);
            let handle = app.handle().clone();

            let config = Config::load_or_create(&app.path().app_config_dir()?);
            let apps = AppsProvider::new(
                config.expanded_app_dirs(),
                Duration::from_secs(config.rescan_interval_secs.max(30)),
            );
            providers::apps::start_background(&apps);
            let registry = Registry::new(vec![apps.clone()]);
            for p in registry.iter() {
                p.start(&handle);
            }
            let frecency = Frecency::load(app.path().app_data_dir()?.join("frecency.json"));

            app.manage(AppState {
                config,
                registry,
                engine: SearchEngine::new(),
                frecency: Mutex::new(frecency),
                metrics: Metrics::default(),
                apps,
            });

            panel::init(&handle)?;
            tray::init(&handle)?;
            hotkey::init(&handle)?;
            bench::maybe_start(&handle);
            Ok(())
        })
        .run(tauri::generate_context!())
        .expect("error while running Headlamp");
}
