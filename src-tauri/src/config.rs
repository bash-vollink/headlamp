//! User configuration, stored as JSON in the app config dir
//! (`~/Library/Application Support/dev.headlamp.launcher/config.json`).
//!
//! The file is created with defaults on first run. Unknown fields are ignored and
//! missing fields fall back to defaults, so adding a field never breaks old files.

use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    /// Global hotkey that toggles the panel, in tauri-plugin-global-shortcut syntax
    /// (e.g. "Alt+Space", "CmdOrCtrl+Shift+K").
    pub hotkey: String,
    /// Folders scanned for `.app` bundles (one level deep, plus one level of plain
    /// sub-folders). Entries may also point straight at a single `.app`.
    /// A leading `~` expands to the home folder.
    pub app_dirs: Vec<String>,
    /// Fallback full rescan interval in seconds (file watching is the primary trigger).
    pub rescan_interval_secs: u64,
    /// Maximum number of results sent to the UI.
    pub max_results: usize,
    /// Extra extension folders loaded in place and reloaded when their files
    /// change (for developing extensions). `~` expands.
    pub extension_dev_paths: Vec<String>,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            hotkey: "Alt+Space".into(),
            app_dirs: vec![
                "/Applications".into(),
                "/System/Applications".into(),
                "/System/Applications/Utilities".into(),
                "~/Applications".into(),
                "/System/Library/CoreServices/Finder.app".into(),
            ],
            rescan_interval_secs: 600,
            max_results: 50,
            extension_dev_paths: Vec::new(),
        }
    }
}

impl Config {
    /// Load `config.json` from `dir`, writing defaults if it doesn't exist.
    /// A malformed file is reported and defaults are used (the file is left alone).
    pub fn load_or_create(dir: &Path) -> Self {
        let path = dir.join("config.json");
        match std::fs::read_to_string(&path) {
            Ok(text) => match serde_json::from_str(&text) {
                Ok(cfg) => cfg,
                Err(e) => {
                    log::error!(
                        "config: {} is invalid ({e}); using defaults",
                        path.display()
                    );
                    Self::default()
                }
            },
            Err(_) => {
                let cfg = Self::default();
                let _ = std::fs::create_dir_all(dir);
                if let Ok(text) = serde_json::to_string_pretty(&cfg) {
                    let _ = std::fs::write(&path, text);
                }
                cfg
            }
        }
    }

    pub fn expanded_dev_paths(&self) -> Vec<PathBuf> {
        self.extension_dev_paths
            .iter()
            .map(|d| expand_tilde(d))
            .collect()
    }

    pub fn expanded_app_dirs(&self) -> Vec<PathBuf> {
        self.app_dirs.iter().map(|d| expand_tilde(d)).collect()
    }
}

pub fn expand_tilde(p: &str) -> PathBuf {
    if let Some(rest) = p.strip_prefix("~/")
        && let Some(home) = std::env::var_os("HOME")
    {
        return PathBuf::from(home).join(rest);
    }
    PathBuf::from(p)
}
