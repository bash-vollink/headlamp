//! Finding extensions: every folder in the installed extensions dir, plus the
//! dev paths from config.json. A watcher reloads on change.

use super::manifest::{self, Extension, MANIFEST_FILE};
use notify::{RecursiveMode, Watcher};
use std::path::{Path, PathBuf};
use std::sync::mpsc::channel;
use std::time::Duration;

#[derive(Debug, Clone)]
pub struct LoadError {
    pub dir: PathBuf,
    pub errors: Vec<String>,
}

/// Installed extensions live here (one folder per extension).
/// `HEADLAMP_EXTENSIONS_DIR` overrides it (tests, trying installs safely).
pub fn installed_dir() -> PathBuf {
    if let Some(d) = std::env::var_os("HEADLAMP_EXTENSIONS_DIR").filter(|d| !d.is_empty()) {
        return PathBuf::from(d);
    }
    let home = std::env::var_os("HOME")
        .map(PathBuf::from)
        .unwrap_or_default();
    home.join("Library/Application Support/dev.headlamp.launcher/extensions")
}

pub fn discover(installed: &Path, dev_paths: &[PathBuf]) -> (Vec<Extension>, Vec<LoadError>) {
    let mut found = Vec::new();
    let mut errors = Vec::new();
    // Dev paths first, so a dev copy overrides an installed one with the same id.
    let mut candidates: Vec<(PathBuf, bool)> =
        dev_paths.iter().map(|d| (d.clone(), true)).collect();
    if let Ok(rd) = std::fs::read_dir(installed) {
        let mut dirs: Vec<PathBuf> = rd
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.is_dir())
            .filter(|p| {
                !p.file_name()
                    .is_some_and(|n| n.to_string_lossy().starts_with('.'))
            })
            .collect();
        dirs.sort();
        candidates.extend(dirs.into_iter().map(|d| (d, false)));
    }
    for (dir, dev) in candidates {
        if !dir.join(MANIFEST_FILE).is_file() {
            if dev {
                errors.push(LoadError {
                    dir,
                    errors: vec![format!("no {MANIFEST_FILE} in dev path")],
                });
            }
            continue;
        }
        match manifest::load(&dir, dev) {
            Ok(ext) => {
                if found.iter().any(|e: &Extension| e.id() == ext.id()) {
                    errors.push(LoadError {
                        dir,
                        errors: vec![format!("duplicate extension id {:?}; ignored", ext.id())],
                    });
                } else {
                    found.push(ext);
                }
            }
            Err(errs) => errors.push(LoadError { dir, errors: errs }),
        }
    }
    (found, errors)
}

enum WatchMsg {
    Changed(Vec<PathBuf>),
    AddRoot(PathBuf),
}

/// Adds a folder to a running watcher (see `watch`).
#[derive(Clone)]
pub struct WatchRoots(std::sync::mpsc::Sender<WatchMsg>);

impl WatchRoots {
    pub fn add(&self, root: PathBuf) {
        let _ = self.0.send(WatchMsg::AddRoot(root));
    }
}

/// Watch `roots` and call `on_change(changed_paths)` after a quiet period.
/// More roots can be added later through the returned handle.
pub fn watch(roots: Vec<PathBuf>, on_change: impl Fn(Vec<PathBuf>) + Send + 'static) -> WatchRoots {
    let (tx, rx) = channel::<WatchMsg>();
    let handle = WatchRoots(tx.clone());
    std::thread::Builder::new()
        .name("ext-watch".into())
        .spawn(move || {
            let Ok(mut w) =
                notify::recommended_watcher(move |res: notify::Result<notify::Event>| {
                    if let Ok(ev) = res
                        && !matches!(ev.kind, notify::EventKind::Access(_))
                    {
                        let paths: Vec<PathBuf> = ev
                            .paths
                            .into_iter()
                            .filter(|p| {
                                let s = p.to_string_lossy();
                                !s.contains("/node_modules/") && !s.contains("/.git/")
                            })
                            .collect();
                        if !paths.is_empty() {
                            let _ = tx.send(WatchMsg::Changed(paths));
                        }
                    }
                })
            else {
                log::warn!("extensions: file watcher unavailable");
                return;
            };
            for r in &roots {
                let _ = std::fs::create_dir_all(r);
                if let Err(e) = w.watch(r, RecursiveMode::Recursive) {
                    log::warn!("extensions: cannot watch {}: {e}", r.display());
                }
            }
            while let Ok(msg) = rx.recv() {
                let mut paths = match msg {
                    WatchMsg::AddRoot(r) => {
                        if let Err(e) = w.watch(&r, RecursiveMode::Recursive) {
                            log::warn!("extensions: cannot watch {}: {e}", r.display());
                        }
                        continue;
                    }
                    WatchMsg::Changed(p) => p,
                };
                while let Ok(more) = rx.recv_timeout(Duration::from_millis(300)) {
                    match more {
                        WatchMsg::Changed(p) => paths.extend(p),
                        WatchMsg::AddRoot(r) => {
                            let _ = w.watch(&r, RecursiveMode::Recursive);
                        }
                    }
                }
                paths.sort();
                paths.dedup();
                on_change(paths);
            }
        })
        .expect("spawn ext-watch");
    handle
}
