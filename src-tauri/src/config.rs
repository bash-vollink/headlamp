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
    /// Clipboard history settings.
    pub clipboard: ClipboardConfig,
    /// Optional global hotkeys for window commands: command id → shortcut,
    /// e.g. {"left-half": "Ctrl+Alt+Left"}. None by default.
    pub window_hotkeys: std::collections::BTreeMap<String, String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct ClipboardConfig {
    /// Record clipboard history at all.
    pub enabled: bool,
    /// Hotkey that opens Clipboard History directly. Empty string: none.
    pub hotkey: String,
    /// Unpinned entries older than this are deleted.
    pub retention_days: u32,
    /// At most this many unpinned entries are kept.
    pub max_entries: u32,
    /// Apps whose copies are never recorded: bundle ids or app names.
    pub ignored_apps: Vec<String>,
    /// How often the pasteboard change counter is checked.
    pub poll_interval_ms: u64,
    /// Images larger than this (raw bytes) are skipped.
    pub max_image_mb: u32,
}

impl Default for ClipboardConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            hotkey: "Cmd+Shift+V".into(),
            retention_days: 30,
            max_entries: 1000,
            ignored_apps: vec![
                "com.bitwarden.desktop".into(),
                "Bitwarden".into(),
                "com.1password.1password".into(),
                "com.agilebits.onepassword7".into(),
                "1Password".into(),
                "com.apple.keychainaccess".into(),
                "Keychain Access".into(),
                "com.apple.Passwords".into(),
            ],
            poll_interval_ms: 300,
            max_image_mb: 25,
        }
    }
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
            clipboard: ClipboardConfig::default(),
            window_hotkeys: Default::default(),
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
