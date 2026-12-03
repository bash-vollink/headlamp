//! Accessibility (AXUIElement) access to the focused window of the frontmost
//! app. Needs Accessibility permission; check `platform::paste::is_trusted()`.

use super::geometry::Rect;
use core_foundation::base::{CFRelease, CFTypeRef, TCFType};
use core_foundation::string::{CFString, CFStringRef};
use std::ffi::c_void;

type AXUIElementRef = *const c_void;
type AXValueRef = *const c_void;
type AXError = i32;

const AX_OK: AXError = 0;
const AX_VALUE_CGPOINT: u32 = 1;
const AX_VALUE_CGSIZE: u32 = 2;

#[repr(C)]
#[derive(Default, Clone, Copy)]
struct CGPoint {
    x: f64,
    y: f64,
}
#[repr(C)]
#[derive(Default, Clone, Copy)]
struct CGSize {
    w: f64,
    h: f64,
}

#[link(name = "ApplicationServices", kind = "framework")]
unsafe extern "C" {
    fn AXUIElementCreateApplication(pid: i32) -> AXUIElementRef;
    fn AXUIElementCopyAttributeValue(
        el: AXUIElementRef,
        attr: CFStringRef,
        value: *mut CFTypeRef,
    ) -> AXError;
    fn AXUIElementSetAttributeValue(
        el: AXUIElementRef,
        attr: CFStringRef,
        value: CFTypeRef,
    ) -> AXError;
    fn AXValueCreate(kind: u32, value: *const c_void) -> AXValueRef;
    fn AXValueGetValue(value: AXValueRef, kind: u32, out: *mut c_void) -> bool;
}

/// An owned AXUIElement (released on drop).
pub struct Element(AXUIElementRef);

unsafe impl Send for Element {}

impl Drop for Element {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe { CFRelease(self.0) };
        }
    }
}

fn attr(el: AXUIElementRef, name: &str) -> Result<CFTypeRef, AXError> {
    let key = CFString::new(name);
    let mut out: CFTypeRef = std::ptr::null();
    let err = unsafe { AXUIElementCopyAttributeValue(el, key.as_concrete_TypeRef(), &mut out) };
    if err == AX_OK && !out.is_null() {
        Ok(out)
    } else {
        Err(err)
    }
}

impl Element {
    /// The focused window of the app with this pid.
    pub fn focused_window(pid: i32) -> Result<Element, String> {
        let app = Element(unsafe { AXUIElementCreateApplication(pid) });
        if app.0.is_null() {
            return Err("couldn't access the frontmost app".into());
        }
        attr(app.0, "AXFocusedWindow")
            .or_else(|_| attr(app.0, "AXMainWindow"))
            .map(Element)
            .map_err(|e| match e {
                -25211 => {
                    "Headlamp isn't allowed to control windows (Accessibility permission)".into()
                }
                _ => "the frontmost app has no window that can be moved".into(),
            })
    }

    pub fn title(&self) -> Option<String> {
        let v = attr(self.0, "AXTitle").ok()?;
        let s = unsafe { CFString::wrap_under_create_rule(v as CFStringRef) };
        Some(s.to_string())
    }

    pub fn frame(&self) -> Result<Rect, String> {
        let mut p = CGPoint::default();
        let mut s = CGSize::default();
        unsafe {
            let pos = attr(self.0, "AXPosition").map_err(|_| "can't read the window position")?;
            let ok = AXValueGetValue(pos, AX_VALUE_CGPOINT, &mut p as *mut _ as *mut c_void);
            CFRelease(pos);
            let size = attr(self.0, "AXSize").map_err(|_| "can't read the window size")?;
            let ok2 = AXValueGetValue(size, AX_VALUE_CGSIZE, &mut s as *mut _ as *mut c_void);
            CFRelease(size);
            if !(ok && ok2) {
                return Err("unexpected window geometry".into());
            }
        }
        Ok(Rect::new(p.x, p.y, s.w, s.h))
    }

    fn set(&self, name: &str, kind: u32, value: *const c_void) -> AXError {
        let key = CFString::new(name);
        unsafe {
            let v = AXValueCreate(kind, value);
            if v.is_null() {
                return -1;
            }
            let err = AXUIElementSetAttributeValue(self.0, key.as_concrete_TypeRef(), v);
            CFRelease(v);
            err
        }
    }

    /// Move and resize. Size is set before and after the move so windows that
    /// clamp to their current display end up right when crossing displays.
    pub fn set_frame(&self, r: Rect) -> Result<(), String> {
        let size = CGSize { w: r.w, h: r.h };
        let pos = CGPoint { x: r.x, y: r.y };
        self.set(
            "AXSize",
            AX_VALUE_CGSIZE,
            &size as *const _ as *const c_void,
        );
        let e = self.set(
            "AXPosition",
            AX_VALUE_CGPOINT,
            &pos as *const _ as *const c_void,
        );
        let e2 = self.set(
            "AXSize",
            AX_VALUE_CGSIZE,
            &size as *const _ as *const c_void,
        );
        if e == AX_OK || e2 == AX_OK {
            Ok(())
        } else {
            Err(format!("the window refused to move (AX error {e})"))
        }
    }
}
