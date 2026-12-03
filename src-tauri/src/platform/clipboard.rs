//! NSPasteboard access. Concealed copies add `org.nspasteboard.ConcealedType`
//! (see nspasteboard.org), which clipboard managers, including Headlamp's
//! future clipboard history, must skip.

use objc2_app_kit::{NSPasteboard, NSPasteboardTypeString};
use objc2_foundation::NSString;
use std::time::Duration;

pub const CONCEALED_TYPE: &str = "org.nspasteboard.ConcealedType";

/// Put `text` on the general pasteboard. Returns the new change count.
pub fn copy(text: &str, concealed: bool) -> isize {
    unsafe {
        let pb = NSPasteboard::generalPasteboard();
        pb.clearContents();
        pb.setString_forType(&NSString::from_str(text), NSPasteboardTypeString);
        if concealed {
            pb.setString_forType(&NSString::from_str(""), &NSString::from_str(CONCEALED_TYPE));
        }
        pb.changeCount()
    }
}

pub fn change_count() -> isize {
    NSPasteboard::generalPasteboard().changeCount()
}

/// Copy, and clear the pasteboard after `clear_after` unless it changed meanwhile.
pub fn copy_with_expiry(text: &str, concealed: bool, clear_after: Option<Duration>) {
    let count = copy(text, concealed);
    if let Some(after) = clear_after.filter(|d| !d.is_zero()) {
        std::thread::spawn(move || {
            std::thread::sleep(after);
            if change_count() == count {
                NSPasteboard::generalPasteboard().clearContents();
                log::info!("clipboard: cleared expired copy");
            }
        });
    }
}
