//! User configuration, stored as JSON in the app config dir
//! (`~/Library/Application Support/dev.headlamp.launcher/config.json`).
//!
//! The file is created with defaults on first run. Unknown fields are ignored and
//! missing fields fall back to defaults, so adding a field never breaks old files.

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// Where macOS and installers put apps; always scanned (missing ones are skipped),
/// so old config files with a shorter `app_dirs` still find everything.
pub const STANDARD_APP_DIRS: &[&str] = &[
    "/Applications",
    "/System/Applications",
    "/System/Applications/Utilities",
    // Keychain Access, Directory Utility, Ticket Viewer, Archive Utility…
    "/System/Library/CoreServices/Applications",
    "/System/Library/CoreServices/Finder.app",
    "~/Applications",
    // Simulator, Instruments, FileMerge…
    "/Applications/Xcode.app/Contents/Applications",
    "/Applications/Xcode.app/Contents/Developer/Applications",
];

/// Hotkey target of the launcher toggle.
pub const LAUNCHER: &str = "launcher";
/// Hotkey target (and global id) of Clipboard History.
pub const CLIPBOARD: &str = "clip:history";

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    /// Global hotkey that toggles the panel, in tauri-plugin-global-shortcut syntax
    /// (e.g. "Alt+Space", "CmdOrCtrl+Shift+K").
    pub hotkey: String,
    /// Extra folders scanned for `.app` bundles (one level deep, plus one level of
    /// plain sub-folders), on top of `STANDARD_APP_DIRS`, which are always scanned.
    /// Entries may also point straight at a single `.app`. `~` expands.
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
    pub window_hotkeys: BTreeMap<String, String>,
    /// Global hotkeys for any command in the search: global id ("ext:<ext>/<cmd>",
    /// "apps:/Applications/Safari.app", "ai:chat"...) → shortcut. Window commands
    /// and Clipboard History keep using `window_hotkeys` / `clipboard.hotkey`.
    pub command_hotkeys: BTreeMap<String, String>,
    /// In-app keys of the launcher itself (see `KEYMAP_DEFAULTS`): name →
    /// `{"key": "k", "modifiers": ["cmd"]}`. Missing names use the default.
    pub keymap: BTreeMap<String, Value>,
    /// User overrides of action shortcuts in extension and built-in views:
    /// "<source>#<action id>" → shortcut, or null to remove the shortcut.
    /// `source` is the extension id or "builtin:<Feature>".
    pub action_shortcuts: BTreeMap<String, Option<Value>>,
    /// Inline answers in the main search (math, units, distances).
    pub answers: AnswersConfig,
    /// Hyper Key: one key (Caps Lock by default) that acts as ⌃⌥⇧⌘.
    pub hyper: HyperConfig,
    /// Check GitHub Releases for updates in the background (release builds).
    pub check_for_updates: bool,
    /// File search (Spotlight on macOS).
    pub file_search: FileSearchConfig,
    /// Script Commands (docs/script-commands.md).
    pub scripts: ScriptsConfig,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ScriptsConfig {
    /// Folders searched (with subfolders) for scripts with a Raycast-style
    /// header. `~` expands.
    pub folders: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct FileSearchConfig {
    pub enabled: bool,
    /// Show "Search Files for …" at the end of the main search results.
    pub fallback: bool,
    /// Folders searched (recursively). `~` expands.
    pub scopes: Vec<String>,
    /// Skipped paths: entries with a `/` (or starting with `~`) are path
    /// prefixes; bare names skip any folder or file with that exact name.
    pub exclude: Vec<String>,
    /// Include files and folders whose name starts with a dot.
    pub show_hidden: bool,
    /// Results shown in the list.
    pub max_results: usize,
}

impl Default for FileSearchConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            fallback: true,
            scopes: vec!["~".into()],
            exclude: vec!["~/Library".into(), "node_modules".into(), ".Trash".into()],
            show_hidden: false,
            max_results: 100,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct HyperConfig {
    pub enabled: bool,
    /// "caps_lock", "right_command", "right_option", "right_control" or "right_shift".
    pub key: String,
    /// ⌃⌥⇧⌘ when true, ⌃⌥⌘ when false.
    pub include_shift: bool,
    /// What a quick press of the key alone does: "caps_lock", "escape" or "none".
    pub alone: String,
}

impl Default for HyperConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            key: "caps_lock".into(),
            include_shift: true,
            alone: "caps_lock".into(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct AnswersConfig {
    pub enabled: bool,
    /// Answer "A to B distance" (straight line, from the offline city list).
    pub distance: bool,
    /// "mi" or "km": unit for distances.
    pub distance_unit: String,
    /// Look up places missing from the offline list with `geocoder_url`
    /// (sends the place name). Off by default: distances work offline.
    pub online_fallback: bool,
    /// Also show driving distance from `routing_url` (sends coordinates). Off by default.
    pub driving: bool,
    /// Photon-compatible geocoder (`{url}?q=…&limit=1`). Free, no key.
    pub geocoder_url: String,
    /// OSRM-compatible router base for driving distance.
    pub routing_url: String,
}

impl Default for AnswersConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            distance: true,
            online_fallback: false,
            driving: false,
            geocoder_url: "https://photon.komoot.io/api/".into(),
            routing_url: "https://routing.openstreetmap.de/routed-car".into(),
            distance_unit: "mi".into(),
        }
    }
}

/// In-app keys: (name, title, default key, default modifiers). Arrows, Enter
/// and Esc are fixed.
pub const KEYMAP_DEFAULTS: &[(&str, &str, &str, &[&str])] = &[
    ("actions-menu", "Open Actions menu", "k", &["cmd"]),
    ("settings", "Open Settings", ",", &["cmd"]),
    ("next", "Next item (in addition to ↓)", "n", &["ctrl"]),
    (
        "previous",
        "Previous item (in addition to ↑)",
        "p",
        &["ctrl"],
    ),
    ("retry", "Retry a failed extension", "r", &["cmd"]),
];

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
            app_dirs: Vec::new(),
            rescan_interval_secs: 600,
            max_results: 50,
            extension_dev_paths: Vec::new(),
            clipboard: ClipboardConfig::default(),
            window_hotkeys: Default::default(),
            command_hotkeys: Default::default(),
            keymap: Default::default(),
            action_shortcuts: Default::default(),
            answers: AnswersConfig::default(),
            hyper: HyperConfig::default(),
            check_for_updates: true,
            file_search: FileSearchConfig::default(),
            scripts: ScriptsConfig::default(),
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

    /// Write the config back (pretty JSON, atomically via a temp file).
    pub fn save(&self, dir: &Path) -> Result<(), String> {
        let path = dir.join("config.json");
        let tmp = dir.join("config.json.tmp");
        let text = serde_json::to_string_pretty(self).map_err(|e| e.to_string())?;
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
        std::fs::write(&tmp, text).map_err(|e| e.to_string())?;
        std::fs::rename(&tmp, &path).map_err(|e| e.to_string())
    }

    /// Every in-app key with the user's overrides applied: (name, title, shortcut).
    pub fn keymap_resolved(&self) -> Vec<(&'static str, &'static str, Value)> {
        KEYMAP_DEFAULTS
            .iter()
            .map(|(name, title, key, mods)| {
                let v = self
                    .keymap
                    .get(*name)
                    .cloned()
                    .unwrap_or_else(|| json!({ "key": key, "modifiers": mods }));
                (*name, *title, v)
            })
            .collect()
    }

    /// The global hotkey of a target: "launcher", "clip:history", "win:<op>" or
    /// any other command global id. Empty strings count as none.
    pub fn global_hotkey(&self, target: &str) -> Option<&str> {
        let s = match target {
            LAUNCHER => Some(self.hotkey.as_str()),
            CLIPBOARD => Some(self.clipboard.hotkey.as_str()),
            _ => match target.strip_prefix("win:") {
                Some(op) => self.window_hotkeys.get(op).map(String::as_str),
                None => self.command_hotkeys.get(target).map(String::as_str),
            },
        };
        s.filter(|s| !s.trim().is_empty())
    }

    pub fn set_global_hotkey(&mut self, target: &str, shortcut: Option<String>) {
        let v = shortcut.unwrap_or_default();
        match target {
            LAUNCHER => self.hotkey = v,
            CLIPBOARD => self.clipboard.hotkey = v,
            _ => {
                let (map, key) = match target.strip_prefix("win:") {
                    Some(op) => (&mut self.window_hotkeys, op),
                    None => (&mut self.command_hotkeys, target),
                };
                if v.is_empty() {
                    map.remove(key);
                } else {
                    map.insert(key.to_owned(), v);
                }
            }
        }
    }

    /// All (target, shortcut) pairs that should be registered.
    pub fn global_hotkeys(&self) -> Vec<(String, String)> {
        let mut out = Vec::new();
        let mut push = |t: String| {
            if let Some(s) = self.global_hotkey(&t) {
                out.push((t.clone(), s.to_owned()));
            }
        };
        push(LAUNCHER.into());
        if self.clipboard.enabled {
            push(CLIPBOARD.into());
        }
        for op in self.window_hotkeys.keys() {
            push(format!("win:{op}"));
        }
        for id in self.command_hotkeys.keys() {
            push(id.clone());
        }
        out
    }

    pub fn expanded_dev_paths(&self) -> Vec<PathBuf> {
        self.extension_dev_paths
            .iter()
            .map(|d| expand_tilde(d))
            .collect()
    }

    pub fn expanded_script_folders(&self) -> Vec<PathBuf> {
        self.scripts
            .folders
            .iter()
            .map(|d| expand_tilde(d))
            .collect()
    }

    /// `STANDARD_APP_DIRS` plus the user's `app_dirs`, without duplicates.
    pub fn expanded_app_dirs(&self) -> Vec<PathBuf> {
        let mut out: Vec<PathBuf> = Vec::new();
        for d in STANDARD_APP_DIRS
            .iter()
            .copied()
            .chain(self.app_dirs.iter().map(String::as_str))
        {
            let p = expand_tilde(d.trim_end_matches('/'));
            if !out.contains(&p) {
                out.push(p);
            }
        }
        out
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn app_dirs_include_standard_ones_once() {
        // An old config with the previous default list, plus an extra folder.
        let cfg = Config {
            app_dirs: vec![
                "/Applications".into(),
                "/System/Applications/".into(),
                "/Users/Shared/Apps".into(),
            ],
            ..Default::default()
        };
        let dirs = cfg.expanded_app_dirs();
        let core = PathBuf::from("/System/Library/CoreServices/Applications");
        assert!(dirs.contains(&core), "Keychain Access lives there");
        assert_eq!(dirs.iter().filter(|d| **d == core).count(), 1);
        assert_eq!(
            dirs.iter()
                .filter(|d| d.as_path() == Path::new("/System/Applications"))
                .count(),
            1
        );
        assert_eq!(dirs.last().unwrap(), &PathBuf::from("/Users/Shared/Apps"));
    }

    #[test]
    fn finds_keychain_access() {
        let p = Path::new("/System/Library/CoreServices/Applications/Keychain Access.app");
        if !p.exists() {
            return; // older macOS kept it in Utilities
        }
        let apps = crate::providers::apps::scan::scan(&Config::default().expanded_app_dirs());
        assert!(apps.iter().any(|a| a.path == p));
    }
}
