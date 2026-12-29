//! Script icons. Emoji go to the UI as `text:…`; image files and https URLs are
//! served as `icon://localhost/script/<percent-encoded script path>`, so the
//! webview can only ask for the icon of a loaded script. Remote icons are
//! downloaded once and cached on disk.

use super::meta::{IMAGE_EXTS, Icon, Script};
use crate::config::expand_tilde;
use parking_lot::Mutex;
use percent_encoding::{NON_ALPHANUMERIC, utf8_percent_encode};
use std::collections::HashMap;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

const DEFAULT: &str = "text:📜";
const MAX_BYTES: u64 = 2 * 1024 * 1024;
/// Don't ask a server that failed again for this long.
const RETRY: Duration = Duration::from_secs(600);

pub fn url(s: &Script) -> String {
    let version = match &s.icon {
        None => return DEFAULT.into(),
        Some(Icon::Text(t)) => return format!("text:{t}"),
        Some(Icon::File(f)) => {
            let Some(file) = resolve(&s.path, f) else {
                return DEFAULT.into();
            };
            hash(&(&file, file.metadata().and_then(|m| m.modified()).ok()))
        }
        Some(Icon::Remote(u)) => hash(u),
    };
    // The version makes the webview fetch a changed icon again.
    format!(
        "icon://localhost/script/{}?v={version:x}",
        utf8_percent_encode(&s.path.to_string_lossy(), NON_ALPHANUMERIC)
    )
}

fn hash(v: &impl Hash) -> u64 {
    let mut h = DefaultHasher::new();
    v.hash(&mut h);
    h.finish()
}

/// Relative to the script; for a linked script, also to the real file.
fn resolve(script: &Path, icon: &str) -> Option<PathBuf> {
    let icon = expand_tilde(icon);
    let near = |p: &Path| p.parent().map(|d| d.join(&icon)).filter(|f| f.is_file());
    near(script).or_else(|| near(&std::fs::canonicalize(script).ok()?))
}

type Image = (Vec<u8>, &'static str);

pub struct Icons {
    cache: PathBuf,
    failed: Mutex<HashMap<String, Instant>>,
}

impl Icons {
    pub fn new(cache: PathBuf) -> Self {
        Self {
            cache,
            failed: Mutex::default(),
        }
    }

    pub fn bytes(&self, s: &Script) -> Option<Image> {
        match s.icon.as_ref()? {
            Icon::Text(_) => None,
            Icon::File(f) => {
                let file = resolve(&s.path, f)?;
                let ext = file.extension()?.to_str()?.to_ascii_lowercase();
                let mime = IMAGE_EXTS.iter().find(|(e, _)| *e == ext)?.1;
                if file.metadata().ok()?.len() > MAX_BYTES {
                    return None;
                }
                Some((std::fs::read(file).ok()?, mime))
            }
            Icon::Remote(u) => self.remote(u),
        }
    }

    fn remote(&self, url: &str) -> Option<Image> {
        let file = self.cache.join(format!("{:016x}", hash(&url)));
        if let Ok(b) = std::fs::read(&file) {
            let mime = sniff(&b)?;
            return Some((b, mime));
        }
        if self
            .failed
            .lock()
            .get(url)
            .is_some_and(|t| t.elapsed() < RETRY)
        {
            return None;
        }
        match download(url).and_then(|b| sniff(&b).map(|m| (b, m)).ok_or("not an image".into())) {
            Ok((b, mime)) => {
                let _ = std::fs::create_dir_all(&self.cache);
                let _ = std::fs::write(&file, &b);
                Some((b, mime))
            }
            Err(e) => {
                log::info!("scripts: icon download failed: {e}");
                self.failed.lock().insert(url.to_owned(), Instant::now());
                None
            }
        }
    }
}

fn download(url: &str) -> Result<Vec<u8>, String> {
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .https_only(true)
        .timeout_global(Some(Duration::from_secs(10)))
        .build()
        .into();
    agent
        .get(url)
        .call()
        .map_err(|e| e.to_string())?
        .body_mut()
        .with_config()
        .limit(MAX_BYTES)
        .read_to_vec()
        .map_err(|e| e.to_string())
}

/// Servers mislabel icons; trust the bytes.
fn sniff(b: &[u8]) -> Option<&'static str> {
    Some(match b {
        [0x89, b'P', b'N', b'G', ..] => "image/png",
        [0xff, 0xd8, 0xff, ..] => "image/jpeg",
        [b'G', b'I', b'F', b'8', ..] => "image/gif",
        [0, 0, 1, 0, ..] => "image/x-icon",
        [
            b'R',
            b'I',
            b'F',
            b'F',
            _,
            _,
            _,
            _,
            b'W',
            b'E',
            b'B',
            b'P',
            ..,
        ] => "image/webp",
        _ => {
            let head = String::from_utf8_lossy(&b[..b.len().min(1024)]).to_lowercase();
            if !head.contains("<svg") || head.contains("<html") {
                return None;
            }
            "image/svg+xml"
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sniffs_images_only() {
        assert_eq!(sniff(b"\x89PNG\r\n"), Some("image/png"));
        assert_eq!(sniff(b"<?xml?><svg xmlns=''>"), Some("image/svg+xml"));
        assert_eq!(sniff(b"<html><svg>"), None);
        assert_eq!(sniff(b""), None);
    }
}
