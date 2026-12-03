//! Extensions: external processes speaking JSON-RPC 2.0 over stdio.
//! Docs for extension authors: docs/extensions/. Schema (source of truth):
//! extensions/schema/protocol.schema.json.
//!
//! - `schema.rs`    embedded schema, validation, method table (`x-methods`)
//! - `rpc.rs`       JSON-RPC framing and error codes
//! - `manifest.rs`  headlamp.json types, loading, semantic checks
//! - `discovery.rs` installed dir + dev paths, file watcher
//! - `process.rs`   one child process: I/O threads, timeouts, crash detection
//! - `runtime.rs`   lazy start/initialize, routing, idle shutdown
//! - `host.rs`      `Host` trait: what extensions may ask the launcher to do
//! - `gui.rs`       the app's Host + session/view stack + UI Tauri commands
//! - `provider.rs`  extension commands in the main search
//! - `harness.rs`   `headlamp ext test|validate|install` CLI (no GUI)

pub mod discovery;
pub mod gui;
pub mod harness;
pub mod host;
pub mod manifest;
pub mod process;
pub mod provider;
pub mod rpc;
pub mod runtime;
pub mod schema;

use gui::GuiHost;
use runtime::Runtime;
use std::path::PathBuf;
use std::sync::Arc;
use tauri::AppHandle;

/// Load extensions, start the watcher and idle reaper. Returns the GUI host
/// (managed in AppState) and the provider to register.
pub fn init(
    app: &AppHandle,
    dev_paths: Vec<PathBuf>,
) -> (Arc<GuiHost>, Arc<provider::ExtensionsProvider>) {
    // Resolve the login-shell PATH in the background; first spawn waits for it if needed.
    std::thread::spawn(|| {
        crate::platform::shellenv::login_path();
    });
    let gui = GuiHost::new(app);
    let rt = Runtime::new(gui.clone());
    gui.set_runtime(rt.clone());
    let installed = discovery::installed_dir();
    reload(&gui, &installed, &dev_paths, &[]);
    rt.start_reaper();

    let mut roots = vec![installed.clone()];
    roots.extend(dev_paths.iter().cloned());
    let g = gui.clone();
    discovery::watch(roots, move |paths| {
        // Which loaded extensions do the changed files belong to?
        let changed: Vec<String> = g
            .runtime()
            .extensions()
            .iter()
            .filter(|e| paths.iter().any(|p| p.starts_with(&e.dir)))
            .map(|e| e.id().to_owned())
            .collect();
        log::info!(
            "extensions: files changed ({} paths), reloading",
            paths.len()
        );
        reload(&g, &installed, &dev_paths, &changed);
        g.on_extensions_changed(&changed);
    });
    let provider = Arc::new(provider::ExtensionsProvider { gui: gui.clone() });
    (gui, provider)
}

fn reload(gui: &Arc<GuiHost>, installed: &std::path::Path, dev: &[PathBuf], restart: &[String]) {
    let t = std::time::Instant::now();
    let (exts, errors) = discovery::discover(installed, dev);
    let n = exts.len();
    gui.runtime().set_extensions(exts, restart);
    gui.set_load_errors(errors);
    gui.rebuild_catalog();
    log::info!("extensions: {n} loaded in {:?}", t.elapsed());
}
