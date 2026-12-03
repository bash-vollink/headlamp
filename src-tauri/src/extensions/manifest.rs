//! `headlamp.json`: loading and validation (schema + semantic checks).

use super::schema::schema;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};

pub const MANIFEST_FILE: &str = "headlamp.json";

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Manifest {
    pub id: String,
    pub name: String,
    pub version: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub author: Option<String>,
    #[serde(default)]
    pub icon: Option<String>,
    pub run: RunSpec,
    pub commands: Vec<Command>,
    #[serde(default)]
    pub preferences: Vec<Preference>,
    #[serde(default)]
    pub capabilities: Vec<String>,
    #[serde(default = "default_idle")]
    pub idle_timeout_seconds: u64,
}

fn default_idle() -> u64 {
    300
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RunSpec {
    pub command: String,
    #[serde(default)]
    pub args: Vec<String>,
    #[serde(default)]
    pub env: BTreeMap<String, String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Command {
    pub id: String,
    pub title: String,
    #[serde(default)]
    pub subtitle: Option<String>,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default)]
    pub keywords: Vec<String>,
    #[serde(default)]
    pub icon: Option<String>,
    pub mode: CommandMode,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum CommandMode {
    View,
    NoView,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Preference {
    pub id: String,
    pub title: String,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(rename = "type")]
    pub kind: String,
    #[serde(default)]
    pub required: bool,
    #[serde(default)]
    pub secret: bool,
    #[serde(default)]
    pub default: Option<Value>,
    #[serde(default)]
    pub placeholder: Option<String>,
    #[serde(default)]
    pub options: Vec<Value>,
}

impl Preference {
    pub fn is_secret(&self) -> bool {
        self.secret || self.kind == "password"
    }
}

/// A manifest plus where it was loaded from.
#[derive(Debug, Clone)]
pub struct Extension {
    pub manifest: Manifest,
    pub dir: PathBuf,
    /// Loaded from a config dev path (reloaded on file change).
    pub dev: bool,
}

impl Extension {
    pub fn id(&self) -> &str {
        &self.manifest.id
    }
    pub fn has_capability(&self, cap: &str) -> bool {
        self.manifest.capabilities.iter().any(|c| c == cap)
    }
    pub fn command(&self, id: &str) -> Option<&Command> {
        self.manifest.commands.iter().find(|c| c.id == id)
    }
}

/// Load and fully validate the extension in `dir`.
pub fn load(dir: &Path, dev: bool) -> Result<Extension, Vec<String>> {
    let path = dir.join(MANIFEST_FILE);
    let text = std::fs::read_to_string(&path)
        .map_err(|e| vec![format!("cannot read {}: {e}", path.display())])?;
    let value: Value = serde_json::from_str(&text)
        .map_err(|e| vec![format!("{MANIFEST_FILE} is not valid JSON: {e}")])?;
    schema().validate("Manifest", &value)?;
    let manifest: Manifest =
        serde_json::from_value(value).map_err(|e| vec![format!("{MANIFEST_FILE}: {e}")])?;
    let errors = semantic_errors(&manifest, dir);
    if !errors.is_empty() {
        return Err(errors);
    }
    Ok(Extension {
        manifest,
        dir: dir.to_path_buf(),
        dev,
    })
}

fn semantic_errors(m: &Manifest, dir: &Path) -> Vec<String> {
    let mut errs = Vec::new();
    let mut seen = HashSet::new();
    for c in &m.commands {
        if !seen.insert(&c.id) {
            errs.push(format!("duplicate command id {:?}", c.id));
        }
        if let Some(icon) = &c.icon {
            check_icon(icon, dir, &mut errs);
        }
    }
    let mut seen = HashSet::new();
    for p in &m.preferences {
        if !seen.insert(&p.id) {
            errs.push(format!("duplicate preference id {:?}", p.id));
        }
        if p.kind == "dropdown" && p.options.is_empty() {
            errs.push(format!("preference {:?}: dropdown needs options", p.id));
        }
    }
    if let Some(icon) = &m.icon {
        check_icon(icon, dir, &mut errs);
    }
    if m.run.command.contains('/') {
        let p = dir.join(&m.run.command);
        if !p.exists() {
            errs.push(format!(
                "run.command {:?} not found in the extension folder",
                m.run.command
            ));
        }
    }
    errs
}

/// Icons that look like file names must exist inside the extension folder.
pub fn is_icon_file(icon: &str) -> bool {
    let l = icon.to_ascii_lowercase();
    [".png", ".svg", ".jpg", ".jpeg", ".gif", ".webp"]
        .iter()
        .any(|e| l.ends_with(e))
}

fn check_icon(icon: &str, dir: &Path, errs: &mut Vec<String>) {
    if is_icon_file(icon) {
        if icon.starts_with('/') || icon.contains("..") {
            errs.push(format!(
                "icon {icon:?} must be a relative path inside the extension folder"
            ));
        } else if !dir.join(icon).is_file() {
            errs.push(format!("icon file {icon:?} not found"));
        }
    }
}
