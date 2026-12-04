//! Installing extensions from git repositories (and local folders).
//!
//! A source is a git URL with an optional ref and sub-folder:
//!   `owner/repo` (GitHub), `https://github.com/owner/repo`, `git@host:owner/repo.git`,
//!   `https://github.com/owner/repo/tree/<ref>/<path>`, `…#<ref>`, `file:///path/to/repo`.
//! The repository is cloned shallowly into a temporary folder (no hooks, no
//! submodules, never prompting for credentials), searched for `headlamp.json`
//! files (the root, or folders up to three levels down, so one repository can
//! hold several extensions), and each chosen extension folder is copied into the
//! installed extensions folder with a `.headlamp-source.json` that records where
//! it came from, so it can be updated later. The app's file watcher picks up the
//! change and loads it.
//!
//! Installing runs nothing from the repository: the extension's code only runs
//! when one of its commands is used.

use super::discovery::installed_dir;
use super::manifest::{self, MANIFEST_FILE};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

pub const SOURCE_FILE: &str = ".headlamp-source.json";
const MAX_DEPTH: usize = 3;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Source {
    /// Clone URL.
    pub url: String,
    /// Branch, tag or commit; the default branch when None.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub git_ref: Option<String>,
    /// Folder inside the repository to look in.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
}

/// What `.headlamp-source.json` holds.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Installed {
    #[serde(flatten)]
    pub source: Source,
    /// Folder of this extension inside the repository ("" for the root).
    pub folder: String,
    pub commit: String,
    /// Seconds since 1970.
    pub installed_at: u64,
}

/// An extension found in a fetched repository.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Candidate {
    /// Folder inside the repository ("" for the root).
    pub folder: String,
    pub id: Option<String>,
    pub name: Option<String>,
    pub version: Option<String>,
    pub description: Option<String>,
    pub capabilities: Vec<String>,
    pub commands: Vec<String>,
    /// Validation problems; such an extension can't be installed.
    pub errors: Vec<String>,
    /// Version of the extension with this id that is installed now, if any.
    pub installed_version: Option<String>,
}

/// A cloned repository; the temporary folder is deleted on drop.
pub struct Fetched {
    pub source: Source,
    pub commit: String,
    pub candidates: Vec<Candidate>,
    root: PathBuf,
    tmp: PathBuf,
}

impl Drop for Fetched {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.tmp);
    }
}

/// Parse what a user typed. Errors are user-facing.
pub fn parse_source(
    text: &str,
    git_ref: Option<&str>,
    path: Option<&str>,
) -> Result<Source, String> {
    let mut s = text.trim().to_owned();
    if s.is_empty() {
        return Err("enter a git repository (owner/repo or a URL)".into());
    }
    let mut r = git_ref.map(str::to_owned).filter(|x| !x.is_empty());
    let mut p = path.map(str::to_owned).filter(|x| !x.is_empty());
    if let Some((base, frag)) = s.clone().split_once('#') {
        s = base.to_owned();
        if r.is_none() && !frag.is_empty() {
            r = Some(frag.to_owned());
        }
    }
    // GitHub/GitLab-style browse URLs: https://github.com/o/r/tree/<ref>/<path>
    if let Some(i) = s.find("/tree/").filter(|_| s.starts_with("https://")) {
        let rest = s[i + "/tree/".len()..].to_owned();
        s.truncate(i);
        let mut parts = rest.splitn(2, '/');
        if r.is_none() {
            r = parts.next().map(str::to_owned).filter(|x| !x.is_empty());
        } else {
            parts.next();
        }
        if p.is_none() {
            p = parts
                .next()
                .map(|x| x.trim_matches('/').to_owned())
                .filter(|x| !x.is_empty());
        }
    }
    let url = if s.starts_with("https://")
        || s.starts_with("http://")
        || s.starts_with("ssh://")
        || s.starts_with("file://")
        || s.starts_with("git@")
    {
        s.trim_end_matches('/').to_owned()
    } else if let Some(rest) = s.strip_prefix("github.com/") {
        format!("https://github.com/{}", rest.trim_end_matches('/'))
    } else if s.split('/').count() == 2
        && s.split('/').all(|x| {
            !x.is_empty()
                && x.chars()
                    .all(|c| c.is_ascii_alphanumeric() || "-_.".contains(c))
        })
    {
        format!("https://github.com/{s}")
    } else {
        return Err(format!(
            "{s:?} isn't a git repository: use owner/repo (GitHub) or a full URL"
        ));
    };
    if let Some(x) = &r
        && (x.starts_with('-') || x.contains(char::is_whitespace))
    {
        return Err(format!("invalid ref {x:?}"));
    }
    if let Some(x) = &p
        && (x.starts_with('/') || x.split('/').any(|c| c == ".."))
    {
        return Err(format!("invalid path {x:?}"));
    }
    Ok(Source {
        url,
        git_ref: r,
        path: p,
    })
}

fn git(args: &[&str], cwd: Option<&Path>) -> Result<String, String> {
    let mut cmd = Command::new("git");
    cmd.args([
        "-c",
        "core.hooksPath=/dev/null",
        "-c",
        "protocol.file.allow=always",
    ])
    .args(args)
    .env("GIT_TERMINAL_PROMPT", "0")
    .env("GIT_ASKPASS", "/usr/bin/false")
    .env("PATH", crate::platform::shellenv::login_path());
    if let Some(d) = cwd {
        cmd.current_dir(d);
    }
    let out = cmd.output().map_err(|e| {
        if e.kind() == std::io::ErrorKind::NotFound {
            "git isn't installed (install the Xcode Command Line Tools: xcode-select --install)"
                .to_string()
        } else {
            format!("couldn't run git: {e}")
        }
    })?;
    if out.status.success() {
        Ok(String::from_utf8_lossy(&out.stdout).trim().to_owned())
    } else {
        let err = String::from_utf8_lossy(&out.stderr);
        let line = err
            .lines()
            .rev()
            .find(|l| l.starts_with("fatal:") || l.starts_with("error:"))
            .or_else(|| err.lines().last())
            .unwrap_or("git failed")
            .trim()
            .to_owned();
        Err(
            if line.contains("could not read Username")
                || line.contains("Authentication failed")
                || line.contains("Repository not found")
            {
                format!("{line} (private repositories aren't supported yet; is the URL right?)")
            } else {
                line
            },
        )
    }
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or(Duration::ZERO)
        .as_secs()
}

/// Clone `source` and list the extensions in it.
pub fn fetch(source: &Source) -> Result<Fetched, String> {
    let tmp = std::env::temp_dir().join(format!(
        "headlamp-install-{}-{}",
        std::process::id(),
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or(Duration::ZERO)
            .as_nanos()
    ));
    std::fs::create_dir_all(&tmp).map_err(|e| e.to_string())?;
    let mut fetched = Fetched {
        source: source.clone(),
        commit: String::new(),
        candidates: Vec::new(),
        root: tmp.join("repo"),
        tmp,
    };
    let repo = fetched.tmp.join("repo");
    let repo_s = repo.to_string_lossy().into_owned();
    let mut args = vec!["clone", "--depth", "1", "--no-tags", "--quiet"];
    if let Some(r) = &source.git_ref {
        args.extend(["--branch", r]);
    }
    args.extend(["--", source.url.as_str(), repo_s.as_str()]);
    if let Err(e) = git(&args, None) {
        // A commit id can't be cloned with --branch: clone fully, then check it out.
        let Some(r) = source
            .git_ref
            .as_deref()
            .filter(|r| r.len() >= 7 && r.chars().all(|c| c.is_ascii_hexdigit()))
        else {
            return Err(e);
        };
        let _ = std::fs::remove_dir_all(&repo);
        git(
            &["clone", "--no-tags", "--quiet", "--", &source.url, &repo_s],
            None,
        )?;
        git(&["checkout", "--quiet", "--detach", r], Some(&repo))?;
    }
    fetched.commit = git(&["rev-parse", "HEAD"], Some(&repo))?;
    let root = match &source.path {
        Some(p) => repo.join(p),
        None => repo.clone(),
    };
    if !root.is_dir() {
        return Err(format!(
            "no folder {:?} in the repository",
            source.path.as_deref().unwrap_or("")
        ));
    }
    let mut dirs = Vec::new();
    find_manifests(&root, 0, &mut dirs);
    dirs.sort();
    let installed = installed_dir();
    for dir in dirs {
        let folder = dir
            .strip_prefix(&repo)
            .unwrap_or(&dir)
            .to_string_lossy()
            .into_owned();
        fetched.candidates.push(candidate(&dir, folder, &installed));
    }
    fetched.root = repo;
    if fetched.candidates.is_empty() {
        return Err(format!(
            "no {MANIFEST_FILE} found in the repository{}",
            source
                .path
                .as_deref()
                .map(|p| format!(" under {p:?}"))
                .unwrap_or_default()
        ));
    }
    Ok(fetched)
}

/// Folders with a manifest: `dir` itself, else sub-folders down to MAX_DEPTH.
fn find_manifests(dir: &Path, depth: usize, out: &mut Vec<PathBuf>) {
    if dir.join(MANIFEST_FILE).is_file() {
        out.push(dir.to_path_buf());
        return; // an extension's own sub-folders aren't other extensions
    }
    if depth >= MAX_DEPTH {
        return;
    }
    let Ok(rd) = std::fs::read_dir(dir) else {
        return;
    };
    for e in rd.flatten() {
        let name = e.file_name();
        let name = name.to_string_lossy();
        if name.starts_with('.') || name == "node_modules" || name == "target" {
            continue;
        }
        // Don't follow symlinks out of the repository.
        if e.file_type().is_ok_and(|t| t.is_dir()) {
            find_manifests(&e.path(), depth + 1, out);
        }
    }
}

fn candidate(dir: &Path, folder: String, installed: &Path) -> Candidate {
    match manifest::load(dir, false) {
        Ok(ext) => {
            let m = &ext.manifest;
            let installed_version = manifest::load(&installed.join(&m.id), false)
                .ok()
                .map(|e| e.manifest.version);
            Candidate {
                folder,
                id: Some(m.id.clone()),
                name: Some(m.name.clone()),
                version: Some(m.version.clone()),
                description: Some(m.description.clone()).filter(|d| !d.is_empty()),
                capabilities: m.capabilities.clone(),
                commands: m.commands.iter().map(|c| c.title.clone()).collect(),
                errors: Vec::new(),
                installed_version,
            }
        }
        Err(errors) => {
            // Show what we can of a broken manifest.
            let v: serde_json::Value = std::fs::read_to_string(dir.join(MANIFEST_FILE))
                .ok()
                .and_then(|t| serde_json::from_str(&t).ok())
                .unwrap_or_default();
            let s = |k: &str| v[k].as_str().map(str::to_owned);
            Candidate {
                folder,
                id: s("id"),
                name: s("name"),
                version: s("version"),
                description: s("description"),
                capabilities: Vec::new(),
                commands: Vec::new(),
                errors,
                installed_version: None,
            }
        }
    }
}

impl Fetched {
    /// Install the extension with this id (from `candidates`). Replaces an
    /// installed copy with the same id. Returns the installed folder.
    pub fn install(&self, id: &str) -> Result<PathBuf, String> {
        let c = self
            .candidates
            .iter()
            .find(|c| c.id.as_deref() == Some(id))
            .ok_or_else(|| format!("no extension {id:?} in this repository"))?;
        if !c.errors.is_empty() {
            return Err(format!("{id} is invalid: {}", c.errors.join("; ")));
        }
        let src = self.root.join(&c.folder);
        let record = Installed {
            source: self.source.clone(),
            folder: c.folder.clone(),
            commit: self.commit.clone(),
            installed_at: now(),
        };
        install_folder(&src, id, Some(&record))
    }
}

/// Copy `src` into the installed folder as `<id>`, replacing what's there
/// (a symlinked install only loses its link). Writes the source record.
pub fn install_folder(src: &Path, id: &str, record: Option<&Installed>) -> Result<PathBuf, String> {
    let installed = installed_dir();
    std::fs::create_dir_all(&installed).map_err(|e| e.to_string())?;
    // Stage next to (not inside) the watched folder, then swap in with renames.
    let staging_root = installed
        .parent()
        .map(|p| p.join("extensions-staging"))
        .ok_or("bad extensions folder")?;
    let stage = staging_root.join(format!("{id}-{}", now()));
    let _ = std::fs::remove_dir_all(&stage);
    std::fs::create_dir_all(&staging_root).map_err(|e| e.to_string())?;
    copy_dir(src, &stage).map_err(|e| format!("copy failed: {e}"))?;
    if let Some(r) = record {
        let json = serde_json::to_string_pretty(r).map_err(|e| e.to_string())?;
        std::fs::write(stage.join(SOURCE_FILE), json).map_err(|e| e.to_string())?;
    }
    let dest = installed.join(id);
    let old = staging_root.join(format!("{id}-old-{}", now()));
    if dest.is_symlink() || dest.is_file() {
        std::fs::remove_file(&dest).map_err(|e| e.to_string())?;
    } else if dest.exists() {
        std::fs::rename(&dest, &old).map_err(|e| e.to_string())?;
    }
    if let Err(e) = std::fs::rename(&stage, &dest) {
        let _ = std::fs::rename(&old, &dest);
        return Err(format!("install failed: {e}"));
    }
    let _ = std::fs::remove_dir_all(&old);
    let _ = std::fs::remove_dir(&staging_root);
    Ok(dest)
}

/// Copy a folder, skipping `.git`; symlinks are copied as links.
pub fn copy_dir(src: &Path, dest: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(dest)?;
    for entry in std::fs::read_dir(src)? {
        let entry = entry?;
        let name = entry.file_name();
        if name == ".git" || name == SOURCE_FILE {
            continue;
        }
        let (from, to) = (entry.path(), dest.join(&name));
        let t = entry.file_type()?;
        if t.is_symlink() {
            std::os::unix::fs::symlink(std::fs::read_link(&from)?, &to)?;
        } else if t.is_dir() {
            copy_dir(&from, &to)?;
        } else {
            std::fs::copy(&from, &to)?;
        }
    }
    Ok(())
}

/// Where an installed extension came from (None for local copies and links).
pub fn source_of(dir: &Path) -> Option<Installed> {
    let text = std::fs::read_to_string(dir.join(SOURCE_FILE)).ok()?;
    serde_json::from_str(&text).ok()
}

/// Re-install an extension from its recorded source (newest commit of its ref).
pub fn update(id: &str) -> Result<(PathBuf, Installed, Option<String>), String> {
    let dir = installed_dir().join(id);
    let rec =
        source_of(&dir).ok_or_else(|| format!("{id} wasn't installed from a git repository"))?;
    let old_commit = rec.commit.clone();
    let mut src = rec.source.clone();
    // Look exactly where it was found last time.
    if !rec.folder.is_empty() {
        src.path = Some(rec.folder.clone());
    }
    let fetched = fetch(&src)?;
    let path = fetched.install(id)?;
    // Keep the original source (not the narrowed path) in the record.
    let new = Installed {
        source: rec.source,
        folder: rec.folder,
        commit: fetched.commit.clone(),
        installed_at: now(),
    };
    let _ = std::fs::write(
        path.join(SOURCE_FILE),
        serde_json::to_string_pretty(&new).unwrap_or_default(),
    );
    let changed = (old_commit != new.commit).then_some(old_commit);
    Ok((path, new, changed))
}

/// Why installing `id` from `source` would replace something it shouldn't: an
/// extension with that id is installed and came from elsewhere (or is a local
/// copy or link). None if the folder is free or holds the same repository.
pub fn conflict(id: &str, source: &Source) -> Option<String> {
    let existing = installed_dir().join(id);
    if !(existing.exists() || existing.is_symlink()) {
        return None;
    }
    match source_of(&existing) {
        Some(r) if r.source.url == source.url => None,
        Some(r) => Some(format!("{id} is already installed from {}", r.source.url)),
        None if existing.is_symlink() => Some(format!(
            "{id} is already installed as a link to a local folder"
        )),
        None => Some(format!("{id} is already installed from a local folder")),
    }
}

/// Remove an installed extension (a symlinked one loses only its link).
pub fn uninstall(id: &str) -> Result<(), String> {
    if id.is_empty() || id.contains('/') || id.starts_with('.') {
        return Err(format!("invalid extension id {id:?}"));
    }
    let dest = installed_dir().join(id);
    if dest.is_symlink() {
        std::fs::remove_file(&dest).map_err(|e| e.to_string())
    } else if dest.is_dir() {
        std::fs::remove_dir_all(&dest).map_err(|e| e.to_string())
    } else {
        Err(format!("{id} isn't installed"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn src(url: &str, r: Option<&str>, p: Option<&str>) -> Source {
        Source {
            url: url.into(),
            git_ref: r.map(Into::into),
            path: p.map(Into::into),
        }
    }

    #[test]
    fn parses_sources() {
        let gh = "https://github.com/bash-vollink/headlamp-bitwarden";
        assert_eq!(
            parse_source("bash-vollink/headlamp-bitwarden", None, None),
            Ok(src(gh, None, None))
        );
        assert_eq!(
            parse_source("github.com/bash-vollink/headlamp-bitwarden/", None, None),
            Ok(src(gh, None, None))
        );
        assert_eq!(
            parse_source(&format!("{gh}#v1.2.0"), None, None),
            Ok(src(gh, Some("v1.2.0"), None))
        );
        assert_eq!(
            parse_source(
                "https://github.com/o/r/tree/main/extensions/weather",
                None,
                None
            ),
            Ok(src(
                "https://github.com/o/r",
                Some("main"),
                Some("extensions/weather")
            ))
        );
        assert_eq!(
            parse_source("git@github.com:o/r.git", Some("dev"), Some("ext")),
            Ok(src("git@github.com:o/r.git", Some("dev"), Some("ext")))
        );
        assert!(parse_source("", None, None).is_err());
        assert!(parse_source("just words", None, None).is_err());
        assert!(parse_source("o/r", Some("--upload-pack=x"), None).is_err());
        assert!(parse_source("o/r", None, Some("../etc")).is_err());
    }

    /// End to end with a local repository holding two extensions.
    #[test]
    fn fetches_and_installs_from_a_multi_extension_repo() {
        let base = std::env::temp_dir().join(format!("hl-install-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let repo = base.join("repo");
        let installed = base.join("installed");
        let examples = Path::new(env!("CARGO_MANIFEST_DIR")).join("../extensions/examples");
        copy_dir(
            &examples.join("hello-ts"),
            &repo.join("extensions/hello-ts"),
        )
        .unwrap();
        copy_dir(
            &examples.join("unicode-py"),
            &repo.join("extensions/unicode-py"),
        )
        .unwrap();
        std::fs::create_dir_all(repo.join("extensions/broken")).unwrap();
        std::fs::write(repo.join("extensions/broken/headlamp.json"), "{}").unwrap();
        let g = |args: &[&str]| {
            let ok = Command::new("git")
                .args(args)
                .current_dir(&repo)
                .env("GIT_AUTHOR_NAME", "t")
                .env("GIT_AUTHOR_EMAIL", "t@example.com")
                .env("GIT_COMMITTER_NAME", "t")
                .env("GIT_COMMITTER_EMAIL", "t@example.com")
                .output()
                .unwrap()
                .status
                .success();
            assert!(ok, "git {args:?}");
        };
        g(&["init", "-q", "-b", "main"]);
        g(&["add", "."]);
        g(&["commit", "-q", "-m", "init"]);

        // SAFETY: only this test reads HEADLAMP_EXTENSIONS_DIR.
        unsafe { std::env::set_var("HEADLAMP_EXTENSIONS_DIR", &installed) };
        let s = parse_source(&format!("file://{}", repo.display()), None, None).unwrap();
        let f = fetch(&s).unwrap();
        let ids: Vec<_> = f.candidates.iter().map(|c| c.id.clone()).collect();
        assert_eq!(
            ids,
            vec![None, Some("hello-ts".into()), Some("unicode-py".into())]
        );
        assert!(!f.candidates[0].errors.is_empty(), "broken one is reported");
        assert_eq!(f.commit.len(), 40);

        let dir = f.install("unicode-py").unwrap();
        assert!(dir.join("headlamp.json").is_file());
        let rec = source_of(&dir).unwrap();
        assert_eq!(rec.folder, "extensions/unicode-py");
        assert_eq!(rec.commit, f.commit);
        assert!(f.install("broken").is_err());
        drop(f);

        // Update: a new commit is picked up and recorded.
        std::fs::write(repo.join("extensions/unicode-py/NOTE"), "x").unwrap();
        g(&["add", "."]);
        g(&["commit", "-q", "-m", "two"]);
        let (dir, rec2, changed) = update("unicode-py").unwrap();
        assert!(dir.join("NOTE").is_file());
        assert_ne!(rec2.commit, rec.commit);
        assert_eq!(changed.as_deref(), Some(rec.commit.as_str()));
        assert_eq!(rec2.source.path, None, "original source kept");

        uninstall("unicode-py").unwrap();
        assert!(!dir.exists());
        let _ = std::fs::remove_dir_all(&base);
    }
}
