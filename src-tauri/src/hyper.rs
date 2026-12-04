//! Hyper Key: one key (Caps Lock by default) that acts as ⌃⌥⇧⌘ (or ⌃⌥⌘), so
//! any global hotkey can be "Hyper+letter" without clashing with app shortcuts.
//!
//! Two layers, as other hyper-key tools on macOS do it:
//! 1. `hidutil` maps the chosen key to F18 at the HID level (a user key mapping,
//!    merged with any others the user has; removed again when disabled or on quit).
//! 2. An event tap at the HID location swallows F18 and, while it is held, adds
//!    the hyper modifier flags to every key event, so the system, other apps and
//!    our own global hotkeys see ⌃⌥⇧⌘+key. A quick press alone can toggle Caps
//!    Lock or send Escape.
//!
//! The tap needs Accessibility permission (the same one paste uses). It runs on
//! its own thread with its own run loop. Never log key events.

use crate::config::HyperConfig;
use crate::platform::paste;
use core_foundation::base::TCFType;
use core_foundation::runloop::{CFRunLoop, kCFRunLoopCommonModes};
use core_graphics::event::{
    CGEvent, CGEventFlags, CGEventTap, CGEventTapLocation, CGEventTapOptions, CGEventTapPlacement,
    CGEventType, CallbackResult, EventField,
};
use core_graphics::event_source::{CGEventSource, CGEventSourceStateID};
use parking_lot::Mutex;
use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, AtomicPtr, AtomicU8, Ordering};
use std::time::{Duration, Instant};

/// Keys that can be the Hyper Key: (config id, label, HID usage on page 7).
pub const KEYS: &[(&str, &str, u64)] = &[
    ("caps_lock", "Caps Lock", 0x39),
    ("right_command", "Right Command", 0xE7),
    ("right_option", "Right Option", 0xE6),
    ("right_control", "Right Control", 0xE4),
    ("right_shift", "Right Shift", 0xE5),
];
pub const ALONE: &[(&str, &str)] = &[
    ("caps_lock", "Toggles Caps Lock"),
    ("escape", "Sends Escape"),
    ("none", "Does nothing"),
];

const PAGE: u64 = 0x7_0000_0000;
const F18_USAGE: u64 = 0x6D;
const F18_KEYCODE: i64 = 79;
const ESCAPE_KEYCODE: u16 = 53;
/// A press shorter than this with no other key counts as "alone".
const ALONE_WINDOW: Duration = Duration::from_millis(800);

static ENABLED: AtomicBool = AtomicBool::new(false);
static INCLUDE_SHIFT: AtomicBool = AtomicBool::new(true);
static ALONE_ACTION: AtomicU8 = AtomicU8::new(0);
static TAP_RUNNING: AtomicBool = AtomicBool::new(false);
static TAP_PORT: AtomicPtr<c_void> = AtomicPtr::new(std::ptr::null_mut());
static MACHINE: Mutex<Machine> = Mutex::new(Machine::new());
/// Last problem applying the setting, shown in Settings.
static PROBLEM: Mutex<Option<String>> = Mutex::new(None);

pub fn is_valid_key(id: &str) -> bool {
    KEYS.iter().any(|k| k.0 == id)
}
pub fn is_valid_alone(id: &str) -> bool {
    ALONE.iter().any(|a| a.0 == id)
}

/// Apply the configuration: install or remove the key mapping, start the tap.
/// Errors are also kept for `problem()`. Call off the main thread (runs hidutil).
pub fn apply(cfg: &HyperConfig) -> Result<(), String> {
    INCLUDE_SHIFT.store(cfg.include_shift, Ordering::SeqCst);
    ALONE_ACTION.store(
        match cfg.alone.as_str() {
            "escape" => 1,
            "none" => 2,
            _ => 0,
        },
        Ordering::SeqCst,
    );
    let result = (|| {
        if !cfg.enabled {
            ENABLED.store(false, Ordering::SeqCst);
            return remap(None);
        }
        let usage = KEYS
            .iter()
            .find(|k| k.0 == cfg.key)
            .map(|k| k.2)
            .ok_or_else(|| format!("unknown Hyper Key {:?}", cfg.key))?;
        // Tap first: without it, the remapped key would do nothing at all.
        ensure_tap()?;
        remap(Some(usage))?;
        *MACHINE.lock() = Machine::new();
        ENABLED.store(true, Ordering::SeqCst);
        log::info!("hyper key: on ({})", cfg.key);
        Ok(())
    })();
    if let Err(e) = &result {
        ENABLED.store(false, Ordering::SeqCst);
        log::warn!("hyper key: {e}");
    }
    *PROBLEM.lock() = result.as_ref().err().cloned();
    result
}

/// Remove our key mapping (on quit), so the key works normally without Headlamp.
pub fn shutdown() {
    if ENABLED.swap(false, Ordering::SeqCst) {
        let _ = remap(None);
    }
}

pub fn problem() -> Option<String> {
    PROBLEM.lock().clone()
}

pub fn is_active() -> bool {
    ENABLED.load(Ordering::SeqCst)
}

// ------------------------------------------------------------- key mapping

/// (src, dst) pairs from `hidutil property --get UserKeyMapping` output, e.g.
/// `( { HIDKeyboardModifierMappingDst = 30064771181; HIDKeyboardModifierMappingSrc = 30064771129; } )`.
pub fn parse_mappings(text: &str) -> Vec<(u64, u64)> {
    let mut out = Vec::new();
    let (mut src, mut dst) = (None, None);
    for raw in text.split(['{', '}', ';', '\n']) {
        let t = raw.trim();
        let num = |name: &str| {
            t.strip_prefix(name)
                .and_then(|r| r.trim().strip_prefix('='))
                .and_then(|v| v.trim().parse::<u64>().ok())
        };
        if let Some(v) = num("HIDKeyboardModifierMappingSrc") {
            src = Some(v);
        } else if let Some(v) = num("HIDKeyboardModifierMappingDst") {
            dst = Some(v);
        }
        if let (Some(s), Some(d)) = (src, dst) {
            out.push((s, d));
            (src, dst) = (None, None);
        }
    }
    out
}

/// The new mapping list: everything the user had, minus any Hyper Key mapping
/// (ours, from any candidate key) and anything else mapping our source key.
pub fn merged(existing: &[(u64, u64)], src: Option<u64>) -> Vec<(u64, u64)> {
    let ours = |s: u64, d: u64| d == PAGE | F18_USAGE && KEYS.iter().any(|k| PAGE | k.2 == s);
    let mut v: Vec<(u64, u64)> = existing
        .iter()
        .copied()
        .filter(|&(s, d)| !ours(s, d) && Some(s) != src.map(|u| PAGE | u))
        .collect();
    if let Some(u) = src {
        v.push((PAGE | u, PAGE | F18_USAGE));
    }
    v
}

fn hidutil(args: &[&str]) -> Result<String, String> {
    let out = std::process::Command::new("/usr/bin/hidutil")
        .args(args)
        .output()
        .map_err(|e| format!("couldn't run hidutil: {e}"))?;
    if !out.status.success() {
        return Err(format!(
            "hidutil failed: {}",
            String::from_utf8_lossy(&out.stderr).trim()
        ));
    }
    Ok(String::from_utf8_lossy(&out.stdout).into_owned())
}

fn remap(src: Option<u64>) -> Result<(), String> {
    let existing = parse_mappings(&hidutil(&["property", "--get", "UserKeyMapping"])?);
    let next = merged(&existing, src);
    if next == existing {
        return Ok(());
    }
    let items: Vec<String> = next
        .iter()
        .map(|(s, d)| {
            format!(
                r#"{{"HIDKeyboardModifierMappingSrc":{s},"HIDKeyboardModifierMappingDst":{d}}}"#
            )
        })
        .collect();
    let json = format!(r#"{{"UserKeyMapping":[{}]}}"#, items.join(","));
    hidutil(&["property", "--set", &json]).map(|_| ())
}

// ------------------------------------------------------------- state machine

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Down,
    Up,
    Flags,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verdict {
    Pass,
    Drop,
    /// Add the hyper modifiers to this event.
    AddFlags,
    /// The key was pressed and released alone: drop it and run the alone action.
    Alone,
}

pub struct Machine {
    held: bool,
    used: bool,
    down_at: Option<Instant>,
}

impl Machine {
    pub const fn new() -> Self {
        Self {
            held: false,
            used: false,
            down_at: None,
        }
    }

    /// `hyper` is true for the (remapped) hyper key's own down/up events.
    pub fn event(&mut self, kind: Kind, hyper: bool, now: Instant) -> Verdict {
        match (hyper, kind) {
            (true, Kind::Down) => {
                // Auto-repeat sends more downs: keep the first press time.
                if !self.held {
                    self.held = true;
                    self.used = false;
                    self.down_at = Some(now);
                }
                Verdict::Drop
            }
            (true, Kind::Up) => {
                let alone = self.held
                    && !self.used
                    && self
                        .down_at
                        .is_some_and(|t| now.duration_since(t) < ALONE_WINDOW);
                self.held = false;
                if alone { Verdict::Alone } else { Verdict::Drop }
            }
            _ if self.held => {
                if kind == Kind::Down {
                    self.used = true;
                }
                Verdict::AddFlags
            }
            _ => Verdict::Pass,
        }
    }
}

// ------------------------------------------------------------- event tap

fn hyper_flags() -> CGEventFlags {
    let mut f = CGEventFlags::CGEventFlagControl
        | CGEventFlags::CGEventFlagAlternate
        | CGEventFlags::CGEventFlagCommand;
    if INCLUDE_SHIFT.load(Ordering::Relaxed) {
        f |= CGEventFlags::CGEventFlagShift;
    }
    f
}

#[link(name = "CoreGraphics", kind = "framework")]
unsafe extern "C" {
    fn CGEventTapEnable(tap: *mut c_void, enable: bool);
}

fn on_event(etype: CGEventType, event: &CGEvent) -> CallbackResult {
    if matches!(
        etype,
        CGEventType::TapDisabledByTimeout | CGEventType::TapDisabledByUserInput
    ) {
        // macOS turns slow or interrupted taps off; turn ours back on.
        let port = TAP_PORT.load(Ordering::SeqCst);
        if !port.is_null() {
            unsafe { CGEventTapEnable(port, true) };
        }
        return CallbackResult::Keep;
    }
    if !ENABLED.load(Ordering::Relaxed) {
        return CallbackResult::Keep;
    }
    let kind = match etype {
        CGEventType::KeyDown => Kind::Down,
        CGEventType::KeyUp => Kind::Up,
        CGEventType::FlagsChanged => Kind::Flags,
        _ => return CallbackResult::Keep,
    };
    let code = event.get_integer_value_field(EventField::KEYBOARD_EVENT_KEYCODE);
    let hyper = kind != Kind::Flags && code == F18_KEYCODE;
    match MACHINE.lock().event(kind, hyper, Instant::now()) {
        Verdict::Pass => CallbackResult::Keep,
        Verdict::Drop => CallbackResult::Drop,
        Verdict::AddFlags => {
            event.set_flags(event.get_flags() | hyper_flags());
            CallbackResult::Keep
        }
        Verdict::Alone => {
            // Not from inside the tap callback: posting events here could stall input.
            std::thread::spawn(alone_action);
            CallbackResult::Drop
        }
    }
}

fn alone_action() {
    match ALONE_ACTION.load(Ordering::SeqCst) {
        0 => toggle_caps_lock(),
        1 => {
            let Ok(src) = CGEventSource::new(CGEventSourceStateID::HIDSystemState) else {
                return;
            };
            for down in [true, false] {
                if let Ok(e) = CGEvent::new_keyboard_event(src.clone(), ESCAPE_KEYCODE, down) {
                    e.post(CGEventTapLocation::HID);
                }
            }
        }
        _ => {}
    }
}

fn ensure_tap() -> Result<(), String> {
    if TAP_RUNNING.load(Ordering::SeqCst) {
        return Ok(());
    }
    if !paste::is_trusted() {
        return Err("Headlamp needs Accessibility permission for the Hyper Key \
             (System Settings → Privacy & Security → Accessibility)."
            .into());
    }
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::Builder::new()
        .name("hyper-tap".into())
        .spawn(move || {
            let tap = CGEventTap::new(
                CGEventTapLocation::HID,
                CGEventTapPlacement::HeadInsertEventTap,
                CGEventTapOptions::Default,
                vec![
                    CGEventType::KeyDown,
                    CGEventType::KeyUp,
                    CGEventType::FlagsChanged,
                ],
                |_proxy, etype, event| on_event(etype, event),
            );
            let Ok(tap) = tap else {
                let _ = tx.send(Err("macOS refused the keyboard event tap \
                     (check Accessibility permission for Headlamp)."
                    .to_string()));
                return;
            };
            let Ok(source) = tap.mach_port().create_runloop_source(0) else {
                let _ = tx.send(Err("couldn't attach the keyboard event tap".into()));
                return;
            };
            CFRunLoop::get_current().add_source(&source, unsafe { kCFRunLoopCommonModes });
            tap.enable();
            TAP_PORT.store(
                tap.mach_port().as_concrete_TypeRef() as *mut c_void,
                Ordering::SeqCst,
            );
            TAP_RUNNING.store(true, Ordering::SeqCst);
            let _ = tx.send(Ok(()));
            CFRunLoop::run_current();
            TAP_RUNNING.store(false, Ordering::SeqCst);
            drop(tap);
        })
        .map_err(|e| e.to_string())?;
    rx.recv_timeout(Duration::from_secs(3))
        .unwrap_or_else(|_| Err("the keyboard event tap didn't start".into()))
}

// ------------------------------------------------------------- caps lock

#[link(name = "IOKit", kind = "framework")]
unsafe extern "C" {
    fn IOServiceMatching(name: *const std::ffi::c_char) -> *mut c_void;
    fn IOServiceGetMatchingService(main_port: u32, matching: *mut c_void) -> u32;
    fn IOServiceOpen(service: u32, owning_task: u32, kind: u32, connect: *mut u32) -> i32;
    fn IOServiceClose(connect: u32) -> i32;
    fn IOObjectRelease(object: u32) -> i32;
    fn IOHIDGetModifierLockState(connect: u32, selector: i32, state: *mut bool) -> i32;
    fn IOHIDSetModifierLockState(connect: u32, selector: i32, state: bool) -> i32;
}

/// Flip the Caps Lock state (and its light), as the key itself would.
fn toggle_caps_lock() {
    const HID_PARAM_CONNECT: u32 = 1;
    const CAPS_LOCK_STATE: i32 = 1;
    unsafe {
        let matching = IOServiceMatching(c"IOHIDSystem".as_ptr());
        let service = IOServiceGetMatchingService(0, matching);
        if service == 0 {
            return;
        }
        let mut conn = 0u32;
        #[allow(deprecated)]
        let task = libc::mach_task_self();
        if IOServiceOpen(service, task, HID_PARAM_CONNECT, &mut conn) == 0 {
            let mut on = false;
            if IOHIDGetModifierLockState(conn, CAPS_LOCK_STATE, &mut on) == 0 {
                IOHIDSetModifierLockState(conn, CAPS_LOCK_STATE, !on);
            }
            IOServiceClose(conn);
        }
        IOObjectRelease(service);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_hidutil_output() {
        let text = "(\n        {\n        HIDKeyboardModifierMappingDst = 30064771181;\n        HIDKeyboardModifierMappingSrc = 30064771129;\n    },\n        {\n        HIDKeyboardModifierMappingSrc = 30064771300;\n        HIDKeyboardModifierMappingDst = 30064771296;\n    }\n)\n";
        assert_eq!(
            parse_mappings(text),
            vec![(0x700000039, 0x70000006D), (0x7000000E4, 0x7000000E0)]
        );
        assert!(parse_mappings("(null)\n").is_empty());
    }

    #[test]
    fn merges_mappings() {
        let other = (0x7000000E4, 0x7000000E0); // right ctrl → left ctrl, the user's own
        let caps_f18 = (PAGE | 0x39, PAGE | F18_USAGE);
        assert_eq!(merged(&[other], Some(0x39)), vec![other, caps_f18]);
        // Switching keys replaces ours, keeps theirs.
        assert_eq!(
            merged(&[other, caps_f18], Some(0xE7)),
            vec![other, (PAGE | 0xE7, PAGE | F18_USAGE)]
        );
        assert_eq!(merged(&[caps_f18, other], None), vec![other]);
        assert_eq!(merged(&[], None), vec![]);
    }

    #[test]
    fn state_machine() {
        let t0 = Instant::now();
        let ms = |n| t0 + Duration::from_millis(n);
        let mut m = Machine::new();
        assert_eq!(m.event(Kind::Down, false, t0), Verdict::Pass);
        // Hyper+K: hyper swallowed, K gets the flags, no alone action.
        assert_eq!(m.event(Kind::Down, true, ms(0)), Verdict::Drop);
        assert_eq!(m.event(Kind::Down, true, ms(30)), Verdict::Drop, "repeat");
        assert_eq!(m.event(Kind::Down, false, ms(50)), Verdict::AddFlags);
        assert_eq!(m.event(Kind::Up, false, ms(80)), Verdict::AddFlags);
        assert_eq!(m.event(Kind::Up, true, ms(100)), Verdict::Drop);
        assert_eq!(m.event(Kind::Down, false, ms(120)), Verdict::Pass);
        // Quick press alone.
        assert_eq!(m.event(Kind::Down, true, ms(200)), Verdict::Drop);
        assert_eq!(m.event(Kind::Up, true, ms(300)), Verdict::Alone);
        // Held a long time alone: nothing.
        assert_eq!(m.event(Kind::Down, true, ms(400)), Verdict::Drop);
        assert_eq!(m.event(Kind::Up, true, ms(2000)), Verdict::Drop);
        // A stray up (e.g. pressed before Headlamp started) does nothing.
        assert_eq!(m.event(Kind::Up, true, ms(2100)), Verdict::Drop);
    }
}
