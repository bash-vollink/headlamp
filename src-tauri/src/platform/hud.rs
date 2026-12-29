//! A small floating message near the bottom of the screen, for results that
//! arrive while the panel is closed. Ignores the mouse, never takes focus and
//! goes away by itself.

use objc2::rc::Retained;
use objc2::{MainThreadMarker, MainThreadOnly};
use objc2_app_kit::{
    NSBackingStoreType, NSColor, NSEvent, NSFont, NSLineBreakMode, NSPanel, NSScreen,
    NSStatusWindowLevel, NSTextAlignment, NSTextField, NSVisualEffectBlendingMode,
    NSVisualEffectMaterial, NSVisualEffectState, NSVisualEffectView, NSWindowCollectionBehavior,
    NSWindowStyleMask,
};
use objc2_foundation::{NSPoint, NSPointInRect, NSRect, NSSize, NSString};
use std::cell::{Cell, RefCell};
use std::time::Duration;
use tauri::AppHandle;

const HEIGHT: f64 = 40.0;
const PAD: f64 = 20.0;
const MAX_WIDTH: f64 = 620.0;
/// Distance from the bottom of the usable screen.
const BOTTOM: f64 = 90.0;

thread_local! {
    static CURRENT: RefCell<Option<Retained<NSPanel>>> = const { RefCell::new(None) };
    static GENERATION: Cell<u64> = const { Cell::new(0) };
}

/// Show `text`, replacing the previous message. Main thread only (no-op elsewhere).
pub fn show(app: &AppHandle, ok: bool, text: &str) {
    let Some(mtm) = MainThreadMarker::new() else {
        return;
    };
    let line = text.split_whitespace().collect::<Vec<_>>().join(" ");
    let mark = if ok { "✓" } else { "⚠️" };
    let panel = build(mtm, &format!("{mark}  {line}"));
    place(&panel, mtm);
    panel.orderFrontRegardless();
    close(Some(panel));

    let generation = GENERATION.get() + 1;
    GENERATION.set(generation);
    // Long messages stay longer, failures longest.
    let secs = 1.6 + line.chars().count() as f64 * 0.03 + if ok { 0.0 } else { 1.5 };
    let app = app.clone();
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_secs_f64(secs.min(8.0)));
        let _ = app.run_on_main_thread(move || {
            if GENERATION.get() == generation {
                close(None);
            }
        });
    });
}

/// Swap the visible message (None: just remove it).
fn close(new: Option<Retained<NSPanel>>) {
    if let Some(old) = CURRENT.replace(new) {
        old.orderOut(None);
    }
}

fn build(mtm: MainThreadMarker, text: &str) -> Retained<NSPanel> {
    let label = NSTextField::labelWithString(&NSString::from_str(text), mtm);
    label.setFont(Some(&NSFont::systemFontOfSize(14.0)));
    label.setTextColor(Some(&NSColor::labelColor()));
    label.setAlignment(NSTextAlignment::Center);
    label.setLineBreakMode(NSLineBreakMode::ByTruncatingTail);
    let fit = label.fittingSize();
    let width = (fit.width.ceil() + 2.0).min(MAX_WIDTH - 2.0 * PAD);
    let size = NSSize::new(width + 2.0 * PAD, HEIGHT);
    label.setFrame(NSRect::new(
        NSPoint::new(PAD, ((HEIGHT - fit.height) / 2.0).round()),
        NSSize::new(width, fit.height),
    ));

    let frame = NSRect::new(NSPoint::ZERO, size);
    let panel = NSPanel::initWithContentRect_styleMask_backing_defer(
        NSPanel::alloc(mtm),
        frame,
        NSWindowStyleMask::Borderless | NSWindowStyleMask::NonactivatingPanel,
        NSBackingStoreType::Buffered,
        false,
    );
    // Retained owns it; AppKit mustn't release it on close as well.
    unsafe { panel.setReleasedWhenClosed(false) };
    panel.setLevel(NSStatusWindowLevel);
    panel.setCollectionBehavior(
        NSWindowCollectionBehavior::CanJoinAllSpaces
            | NSWindowCollectionBehavior::FullScreenAuxiliary
            | NSWindowCollectionBehavior::Transient
            | NSWindowCollectionBehavior::IgnoresCycle,
    );
    panel.setIgnoresMouseEvents(true);
    panel.setHidesOnDeactivate(false);
    panel.setOpaque(false);
    panel.setBackgroundColor(Some(&NSColor::clearColor()));

    let back = NSVisualEffectView::initWithFrame(NSVisualEffectView::alloc(mtm), frame);
    back.setMaterial(NSVisualEffectMaterial::HUDWindow);
    back.setBlendingMode(NSVisualEffectBlendingMode::BehindWindow);
    back.setState(NSVisualEffectState::Active);
    back.setWantsLayer(true);
    if let Some(layer) = back.layer() {
        layer.setCornerRadius(HEIGHT / 2.0);
        layer.setMasksToBounds(true);
    }
    back.addSubview(&label);
    panel.setContentView(Some(&back));
    panel
}

/// Bottom center of the screen with the mouse.
fn place(panel: &NSPanel, mtm: MainThreadMarker) {
    let mouse = NSEvent::mouseLocation();
    let screen = NSScreen::screens(mtm)
        .iter()
        .find(|s| NSPointInRect(mouse, s.frame()))
        .or_else(|| NSScreen::mainScreen(mtm));
    let Some(screen) = screen else { return };
    let area = screen.visibleFrame();
    let size = panel.frame().size;
    panel.setFrameOrigin(NSPoint::new(
        (area.origin.x + (area.size.width - size.width) / 2.0).round(),
        area.origin.y + BOTTOM,
    ));
}
