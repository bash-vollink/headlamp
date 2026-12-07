//! Images for file search, served over the `icon://` scheme:
//! - `icon://localhost/file/icon/<percent-encoded path>`: the Finder icon (64 px).
//! - `icon://localhost/file/thumb/<percent-encoded path>`: a Quick Look
//!   thumbnail (512 px), falling back to a large icon.
//!
//! Plain documents share one icon per extension; folders, packages and
//! images are rendered per path. Both caches are small and in memory.

use crate::providers::apps::icons::render_png;
use parking_lot::Mutex;
use percent_encoding::{NON_ALPHANUMERIC, percent_decode_str, utf8_percent_encode};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, OnceLock};
use std::time::SystemTime;

const ICON_PX: isize = 64;
const THUMB_PX: u32 = 512;
const THUMB_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(2);
/// No useful thumbnail, and Quick Look may mount, unpack or hang on these.
const NO_THUMB: &[&str] = &[
    "dmg",
    "iso",
    "img",
    "sparseimage",
    "sparsebundle",
    "pkg",
    "mpkg",
    "app",
    "zip",
    "gz",
    "tgz",
    "bz2",
    "xz",
    "7z",
    "rar",
    "tar",
    "photoslibrary",
    "musiclibrary",
    "o",
    "a",
    "dylib",
    "rlib",
];
const ICON_CACHE_MAX: usize = 1500;
const THUMB_CACHE_MAX: usize = 40;

fn enc(path: &str) -> String {
    utf8_percent_encode(path, NON_ALPHANUMERIC).to_string()
}

pub fn icon_url(path: &str) -> String {
    format!("icon://localhost/file/icon/{}", enc(path))
}

pub fn thumb_url(path: &str) -> String {
    format!("icon://localhost/file/thumb/{}", enc(path))
}

type Png = Arc<Vec<u8>>;

#[derive(Default)]
struct Caches {
    icons: HashMap<String, Png>,
    thumbs: HashMap<(PathBuf, u64), Png>,
}

fn caches() -> &'static Mutex<Caches> {
    static C: OnceLock<Mutex<Caches>> = OnceLock::new();
    C.get_or_init(Default::default)
}

/// Extensions whose icon is the file itself (or varies per file).
const PER_FILE: &[&str] = &[
    "app",
    "icns",
    "png",
    "jpg",
    "jpeg",
    "gif",
    "heic",
    "webp",
    "tiff",
    "tif",
    "bmp",
    "ico",
    "svg",
    "prefpane",
    "framework",
    "bundle",
    "workflow",
    "pkg",
    "dmg",
    "photoslibrary",
];

fn icon_key(path: &Path) -> String {
    let ext = path
        .extension()
        .map(|e| e.to_string_lossy().to_lowercase())
        .unwrap_or_default();
    let is_dir = path.is_dir();
    if is_dir || ext.is_empty() || PER_FILE.contains(&ext.as_str()) {
        format!("path:{}", path.display())
    } else {
        format!("ext:{ext}")
    }
}

/// `/file/<icon|thumb>/<enc path>` → PNG bytes.
pub fn handle(route: &str) -> Option<Vec<u8>> {
    let (which, rest) = route.split_once('/')?;
    let path = PathBuf::from(percent_decode_str(rest).decode_utf8_lossy().into_owned());
    if !path.is_absolute() || path.symlink_metadata().is_err() {
        return None;
    }
    match which {
        "icon" => icon(&path).map(|p| p.as_ref().clone()),
        "thumb" => thumb(&path).map(|p| p.as_ref().clone()),
        _ => None,
    }
}

fn icon(path: &Path) -> Option<Png> {
    let key = icon_key(path);
    if let Some(p) = caches().lock().icons.get(&key) {
        return Some(p.clone());
    }
    let png = Arc::new(render_png(path, ICON_PX)?);
    let mut c = caches().lock();
    if c.icons.len() >= ICON_CACHE_MAX {
        c.icons.clear();
    }
    c.icons.insert(key, png.clone());
    Some(png)
}

fn mtime(path: &Path) -> u64 {
    std::fs::metadata(path)
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| t.duration_since(SystemTime::UNIX_EPOCH).ok())
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

fn thumb(path: &Path) -> Option<Png> {
    let key = (path.to_path_buf(), mtime(path));
    if let Some(p) = caches().lock().thumbs.get(&key) {
        return Some(p.clone());
    }
    let ext = path
        .extension()
        .map(|e| e.to_string_lossy().to_lowercase())
        .unwrap_or_default();
    let png = if (path.is_dir() && ext.is_empty()) || NO_THUMB.contains(&ext.as_str()) {
        None
    } else {
        quick_look_thumbnail(path)
    };
    let png = Arc::new(match png {
        Some(p) => p,
        None => render_png(path, 256)?,
    });
    let mut c = caches().lock();
    if c.thumbs.len() >= THUMB_CACHE_MAX {
        c.thumbs.clear();
    }
    c.thumbs.insert(key, png.clone());
    Some(png)
}

/// Ask Quick Look for a thumbnail (`qlmanage -t`): handles PDFs, images,
/// video, Office documents, text… Takes ~0.2 s, so it only runs for the
/// selected row's preview.
fn quick_look_thumbnail(path: &Path) -> Option<Vec<u8>> {
    static N: AtomicU64 = AtomicU64::new(0);
    let dir = std::env::temp_dir().join(format!(
        "headlamp-ql-{}-{}",
        std::process::id(),
        N.fetch_add(1, Ordering::Relaxed)
    ));
    std::fs::create_dir_all(&dir).ok()?;
    let child = Command::new("/usr/bin/qlmanage")
        .args(["-t", "-s", &THUMB_PX.to_string(), "-o"])
        .arg(&dir)
        .arg(path)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn();
    let ok = child.ok().is_some_and(|mut c| {
        // Some generators hang (disk images, network files): give up quickly.
        let start = std::time::Instant::now();
        loop {
            match c.try_wait() {
                Ok(Some(s)) => break s.success(),
                Ok(None) if start.elapsed() < THUMB_TIMEOUT => {
                    std::thread::sleep(std::time::Duration::from_millis(20))
                }
                _ => {
                    let _ = c.kill();
                    let _ = c.wait();
                    log::debug!("files: thumbnail timed out");
                    break false;
                }
            }
        }
    });
    let png = ok.then_some(()).and_then(|_| {
        let name = path.file_name()?;
        let mut f = name.to_os_string();
        f.push(".png");
        std::fs::read(dir.join(f)).ok()
    });
    let _ = std::fs::remove_dir_all(&dir);
    png.filter(|p| !p.is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn documents_share_an_icon_per_extension() {
        assert_eq!(icon_key(Path::new("/x/a.PDF")), "ext:pdf");
        assert_eq!(icon_key(Path::new("/x/b.pdf")), "ext:pdf");
        assert!(icon_key(Path::new("/x/photo.jpg")).starts_with("path:"));
        assert!(icon_key(Path::new("/x/Makefile")).starts_with("path:"));
    }

    #[test]
    fn urls_round_trip() {
        let p = "/Users/me/My Files/ünï #1?.txt";
        let url = icon_url(p);
        let route = url.strip_prefix("icon://localhost/file/").unwrap();
        let (_, rest) = route.split_once('/').unwrap();
        assert_eq!(percent_decode_str(rest).decode_utf8_lossy(), p);
    }
}
