//! Apps started from Finder get a minimal PATH. Extensions need the user's
//! real one (Homebrew node, python3, bw...), so read it once from a login shell.

use std::sync::OnceLock;
use std::time::{Duration, Instant};

pub fn login_path() -> &'static str {
    static PATH: OnceLock<String> = OnceLock::new();
    PATH.get_or_init(|| {
        let t = Instant::now();
        let mut parts: Vec<String> = Vec::new();
        if let Some(p) = read_login_path() {
            parts.extend(p.split(':').map(str::to_owned));
        }
        if let Ok(p) = std::env::var("PATH") {
            parts.extend(p.split(':').map(str::to_owned));
        }
        for p in [
            "/opt/homebrew/bin",
            "/usr/local/bin",
            "/usr/bin",
            "/bin",
            "/usr/sbin",
            "/sbin",
        ] {
            parts.push(p.to_owned());
        }
        let mut seen = std::collections::HashSet::new();
        parts.retain(|p| !p.is_empty() && seen.insert(p.clone()));
        let path = parts.join(":");
        log::info!("shellenv: PATH resolved in {:?}", t.elapsed());
        path
    })
}

fn read_login_path() -> Option<String> {
    let shell = std::env::var("SHELL").unwrap_or_else(|_| "/bin/zsh".into());
    let mut child = std::process::Command::new(shell)
        .args(["-l", "-c", "printf '__HL__%s__HL__' \"$PATH\""])
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::null())
        .spawn()
        .ok()?;
    let deadline = Instant::now() + Duration::from_secs(3);
    loop {
        match child.try_wait() {
            Ok(Some(_)) => break,
            Ok(None) if Instant::now() < deadline => std::thread::sleep(Duration::from_millis(20)),
            _ => {
                let _ = child.kill();
                return None;
            }
        }
    }
    let out = child.wait_with_output().ok()?;
    let s = String::from_utf8_lossy(&out.stdout);
    let start = s.find("__HL__")? + 6;
    let end = s[start..].find("__HL__")? + start;
    Some(s[start..end].to_owned())
}

/// Find an executable by name on `path` (like `which`).
pub fn which(name: &str, path: &str) -> Option<std::path::PathBuf> {
    use std::os::unix::fs::PermissionsExt;
    path.split(':')
        .map(|d| std::path::Path::new(d).join(name))
        .find(|p| {
            p.metadata()
                .map(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
                .unwrap_or(false)
        })
}
