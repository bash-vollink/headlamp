//! App version and build number.
//!
//! The version (semver) lives in package.json, src-tauri/Cargo.toml and
//! src-tauri/tauri.conf.json; `scripts/version.sh` bumps all three and a test
//! checks they agree. The build number (CFBundleVersion) is the git commit count,
//! set by scripts/build.sh through HEADLAMP_BUILD / HEADLAMP_COMMIT; builds made
//! another way (dev, cargo test) show "dev".

pub const VERSION: &str = env!("CARGO_PKG_VERSION");

pub fn build() -> Option<&'static str> {
    option_env!("HEADLAMP_BUILD").filter(|s| !s.is_empty())
}

pub fn commit() -> Option<&'static str> {
    option_env!("HEADLAMP_COMMIT").filter(|s| !s.is_empty())
}

/// "0.2.0 (57)" or "0.2.0 (dev)": the menu bar menu.
pub fn short() -> String {
    format!("{VERSION} ({})", build().unwrap_or("dev"))
}

/// "0.2.0 (build 57, abc1234)" or "0.2.0 (dev build)": Settings, `--version`.
pub fn long() -> String {
    match (build(), commit()) {
        (Some(b), Some(c)) => format!("{VERSION} (build {b}, {c})"),
        (Some(b), None) => format!("{VERSION} (build {b})"),
        _ => format!("{VERSION} (dev build)"),
    }
}

#[cfg(test)]
mod tests {
    use super::VERSION;

    fn version_in(json: &str) -> String {
        let v: serde_json::Value = serde_json::from_str(json).unwrap();
        v["version"].as_str().unwrap().to_owned()
    }

    #[test]
    fn versions_agree() {
        assert_eq!(version_in(include_str!("../../package.json")), VERSION);
        assert_eq!(version_in(include_str!("../tauri.conf.json")), VERSION);
    }
}
