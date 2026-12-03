use super::AppsProvider;
use notify::{RecursiveMode, Watcher};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::mpsc::{RecvTimeoutError, channel};
use std::time::{Duration, Instant};

/// Quiet period after the last file event before rescanning (installs and
/// updates produce bursts of events).
const DEBOUNCE: Duration = Duration::from_millis(500);

/// Watch the app folders (top level) and rescan on change, plus a periodic
/// fallback rescan that also catches changes in nested folders.
pub fn spawn(provider: Arc<AppsProvider>, dirs: Vec<PathBuf>, interval: Duration) {
    std::thread::Builder::new()
        .name("apps-watch".into())
        .spawn(move || {
            let (tx, rx) = channel::<()>();
            let watcher = notify::recommended_watcher(move |res: notify::Result<notify::Event>| {
                if let Ok(ev) = res {
                    if !matches!(ev.kind, notify::EventKind::Access(_)) {
                        let _ = tx.send(());
                    }
                }
            });
            // Keep the watcher alive for the life of this thread.
            let _watcher = match watcher {
                Ok(mut w) => {
                    for d in dirs.iter().filter(|d| d.is_dir()) {
                        if let Err(e) = w.watch(d, RecursiveMode::NonRecursive) {
                            log::warn!("apps: cannot watch {}: {e}", d.display());
                        }
                    }
                    Some(w)
                }
                Err(e) => {
                    log::warn!("apps: file watcher unavailable ({e}); timer only");
                    None
                }
            };

            let mut last_scan = Instant::now();
            loop {
                let until_timer = interval.saturating_sub(last_scan.elapsed());
                match rx.recv_timeout(until_timer) {
                    Ok(()) => {
                        // Debounce: drain until the folder goes quiet.
                        while rx.recv_timeout(DEBOUNCE).is_ok() {}
                        log::info!("apps: change detected, rescanning");
                    }
                    Err(RecvTimeoutError::Timeout) => {}
                    Err(RecvTimeoutError::Disconnected) => {
                        std::thread::sleep(until_timer.max(Duration::from_secs(1)));
                    }
                }
                provider.rescan();
                last_scan = Instant::now();
            }
        })
        .expect("spawn apps-watch thread");
}
