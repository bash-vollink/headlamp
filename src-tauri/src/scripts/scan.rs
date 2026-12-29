//! Finds scripts in the user's folders, including subfolders.

use super::meta::{self, Parsed, Script};
use serde::Serialize;
use std::collections::HashSet;
use std::path::{Path, PathBuf};

const MAX_DEPTH: usize = 6;
/// Stop here if someone adds a huge folder.
const MAX_FILES: usize = 20_000;
/// Documentation about scripts contains example headers.
const SKIP_EXTS: &[&str] = &["md", "markdown", "txt", "html", "json", "rst"];

/// A script that couldn't be loaded, or a folder that couldn't be read.
#[derive(Debug, Clone, Serialize)]
pub struct Problem {
    pub path: PathBuf,
    pub errors: Vec<String>,
}

#[derive(Debug, Default)]
pub struct Found {
    pub scripts: Vec<Script>,
    pub problems: Vec<Problem>,
}

struct Walk {
    found: Found,
    /// Canonical paths, so links and overlapping folders load once.
    seen: HashSet<PathBuf>,
    files: usize,
}

pub fn scan(folders: &[PathBuf]) -> Found {
    let mut w = Walk {
        found: Found::default(),
        seen: HashSet::new(),
        files: 0,
    };
    for f in folders {
        w.dir(f, 0);
    }
    if w.files >= MAX_FILES
        && let Some(f) = folders.first()
    {
        w.found.problems.push(Problem {
            path: f.clone(),
            errors: vec![format!(
                "stopped after {MAX_FILES} files; use smaller script folders"
            )],
        });
    }
    w.found
}

impl Walk {
    fn first_visit(&mut self, p: &Path) -> bool {
        std::fs::canonicalize(p).is_ok_and(|c| self.seen.insert(c))
    }

    fn dir(&mut self, dir: &Path, depth: usize) {
        let entries = match std::fs::read_dir(dir) {
            Ok(e) => e,
            Err(e) => {
                if depth == 0 {
                    self.found.problems.push(Problem {
                        path: dir.to_owned(),
                        errors: vec![format!("can't read this folder ({e})")],
                    });
                }
                return;
            }
        };
        if !self.first_visit(dir) {
            return;
        }
        let mut paths: Vec<PathBuf> = entries.flatten().map(|e| e.path()).collect();
        paths.sort();
        for p in paths {
            let name = p.file_name().unwrap_or_default().to_string_lossy();
            if name.starts_with('.') || name == "node_modules" || self.files >= MAX_FILES {
                continue;
            }
            if p.is_dir() {
                if depth < MAX_DEPTH {
                    self.dir(&p, depth + 1);
                }
            } else if p.is_file() {
                self.files += 1;
                self.file(&p);
            }
        }
    }

    fn file(&mut self, p: &Path) {
        let ext = p.extension().map(|e| e.to_string_lossy().to_lowercase());
        if ext.is_some_and(|e| SKIP_EXTS.contains(&e.as_str())) {
            return;
        }
        match meta::load(p) {
            Parsed::NotAScript => {}
            Parsed::Ok(s) => {
                if self.first_visit(p) {
                    self.found.scripts.push(*s);
                }
            }
            Parsed::Invalid(errors) => {
                if self.first_visit(p) {
                    self.found.problems.push(Problem {
                        path: p.to_owned(),
                        errors,
                    });
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bundled_examples_are_clean() {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../examples/scripts");
        let found = scan(&[dir]);
        assert!(found.problems.is_empty(), "{:?}", found.problems);
        assert_eq!(found.scripts.len(), 6);
        for s in found.scripts {
            assert!(s.warnings.is_empty(), "{:?}", s.warnings);
        }
    }

    #[test]
    fn finds_nested_scripts_once() {
        let root = std::env::temp_dir().join(format!("headlamp-scan-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        for d in ["a/b", "node_modules", ".git"] {
            std::fs::create_dir_all(root.join(d)).unwrap();
        }
        let good = "# @raycast.schemaVersion 1\n# @raycast.title T\n# @raycast.mode silent\n";
        for f in [
            "one.sh",
            "a/b/two.py",
            "README.md",
            "x.template.sh",
            "node_modules/n.sh",
            ".git/g.sh",
        ] {
            std::fs::write(root.join(f), good).unwrap();
        }
        std::fs::write(root.join("a/bad.sh"), "# @raycast.title Only").unwrap();
        std::fs::write(root.join("plain.sh"), "echo hi").unwrap();
        std::os::unix::fs::symlink(root.join("one.sh"), root.join("z-link.sh")).unwrap();
        std::os::unix::fs::symlink(&root, root.join("a/loop")).unwrap();
        let found = scan(&[root.clone(), root.join("a"), root.join("missing")]);
        let names: Vec<_> = found
            .scripts
            .iter()
            .map(|s| s.path.strip_prefix(&root).unwrap().to_owned())
            .collect();
        assert_eq!(names, [Path::new("a/b/two.py"), Path::new("one.sh")]);
        assert_eq!(found.problems.len(), 2, "bad.sh and the missing folder");
        std::fs::remove_dir_all(&root).unwrap();
    }
}
