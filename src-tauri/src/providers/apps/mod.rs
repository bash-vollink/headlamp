//! Applications provider: indexes `.app` bundles and launches them.
//!
//! - `scan.rs`  — walks the configured folders and reads each bundle's Info.plist.
//! - `icons.rs` — renders bundle icons to PNG via NSWorkspace, cached in memory
//!   and on disk, served to the webview through the `icon://` URI scheme.
//! - `watch.rs` — FSEvents watcher + timer that trigger rescans.

pub mod icons;
pub(crate) mod scan;
mod watch;

pub use icons::handle_icon_request;

use super::{Item, Outcome, Provider, ProviderResult};
use parking_lot::RwLock;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tauri::AppHandle;

pub struct AppsProvider {
    dirs: Vec<PathBuf>,
    rescan_interval: Duration,
    catalog: RwLock<Arc<Vec<Item>>>,
}

impl AppsProvider {
    pub fn new(dirs: Vec<PathBuf>, rescan_interval: Duration) -> Arc<Self> {
        let this = Arc::new(Self {
            dirs,
            rescan_interval,
            catalog: RwLock::new(Arc::new(Vec::new())),
        });
        // Scan synchronously so the very first search already has results.
        // (~10–30 ms for a typical machine; see the log line.)
        this.rescan();
        this
    }

    /// Rescan all folders and swap in the new catalog. Safe from any thread.
    pub fn rescan(&self) {
        let t = Instant::now();
        let apps = scan::scan(&self.dirs);
        let items: Vec<Item> = apps.iter().map(to_item).collect();
        let n = items.len();
        *self.catalog.write() = Arc::new(items);
        log::info!("apps: indexed {n} apps in {:?}", t.elapsed());
        icons::prewarm(apps.into_iter().map(|a| a.path).collect());
    }
}

fn to_item(app: &scan::AppBundle) -> Item {
    let mut keywords = Vec::new();
    for alt in [&app.display_name, &app.bundle_name].into_iter().flatten() {
        if !alt.eq_ignore_ascii_case(&app.name) && !keywords.contains(alt) {
            keywords.push(alt.clone());
        }
    }
    Item {
        id: app.path.to_string_lossy().into_owned(),
        title: app.name.clone(),
        subtitle: app.path.parent().map(pretty_dir),
        keywords,
        icon: Some(icons::icon_url(&app.path)),
        kind: "Application",
    }
}

fn pretty_dir(p: &Path) -> String {
    let s = p.to_string_lossy();
    if let Some(home) = std::env::var_os("HOME") {
        let home = home.to_string_lossy();
        if let Some(rest) = s.strip_prefix(home.as_ref()) {
            return format!("~{rest}");
        }
    }
    s.into_owned()
}

impl Provider for AppsProvider {
    fn id(&self) -> &'static str {
        "apps"
    }

    fn start(&self, _app: &AppHandle) {}

    fn catalog(&self) -> Option<Arc<Vec<Item>>> {
        Some(self.catalog.read().clone())
    }

    fn activate(&self, _app: &AppHandle, item_id: &str) -> ProviderResult<Outcome> {
        let path = Path::new(item_id);
        if !path.exists() {
            return Err(format!("{item_id} no longer exists"));
        }
        // `open -a` goes through LaunchServices (same as NSWorkspace) and brings an
        // already-running app to the front. Spawned, not awaited: the panel hides at once.
        std::process::Command::new("/usr/bin/open")
            .arg("-a")
            .arg(path)
            .spawn()
            .map_err(|e| format!("failed to launch {item_id}: {e}"))?;
        Ok(Outcome::Hide)
    }
}

/// Start the watcher/timer. Separate from `Provider::start` because it needs the Arc.
pub fn start_background(provider: &Arc<AppsProvider>) {
    watch::spawn(
        provider.clone(),
        provider.dirs.clone(),
        provider.rescan_interval,
    );
}
