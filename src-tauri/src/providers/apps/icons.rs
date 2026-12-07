//! App icons: rendered once with NSWorkspace, cached in memory and on disk
//! (`~/Library/Caches/dev.headlamp.launcher/icons/`), served over `icon://`.
//!
//! URL shape: `icon://localhost/app/<percent-encoded bundle path>`.
//! The webview requests icons lazily as rows render; `prewarm` fills the cache
//! in the background after each scan so the first show is already warm.

use objc2::AnyThread;
use objc2::rc::autoreleasepool;
use objc2_app_kit::{
    NSBitmapImageFileType, NSBitmapImageRep, NSCompositingOperation, NSDeviceRGBColorSpace,
    NSGraphicsContext, NSWorkspace,
};
use objc2_foundation::{NSDictionary, NSPoint, NSRect, NSSize, NSString};
use parking_lot::{Mutex, RwLock};
use percent_encoding::{NON_ALPHANUMERIC, percent_decode_str, utf8_percent_encode};
use std::collections::HashMap;
use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};
use std::time::SystemTime;
use tauri::http::{Request, Response, StatusCode, header};

/// Rendered size in pixels (rows show icons at 32pt on a 2x display).
const ICON_PX: isize = 64;

pub fn icon_url(bundle: &Path) -> String {
    let enc = utf8_percent_encode(&bundle.to_string_lossy(), NON_ALPHANUMERIC).to_string();
    format!("icon://localhost/app/{enc}")
}

/// URI scheme handler for `icon://`. Runs on a Tauri worker thread.
pub fn handle_icon_request(req: &Request<Vec<u8>>) -> Response<Vec<u8>> {
    let path = req.uri().path();
    let png = path
        .strip_prefix("/app/")
        .map(|enc| PathBuf::from(percent_decode_str(enc).decode_utf8_lossy().into_owned()))
        .filter(|p| p.extension().is_some_and(|e| e == "app"))
        .and_then(|p| cache().get(&p));
    match png {
        Some(bytes) => Response::builder()
            .status(StatusCode::OK)
            .header(header::CONTENT_TYPE, "image/png")
            .header(header::CACHE_CONTROL, "max-age=3600")
            .header(header::ACCESS_CONTROL_ALLOW_ORIGIN, "*")
            .body(bytes.as_ref().clone())
            .unwrap(),
        None => Response::builder()
            .status(StatusCode::NOT_FOUND)
            .body(Vec::new())
            .unwrap(),
    }
}

/// Render any missing icons on a background thread.
pub fn prewarm(paths: Vec<PathBuf>) {
    let _ = std::thread::Builder::new()
        .name("icon-prewarm".into())
        .spawn(move || {
            let t = std::time::Instant::now();
            for p in &paths {
                cache().get(p);
            }
            log::info!("icons: {} warm in {:?}", paths.len(), t.elapsed());
        });
}

type Png = Arc<Vec<u8>>;

struct IconCache {
    dir: PathBuf,
    /// bundle path → (version key, PNG bytes)
    mem: RwLock<HashMap<PathBuf, (u64, Png)>>,
    /// AppKit drawing is serialized; it's cheap and avoids any shared-state surprises.
    render: Mutex<()>,
}

fn cache() -> &'static IconCache {
    static CACHE: OnceLock<IconCache> = OnceLock::new();
    CACHE.get_or_init(|| {
        let home = std::env::var_os("HOME")
            .map(PathBuf::from)
            .unwrap_or_default();
        let dir = home.join("Library/Caches/dev.headlamp.launcher/icons");
        let _ = std::fs::create_dir_all(&dir);
        IconCache {
            dir,
            mem: RwLock::new(HashMap::new()),
            render: Mutex::new(()),
        }
    })
}

impl IconCache {
    fn get(&self, bundle: &Path) -> Option<Arc<Vec<u8>>> {
        let key = version_key(bundle);
        if let Some((k, png)) = self.mem.read().get(bundle)
            && *k == key
        {
            return Some(png.clone());
        }
        let file = self.dir.join(format!("{key:016x}.png"));
        let png = match std::fs::read(&file) {
            Ok(bytes) if !bytes.is_empty() => bytes,
            _ => {
                let bytes = {
                    let _g = self.render.lock();
                    render_png(bundle, ICON_PX)?
                };
                let _ = std::fs::write(&file, &bytes);
                bytes
            }
        };
        let png = Arc::new(png);
        self.mem
            .write()
            .insert(bundle.to_path_buf(), (key, png.clone()));
        Some(png)
    }
}

/// Hash of (path, Info.plist mtime, size): changes when the app is updated.
fn version_key(bundle: &Path) -> u64 {
    let mtime = std::fs::metadata(bundle.join("Contents/Info.plist"))
        .or_else(|_| std::fs::metadata(bundle))
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| t.duration_since(SystemTime::UNIX_EPOCH).ok())
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let mut h = std::collections::hash_map::DefaultHasher::new();
    bundle.hash(&mut h);
    mtime.hash(&mut h);
    ICON_PX.hash(&mut h);
    h.finish()
}

/// Draw the Finder icon for `path` into a `px`×`px` bitmap and encode it as PNG.
pub(crate) fn render_png(path: &Path, px: isize) -> Option<Vec<u8>> {
    // Resolve symlinks (e.g. /Applications/Safari.app) so Finder's alias badge isn't drawn.
    let real = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    let path_str = real.to_str()?;
    autoreleasepool(|_| unsafe {
        let image = NSWorkspace::sharedWorkspace().iconForFile(&NSString::from_str(path_str));
        let rep = NSBitmapImageRep::initWithBitmapDataPlanes_pixelsWide_pixelsHigh_bitsPerSample_samplesPerPixel_hasAlpha_isPlanar_colorSpaceName_bytesPerRow_bitsPerPixel(
            NSBitmapImageRep::alloc(),
            std::ptr::null_mut(),
            px,
            px,
            8,
            4,
            true,
            false,
            NSDeviceRGBColorSpace,
            0,
            0,
        )?;
        let ctx = NSGraphicsContext::graphicsContextWithBitmapImageRep(&rep)?;
        NSGraphicsContext::saveGraphicsState_class();
        NSGraphicsContext::setCurrentContext(Some(&ctx));
        let side = px as f64;
        image.drawInRect_fromRect_operation_fraction(
            NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(side, side)),
            NSRect::ZERO,
            NSCompositingOperation::SourceOver,
            1.0,
        );
        ctx.flushGraphics();
        NSGraphicsContext::restoreGraphicsState_class();
        let data = rep
            .representationUsingType_properties(NSBitmapImageFileType::PNG, &NSDictionary::new())?;
        Some(data.to_vec())
    })
}
