//! What can be done with a found file, per platform. Everything here may run
//! on any thread. Error strings are user-facing.

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

fn run(cmd: &mut Command) -> Result<(), String> {
    let out = cmd
        .stdin(Stdio::null())
        .output()
        .map_err(|e| e.to_string())?;
    if out.status.success() {
        Ok(())
    } else {
        let err = String::from_utf8_lossy(&out.stderr);
        let line = err.lines().find(|l| !l.trim().is_empty()).unwrap_or("");
        Err(if line.is_empty() {
            format!("it exited with {}", out.status)
        } else {
            line.trim().to_owned()
        })
    }
}

fn exists(path: &Path) -> Result<(), String> {
    if path.symlink_metadata().is_ok() {
        Ok(())
    } else {
        Err("That file no longer exists".into())
    }
}

/// Open with the default app (folders open in the file manager).
pub fn open(path: &Path) -> Result<(), String> {
    exists(path)?;
    #[cfg(target_os = "macos")]
    return run(Command::new("/usr/bin/open").arg("--").arg(path));
    #[cfg(not(target_os = "macos"))]
    return run(Command::new("xdg-open").arg(path));
}

/// Open with a specific app (an `.app` bundle path on macOS).
pub fn open_with(path: &Path, app: &Path) -> Result<(), String> {
    exists(path)?;
    #[cfg(target_os = "macos")]
    return run(Command::new("/usr/bin/open")
        .arg("-a")
        .arg(app)
        .arg("--")
        .arg(path));
    #[cfg(not(target_os = "macos"))]
    return run(Command::new(app).arg(path));
}

/// Show the file selected in the file manager.
pub fn reveal(path: &Path) -> Result<(), String> {
    exists(path)?;
    #[cfg(target_os = "macos")]
    return run(Command::new("/usr/bin/open").arg("-R").arg("--").arg(path));
    #[cfg(not(target_os = "macos"))]
    return run(Command::new("xdg-open").arg(path.parent().unwrap_or(path)));
}

/// Quick Look preview window (macOS).
pub fn quick_look(path: &Path) -> Result<(), String> {
    exists(path)?;
    Command::new("/usr/bin/qlmanage")
        .arg("-p")
        .arg(path)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map(|_| ())
        .map_err(|e| e.to_string())
}

/// Move to the Trash (recoverable). Returns the path inside the Trash.
pub fn trash(path: &Path) -> Result<Option<PathBuf>, String> {
    exists(path)?;
    use objc2_foundation::{NSFileManager, NSString, NSURL};
    objc2::rc::autoreleasepool(|_| {
        let url = NSURL::fileURLWithPath(&NSString::from_str(&path.to_string_lossy()));
        let mut out: Option<objc2::rc::Retained<NSURL>> = None;
        NSFileManager::defaultManager()
            .trashItemAtURL_resultingItemURL_error(&url, Some(&mut out))
            .map_err(|e| e.localizedDescription().to_string())?;
        Ok(out
            .and_then(|u| u.path())
            .map(|p| PathBuf::from(p.to_string())))
    })
}

/// Apps that can open `path`: (app bundle path, is the default).
pub fn apps_for(path: &Path) -> Vec<(PathBuf, bool)> {
    use objc2_app_kit::NSWorkspace;
    use objc2_foundation::{NSString, NSURL};
    objc2::rc::autoreleasepool(|_| {
        let ws = NSWorkspace::sharedWorkspace();
        let url = NSURL::fileURLWithPath(&NSString::from_str(&path.to_string_lossy()));
        let to_path = |u: &NSURL| u.path().map(|p| PathBuf::from(p.to_string()));
        let default = ws
            .URLForApplicationToOpenURL(&url)
            .and_then(|u| to_path(&u));
        let mut out: Vec<(PathBuf, bool)> = Vec::new();
        if let Some(d) = &default {
            out.push((d.clone(), true));
        }
        for u in ws.URLsForApplicationsToOpenURL(&url).iter() {
            if let Some(p) = to_path(&u)
                && !out.iter().any(|(q, _)| *q == p)
            {
                out.push((p, false));
            }
        }
        // Default first, then by name.
        out[usize::from(default.is_some())..].sort_by_key(|(p, _)| app_name(p).to_lowercase());
        out
    })
}

pub fn app_name(app: &Path) -> String {
    app.file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_else(|| app.to_string_lossy().into_owned())
}

/// Put the file itself on the clipboard (paste into Finder, Mail, Slack...).
pub fn copy_file(path: &Path) -> Result<(), String> {
    exists(path)?;
    use crate::clipboard::capture::{self, Content, Kind};
    let p = path.to_string_lossy().into_owned();
    let files = [p.clone()];
    let ok = objc2::rc::autoreleasepool(|_| {
        capture::write(
            &objc2_app_kit::NSPasteboard::generalPasteboard(),
            &Content {
                kind: Kind::File,
                plain: &p,
                rich: None,
                files: &files,
                png: None,
            },
            false,
        )
    });
    if ok {
        Ok(())
    } else {
        Err("Couldn't write to the clipboard".into())
    }
}
