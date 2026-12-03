//! AI provider profiles: any OpenAI-compatible endpoint. Stored in
//! `ai-providers.json` in the config dir; API keys live in the Keychain
//! (service `dev.headlamp.launcher.ai`, account = profile id), never in the file.

use crate::platform::keychain;
use parking_lot::Mutex;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::PathBuf;

pub const KEY_SERVICE: &str = "dev.headlamp.launcher.ai";

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct Profile {
    pub id: String,
    pub name: String,
    pub base_url: String,
    pub default_model: String,
    /// Extra HTTP headers sent with every request.
    pub headers: BTreeMap<String, String>,
    pub system_prompt: String,
    /// None: the server's default.
    pub temperature: Option<f32>,
}

impl Default for Profile {
    fn default() -> Self {
        Self {
            id: String::new(),
            name: String::new(),
            base_url: String::new(),
            default_model: String::new(),
            headers: BTreeMap::new(),
            system_prompt:
                "You are a helpful assistant inside a macOS launcher. Be concise. Use Markdown."
                    .into(),
            temperature: None,
        }
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ProfilesFile {
    pub default_profile: Option<String>,
    pub profiles: Vec<Profile>,
}

pub struct Profiles {
    path: PathBuf,
    data: Mutex<ProfilesFile>,
}

impl Profiles {
    pub fn load(path: PathBuf) -> Self {
        let data = std::fs::read_to_string(&path)
            .ok()
            .and_then(|t| serde_json::from_str(&t).ok())
            .unwrap_or_default();
        Self {
            path,
            data: Mutex::new(data),
        }
    }

    fn save(&self, d: &ProfilesFile) -> Result<(), String> {
        if let Some(dir) = self.path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        let tmp = self.path.with_extension("json.tmp");
        std::fs::write(&tmp, serde_json::to_string_pretty(d).unwrap_or_default())
            .and_then(|_| std::fs::rename(&tmp, &self.path))
            .map_err(|e| format!("couldn't save AI providers: {e}"))
    }

    pub fn all(&self) -> Vec<Profile> {
        self.data.lock().profiles.clone()
    }

    pub fn get(&self, id: &str) -> Option<Profile> {
        self.data
            .lock()
            .profiles
            .iter()
            .find(|p| p.id == id)
            .cloned()
    }

    pub fn default_id(&self) -> Option<String> {
        let d = self.data.lock();
        d.default_profile
            .clone()
            .filter(|id| d.profiles.iter().any(|p| &p.id == id))
            .or_else(|| d.profiles.first().map(|p| p.id.clone()))
    }

    pub fn default_profile(&self) -> Option<Profile> {
        self.get(&self.default_id()?)
    }

    pub fn set_default(&self, id: &str) -> Result<(), String> {
        let mut d = self.data.lock();
        d.default_profile = Some(id.to_owned());
        self.save(&d)
    }

    /// Insert or replace (by id). A new profile gets an id from its name.
    pub fn upsert(&self, mut p: Profile) -> Result<Profile, String> {
        let mut d = self.data.lock();
        if p.id.is_empty() {
            let base: String = p
                .name
                .to_lowercase()
                .chars()
                .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
                .collect::<String>()
                .trim_matches('-')
                .to_owned();
            let base = if base.is_empty() {
                "provider".to_owned()
            } else {
                base
            };
            let mut id = base.clone();
            let mut n = 2;
            while d.profiles.iter().any(|x| x.id == id) {
                id = format!("{base}-{n}");
                n += 1;
            }
            p.id = id;
        }
        match d.profiles.iter_mut().find(|x| x.id == p.id) {
            Some(slot) => *slot = p.clone(),
            None => d.profiles.push(p.clone()),
        }
        if d.default_profile.is_none() {
            d.default_profile = Some(p.id.clone());
        }
        self.save(&d)?;
        Ok(p)
    }

    pub fn delete(&self, id: &str) -> Result<(), String> {
        let mut d = self.data.lock();
        d.profiles.retain(|p| p.id != id);
        if d.default_profile.as_deref() == Some(id) {
            d.default_profile = d.profiles.first().map(|p| p.id.clone());
        }
        self.save(&d)?;
        drop(d);
        keychain::delete(KEY_SERVICE, id)
    }

    pub fn api_key(&self, id: &str) -> Option<String> {
        keychain::get(KEY_SERVICE, id).ok().flatten()
    }

    pub fn set_api_key(&self, id: &str, key: &str) -> Result<(), String> {
        keychain::set(KEY_SERVICE, id, key)
    }
}

/// "Name: value" lines → headers. Blank lines are ignored.
pub fn parse_headers(text: &str) -> Result<BTreeMap<String, String>, String> {
    let mut out = BTreeMap::new();
    for line in text.lines().map(str::trim).filter(|l| !l.is_empty()) {
        let (k, v) = line
            .split_once(':')
            .ok_or_else(|| format!("header line {line:?} needs a colon (Name: value)"))?;
        let k = k.trim();
        if k.is_empty()
            || !k
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
        {
            return Err(format!("{k:?} isn't a valid header name"));
        }
        out.insert(k.to_owned(), v.trim().to_owned());
    }
    Ok(out)
}

pub fn format_headers(h: &BTreeMap<String, String>) -> String {
    h.iter()
        .map(|(k, v)| format!("{k}: {v}"))
        .collect::<Vec<_>>()
        .join("\n")
}

/// Normalize and sanity-check a base URL.
pub fn check_base_url(u: &str) -> Result<String, String> {
    let u = u.trim().trim_end_matches('/');
    if !(u.starts_with("https://") || u.starts_with("http://")) {
        return Err("The base URL must start with https:// (or http:// for a local server)".into());
    }
    if u.ends_with("/chat/completions") {
        return Err(
            "Use the base URL (ending in /v1 or similar), not the /chat/completions endpoint"
                .into(),
        );
    }
    Ok(u.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn headers_round_trip_and_validate() {
        let h = parse_headers("X-Title: Headlamp\n\nHTTP-Referer: https://x\n").unwrap();
        assert_eq!(h.len(), 2);
        assert_eq!(h["HTTP-Referer"], "https://x");
        assert_eq!(parse_headers(&format_headers(&h)).unwrap(), h);
        assert!(parse_headers("no colon").is_err());
        assert!(parse_headers("bad name: x").is_err());
    }

    #[test]
    fn base_url_checks() {
        assert_eq!(
            check_base_url(" https://nano-gpt.com/api/v1/ ").unwrap(),
            "https://nano-gpt.com/api/v1"
        );
        assert!(check_base_url("nano-gpt.com").is_err());
        assert!(check_base_url("https://x/v1/chat/completions").is_err());
    }

    #[test]
    fn upsert_assigns_ids_and_default() {
        let path = std::env::temp_dir().join(format!("headlamp-ai-{}.json", std::process::id()));
        let p = Profiles::load(path.clone());
        let a = p
            .upsert(Profile {
                name: "My Server".into(),
                ..Default::default()
            })
            .unwrap();
        let b = p
            .upsert(Profile {
                name: "My Server".into(),
                ..Default::default()
            })
            .unwrap();
        assert_eq!((a.id.as_str(), b.id.as_str()), ("my-server", "my-server-2"));
        assert_eq!(p.default_id().as_deref(), Some("my-server"));
        // Reloads from disk; no key in the file.
        let again = Profiles::load(path.clone());
        assert_eq!(again.all().len(), 2);
        assert!(
            !std::fs::read_to_string(&path)
                .unwrap()
                .to_lowercase()
                .contains("apikey")
        );
        let _ = std::fs::remove_file(path);
    }
}
