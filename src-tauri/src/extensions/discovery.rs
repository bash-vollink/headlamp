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
pub fn installed_dir() -> PathBuf {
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

/// Watch `roots` and call `on_change(changed_paths)` after a quiet period.
pub fn watch(roots: Vec<PathBuf>, on_change: impl Fn(Vec<PathBuf>) + Send + 'static) {
    std::thread::Builder::new()
        .name("ext-watch".into())
        .spawn(move || {
            let (tx, rx) = channel::<Vec<PathBuf>>();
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
                            let _ = tx.send(paths);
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
            while let Ok(mut paths) = rx.recv() {
                while let Ok(more) = rx.recv_timeout(Duration::from_millis(300)) {
                    paths.extend(more);
                }
                paths.sort();
                paths.dedup();
                on_change(paths);
            }
        })
        .expect("spawn ext-watch");
}
