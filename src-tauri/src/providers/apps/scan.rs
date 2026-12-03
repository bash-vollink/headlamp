use std::collections::HashSet;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone)]
pub struct AppBundle {
    pub path: PathBuf,
    /// File name without `.app` — what Finder and Spotlight show.
    pub name: String,
    pub display_name: Option<String>,
    pub bundle_name: Option<String>,
}

/// Scan each folder one level deep for `.app` bundles, descending one extra level
/// into plain (non-bundle) folders such as `/Applications/Utilities` or vendor
/// folders. An entry that is itself a `.app` is added directly.
pub fn scan(dirs: &[PathBuf]) -> Vec<AppBundle> {
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for dir in dirs {
        if is_app(dir) {
            add(dir, &mut seen, &mut out);
            continue;
        }
        let Ok(entries) = std::fs::read_dir(dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if is_hidden(&path) {
                continue;
            }
            if is_app(&path) {
                add(&path, &mut seen, &mut out);
            } else if path.is_dir() {
                let Ok(sub) = std::fs::read_dir(&path) else {
                    continue;
                };
                for e in sub.flatten() {
                    let p = e.path();
                    if is_app(&p) && !is_hidden(&p) {
                        add(&p, &mut seen, &mut out);
                    }
                }
            }
        }
    }
    out.sort_by_key(|a| a.name.to_lowercase());
    out
}

fn is_app(p: &Path) -> bool {
    p.extension().is_some_and(|e| e.eq_ignore_ascii_case("app"))
}

fn is_hidden(p: &Path) -> bool {
    p.file_name()
        .and_then(|n| n.to_str())
        .is_some_and(|n| n.starts_with('.'))
}

fn add(path: &Path, seen: &mut HashSet<PathBuf>, out: &mut Vec<AppBundle>) {
    if !seen.insert(path.to_path_buf()) || !path.is_dir() {
        return;
    }
    let Some(name) = path.file_stem().and_then(|s| s.to_str()).map(str::to_owned) else {
        return;
    };
    let (display_name, bundle_name) = read_names(path);
    out.push(AppBundle {
        path: path.to_path_buf(),
        name,
        display_name,
        bundle_name,
    });
}

fn read_names(path: &Path) -> (Option<String>, Option<String>) {
    let Ok(value) = plist::Value::from_file(path.join("Contents/Info.plist")) else {
        return (None, None);
    };
    let Some(dict) = value.as_dictionary() else {
        return (None, None);
    };
    let get = |k: &str| {
        dict.get(k)
            .and_then(|v| v.as_string())
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned)
    };
    (get("CFBundleDisplayName"), get("CFBundleName"))
}
