//! Start at login, through `SMAppService.mainApp` (macOS 13+).
//!
//! macOS owns this setting: the user can also change it in System Settings →
//! General → Login Items, so nothing is stored in config.json and the state is
//! always read back from the system. The registration belongs to the running
//! app bundle, so only a copy in an Applications folder may turn it on; a dev
//! build would otherwise register itself.

use objc2_service_management::{SMAppService, SMAppServiceStatus};
use serde::Serialize;
use std::path::{Path, PathBuf};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum State {
    On,
    Off,
    /// Registered, but switched off in System Settings → Login Items.
    NeedsApproval,
    /// This copy isn't an app in an Applications folder.
    Unavailable,
}

const UNAVAILABLE: &str = "Only a copy of Headlamp in the Applications folder can start at login.";

/// The `.app` the executable is in, if it's directly inside /Applications,
/// ~/Applications or a subfolder of them.
fn installed_bundle(exe: &Path, home: Option<&Path>) -> Option<PathBuf> {
    let macos = exe.parent()?;
    let contents = macos.parent()?;
    let app = contents.parent()?;
    let is_bundle = macos.file_name()? == "MacOS"
        && contents.file_name()? == "Contents"
        && app.extension()? == "app";
    let installed = app.starts_with("/Applications")
        || home.is_some_and(|h| app.starts_with(h.join("Applications")));
    (is_bundle && installed).then(|| app.to_owned())
}

fn bundle() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?.canonicalize().ok()?;
    let home = std::env::var_os("HOME").map(PathBuf::from);
    installed_bundle(&exe, home.as_deref())
}

pub fn state() -> State {
    if bundle().is_none() {
        return State::Unavailable;
    }
    // SAFETY: plain property reads on the shared service object; any thread.
    match unsafe { SMAppService::mainAppService().status() } {
        SMAppServiceStatus::Enabled => State::On,
        SMAppServiceStatus::RequiresApproval => State::NeedsApproval,
        _ => State::Off,
    }
}

/// Turn start at login on or off and return the state macOS then reports.
/// Talks to a system service, so call it off the main thread.
pub fn set(enabled: bool) -> Result<State, String> {
    let before = state();
    if before == State::Unavailable {
        return Err(UNAVAILABLE.into());
    }
    if (enabled && before == State::On) || (!enabled && before == State::Off) {
        return Ok(before);
    }
    // SAFETY: as above; both methods report failure through NSError.
    let result = unsafe {
        let service = SMAppService::mainAppService();
        if enabled {
            service.registerAndReturnError()
        } else {
            service.unregisterAndReturnError()
        }
    };
    let after = state();
    log::info!("login item: {before:?} → {after:?}");
    match result {
        Ok(()) => Ok(after),
        // The user switched it off in System Settings: macOS refuses to
        // register, and only they can allow it again.
        Err(_) if enabled && after == State::NeedsApproval => Ok(after),
        Err(e) => Err(format!(
            "macOS couldn't change the login item: {}",
            e.localizedDescription()
        )),
    }
}

/// Show System Settings → General → Login Items.
pub fn open_system_settings() {
    // SAFETY: no arguments, no preconditions.
    unsafe { SMAppService::openSystemSettingsLoginItems() }
}

/// `headlamp login-item [status|on|off]`: returns the exit code.
pub fn cli(args: &[String]) -> i32 {
    use std::io::Write;
    let result = match args.first().map(String::as_str) {
        None | Some("status") => Ok(state()),
        Some("on") => set(true),
        Some("off") => set(false),
        Some(_) => Err("usage: headlamp login-item [status|on|off]".into()),
    };
    match result {
        Ok(s) => {
            let text = match s {
                State::On => "on",
                State::Off => "off",
                State::NeedsApproval => "needs approval in System Settings → General → Login Items",
                State::Unavailable => UNAVAILABLE,
            };
            let _ = writeln!(std::io::stdout(), "Start at login: {text}");
            0
        }
        Err(e) => {
            let _ = writeln!(std::io::stderr(), "{e}");
            1
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_installed_bundles_qualify() {
        let home = Path::new("/Users/me");
        let check = |p: &str| installed_bundle(Path::new(p), Some(home));
        assert_eq!(
            check("/Applications/Headlamp.app/Contents/MacOS/headlamp"),
            Some("/Applications/Headlamp.app".into())
        );
        assert!(check("/Users/me/Applications/Headlamp.app/Contents/MacOS/headlamp").is_some());
        for p in [
            "/Users/me/Code/headlamp/src-tauri/target/debug/headlamp",
            "/Users/me/Code/headlamp/src-tauri/target/release/bundle/macos/Headlamp.app/Contents/MacOS/headlamp",
            "/Applications/headlamp",
            "/ApplicationsOld/Headlamp.app/Contents/MacOS/headlamp",
        ] {
            assert_eq!(check(p), None, "{p}");
        }
    }

    #[test]
    fn dev_and_test_builds_cannot_register() {
        assert_eq!(state(), State::Unavailable);
        assert!(set(true).is_err());
    }
}
