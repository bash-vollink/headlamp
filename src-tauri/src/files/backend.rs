//! Platform-neutral file search types. A `Backend` turns a `Request` into
//! `Hit`s; everything else (scopes, exclusions, ranking, the view, actions)
//! lives above it, so a Linux backend (plocate, Tracker, Baloo, or a plain
//! walker) only has to implement `search`.

use std::path::{Path, PathBuf};

/// How a name must match the terms (always case- and diacritic-insensitive).
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Match {
    /// The whole name, or the name without its extension, is the terms joined
    /// by spaces.
    Exact,
    /// Every term starts a word of the name.
    WordPrefix,
    /// The name contains every term (terms of one or two letters still match
    /// at word starts only, or "a" would gather much of the disk).
    Contains,
}

/// What to look for.
#[derive(Debug, Clone, PartialEq)]
pub enum Find {
    Name {
        terms: Vec<String>,
        how: Match,
        /// Only files opened in the last this-many days.
        used_within_days: Option<u32>,
    },
    /// Files used in the last `days` days, any name.
    Recent { days: u32 },
}

#[derive(Debug, Clone)]
pub struct Request {
    pub find: Find,
    /// Folders to search, recursively.
    pub scopes: Vec<PathBuf>,
    /// Stop gathering after this many raw hits (before exclusions and ranking).
    pub cap: usize,
}

/// One file or folder found by a backend.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Hit {
    pub path: String,
    pub name: String,
    pub is_dir: bool,
    /// Uniform type identifier (macOS) or MIME type.
    pub content_type: Option<String>,
    /// Human-readable kind ("PDF document"), when the backend knows it.
    pub kind: Option<String>,
    pub size: Option<u64>,
    /// Unix seconds.
    pub modified: Option<i64>,
    pub last_used: Option<i64>,
}

/// A search source. `cancelled` is polled while gathering; `partial` may be
/// called with an early snapshot of a slow search.
pub trait Backend: Send + Sync {
    fn search(
        &self,
        req: &Request,
        cancelled: &dyn Fn() -> bool,
        partial: &mut dyn FnMut(Vec<Hit>),
    ) -> Result<Vec<Hit>, String>;
}

/// The backend for this platform.
pub fn platform() -> Box<dyn Backend> {
    #[cfg(target_os = "macos")]
    {
        Box::new(super::spotlight::Spotlight)
    }
    #[cfg(not(target_os = "macos"))]
    {
        compile_error!("file search needs a backend for this platform (see files/backend.rs)");
    }
}

pub fn home() -> PathBuf {
    std::env::var_os("HOME")
        .map(PathBuf::from)
        .unwrap_or_default()
}

/// `~` and `~/x` expand; trailing slashes go.
pub fn expand(p: &str, home: &Path) -> PathBuf {
    let p = p.trim();
    let p = if p.len() > 1 {
        p.trim_end_matches('/')
    } else {
        p
    };
    if p == "~" {
        home.to_path_buf()
    } else if let Some(rest) = p.strip_prefix("~/") {
        home.join(rest)
    } else {
        PathBuf::from(p)
    }
}

/// Parsed `exclude` list.
#[derive(Debug, Clone, Default)]
pub struct Filter {
    prefixes: Vec<PathBuf>,
    names: Vec<String>,
    show_hidden: bool,
}

impl Filter {
    pub fn new(exclude: &[String], show_hidden: bool, home: &Path) -> Self {
        let mut f = Filter {
            show_hidden,
            ..Default::default()
        };
        for e in exclude.iter().map(|e| e.trim()).filter(|e| !e.is_empty()) {
            if e.contains('/') || e.starts_with('~') {
                f.prefixes.push(expand(e, home));
            } else {
                f.names.push(e.to_owned());
            }
        }
        f
    }

    /// Whether `path` (absolute, found under one of `scopes`) should be hidden.
    /// Hidden-ness only counts below the scope, so a scope inside a dot folder works.
    pub fn excludes(&self, path: &Path, scopes: &[PathBuf]) -> bool {
        if self.prefixes.iter().any(|p| path.starts_with(p)) {
            return true;
        }
        let below = scopes
            .iter()
            .filter(|s| path.starts_with(s))
            .max_by_key(|s| s.as_os_str().len())
            .and_then(|s| path.strip_prefix(s).ok())
            .unwrap_or(path);
        below.components().any(|c| {
            let c = c.as_os_str().to_string_lossy();
            (!self.show_hidden && c.starts_with('.')) || self.names.iter().any(|n| *n == c)
        })
    }
}

/// The folders to hand the backend. A scope that directly contains an
/// excluded folder (home contains ~/Library) is replaced by its children, so
/// the backend never gathers thousands of hits we'd throw away. Loose files in
/// such a scope come back in the second list, for the caller to match itself.
pub fn effective_scopes(scopes: &[PathBuf], filter: &Filter) -> (Vec<PathBuf>, Vec<PathBuf>) {
    let mut dirs = Vec::new();
    let mut loose = Vec::new();
    for s in scopes {
        let blocks_child = filter
            .prefixes
            .iter()
            .any(|p| p.parent() == Some(s.as_path()));
        if !blocks_child {
            if !dirs.contains(s) {
                dirs.push(s.clone());
            }
            continue;
        }
        let Ok(rd) = std::fs::read_dir(s) else {
            continue;
        };
        for e in rd.flatten() {
            let p = e.path();
            if filter.excludes(&p, std::slice::from_ref(s)) {
                continue;
            }
            // Packages (.app) are directories but behave as files here.
            let is_dir = e.file_type().is_ok_and(|t| t.is_dir());
            if is_dir && !dirs.contains(&p) {
                dirs.push(p.clone());
            }
            loose.push(p);
        }
    }
    (dirs, loose)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn home() -> PathBuf {
        PathBuf::from("/Users/me")
    }

    #[test]
    fn expands_tilde() {
        assert_eq!(expand("~", &home()), home());
        assert_eq!(expand("~/Docs/", &home()), home().join("Docs"));
        assert_eq!(expand("/Volumes/X", &home()), PathBuf::from("/Volumes/X"));
        assert_eq!(expand("/", &home()), PathBuf::from("/"));
    }

    #[test]
    fn filter_skips_prefixes_names_and_dotfiles() {
        let f = Filter::new(&["~/Library".into(), "node_modules".into()], false, &home());
        let scopes = vec![home()];
        let p = |s: &str| PathBuf::from(s);
        assert!(f.excludes(&p("/Users/me/Library/Caches/x"), &scopes));
        assert!(f.excludes(&p("/Users/me/Code/app/node_modules/a/b.js"), &scopes));
        assert!(f.excludes(&p("/Users/me/.config/foo"), &scopes));
        assert!(f.excludes(&p("/Users/me/Code/.git/HEAD"), &scopes));
        assert!(!f.excludes(&p("/Users/me/Code/app/src/main.rs"), &scopes));
        // "node_modules" is a whole-name match, not a substring.
        assert!(!f.excludes(&p("/Users/me/node_modules_notes.txt"), &scopes));
        // A scope inside a dot folder still works.
        let dot = vec![p("/Users/me/.config")];
        assert!(!f.excludes(&p("/Users/me/.config/fish/config.fish"), &dot));
        let shown = Filter::new(&[], true, &home());
        assert!(!shown.excludes(&p("/Users/me/.config/foo"), &scopes));
    }

    #[test]
    fn scopes_split_around_excluded_children() {
        let dir = std::env::temp_dir().join(format!("hl-scopes-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        for d in ["Library", "Documents", ".hidden", "Code"] {
            std::fs::create_dir_all(dir.join(d)).unwrap();
        }
        std::fs::write(dir.join("notes.txt"), "x").unwrap();
        let f = Filter::new(&[format!("{}/Library", dir.display())], false, &home());
        let (mut dirs, loose) = effective_scopes(std::slice::from_ref(&dir), &f);
        dirs.sort();
        assert_eq!(dirs, vec![dir.join("Code"), dir.join("Documents")]);
        assert!(loose.contains(&dir.join("notes.txt")));
        // A scope without excluded children passes through untouched.
        let (dirs, loose) = effective_scopes(&[dir.join("Code")], &f);
        assert_eq!(dirs, vec![dir.join("Code")]);
        assert!(loose.is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
