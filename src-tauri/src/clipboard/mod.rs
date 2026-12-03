//! Clipboard history: a watcher records pasteboard changes into SQLite, and a
//! built-in view (list with live search and a preview pane) pastes them back.
//!
//! Never logs clipboard content: only kinds, sizes and counts.

pub mod capture;
pub mod store;

use crate::config::ClipboardConfig;
use crate::extensions::gui::{GuiHost, NativeAction, NativeHandler, NativeUi};
use crate::platform::paste;
use crate::providers::{Item, Outcome, Provider, ProviderResult};
use capture::{Content, Kind, Read};
use objc2_app_kit::NSPasteboard;
use parking_lot::{Mutex, RwLock};
use serde_json::{Value, json};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Weak};
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use store::{Entry, Store};
use tauri::AppHandle;

const SOURCE: &str = "Clipboard History";
const LIST_LIMIT: usize = 300;

pub fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

pub struct ClipboardProvider {
    cfg: ClipboardConfig,
    store: Option<Arc<Store>>,
    gui: Arc<GuiHost>,
    paused: AtomicBool,
    catalog: RwLock<Arc<Vec<Item>>>,
    /// The open history view, refreshed when something new is copied.
    open_view: Mutex<Weak<HistoryView>>,
    me: Weak<ClipboardProvider>,
}

impl ClipboardProvider {
    pub fn new(cfg: ClipboardConfig, data_dir: &std::path::Path, gui: Arc<GuiHost>) -> Arc<Self> {
        let store = match Store::open(&data_dir.join("clipboard.sqlite")) {
            Ok(s) => Some(Arc::new(s)),
            Err(e) => {
                log::error!("clipboard: can't open history database: {e}");
                None
            }
        };
        let paused = store
            .as_ref()
            .and_then(|s| s.meta("paused"))
            .is_some_and(|v| v == "1");
        let p = Arc::new_cyclic(|me| Self {
            cfg,
            store,
            gui,
            paused: AtomicBool::new(paused),
            catalog: RwLock::new(Arc::new(Vec::new())),
            open_view: Mutex::new(Weak::new()),
            me: me.clone(),
        });
        p.rebuild_catalog();
        p
    }

    pub fn is_paused(&self) -> bool {
        self.paused.load(Ordering::Relaxed)
    }

    pub fn set_paused(&self, app: &AppHandle, paused: bool) {
        self.paused.store(paused, Ordering::Relaxed);
        if let Some(s) = &self.store {
            s.set_meta("paused", if paused { "1" } else { "0" });
        }
        log::info!("clipboard: {}", if paused { "paused" } else { "resumed" });
        self.rebuild_catalog();
        crate::tray::set_clipboard_paused(app, paused);
    }

    fn rebuild_catalog(&self) {
        let mut items = vec![Item {
            id: "history".into(),
            title: "Clipboard History".into(),
            subtitle: Some(if self.is_paused() {
                "Paused".into()
            } else {
                "Search and paste what you copied".into()
            }),
            keywords: vec![
                "clipboard".into(),
                "paste".into(),
                "copy".into(),
                "history".into(),
            ],
            icon: Some("text:📋".into()),
            kind: "Command",
        }];
        items.push(Item {
            id: "pause".into(),
            title: if self.is_paused() {
                "Resume Clipboard History".into()
            } else {
                "Pause Clipboard History".into()
            },
            subtitle: Some("Clipboard History".into()),
            keywords: vec!["clipboard".into(), "pause".into(), "resume".into()],
            icon: Some(
                if self.is_paused() {
                    "text:▶️"
                } else {
                    "text:⏸️"
                }
                .into(),
            ),
            kind: "Command",
        });
        items.push(Item {
            id: "clear".into(),
            title: "Clear Clipboard History".into(),
            subtitle: Some("Clipboard History · keeps pinned items".into()),
            keywords: vec!["clipboard".into(), "delete".into(), "clear".into()],
            icon: Some("text:🗑️".into()),
            kind: "Command",
        });
        *self.catalog.write() = Arc::new(items);
    }

    /// Thumbnail or full image for `icon://localhost/clip/<id>/<thumb|full>`.
    pub fn image(&self, id: i64, thumb: bool) -> Option<Vec<u8>> {
        self.store.as_ref()?.image(id, thumb)
    }

    /// Open the history view (main search item or hotkey).
    pub fn open(&self, query: &str) {
        let Some(me) = self.me.upgrade() else { return };
        let view = Arc::new(HistoryView {
            provider: me,
            query: Mutex::new(query.to_owned()),
            ui: Mutex::new(None),
        });
        let first = view.list_view();
        let ui = self.gui.start_native(SOURCE, SOURCE, view.clone(), first);
        *view.ui.lock() = Some(ui);
        *self.open_view.lock() = Arc::downgrade(&view);
    }

    fn open_clear_confirm(&self) {
        let Some(me) = self.me.upgrade() else { return };
        let view = Arc::new(HistoryView {
            provider: me,
            query: Mutex::new(String::new()),
            ui: Mutex::new(None),
        });
        let ui = self.gui.start_native(
            SOURCE,
            "Clear History",
            view.clone(),
            clear_confirm_view(self),
        );
        *view.ui.lock() = Some(ui);
    }

    fn start_watcher(self: &Arc<Self>) {
        let Some(store) = self.store.clone() else {
            return;
        };
        let me = Arc::downgrade(self);
        let poll = Duration::from_millis(self.cfg.poll_interval_ms.clamp(100, 5000));
        let max_image = self.cfg.max_image_mb.max(1) as usize * 1024 * 1024;
        let ignored = self.cfg.ignored_apps.clone();
        let (days, max) = (self.cfg.retention_days.max(1), self.cfg.max_entries.max(10));
        std::thread::Builder::new()
            .name("clipboard-watch".into())
            .spawn(move || {
                let pruned = store.prune(now(), days, max);
                log::info!("clipboard: {} entries ({pruned} pruned)", store.count());
                // Don't record whatever was on the clipboard before launch.
                let mut last = NSPasteboard::generalPasteboard().changeCount();
                let mut last_prune = now();
                loop {
                    std::thread::sleep(poll);
                    let Some(me) = me.upgrade() else { return };
                    let changed = objc2::rc::autoreleasepool(|_| {
                        let pb = NSPasteboard::generalPasteboard();
                        let cc = pb.changeCount();
                        if cc == last {
                            return false;
                        }
                        last = cc;
                        if me.is_paused() {
                            return false;
                        }
                        let types = capture::types(&pb);
                        let source = capture::frontmost_app();
                        if let Some(why) = capture::skip_reason(&types, &source, &ignored) {
                            log::debug!("clipboard: skipped ({why})");
                            return false;
                        }
                        match capture::read(&pb, &types, max_image) {
                            Read::Item(c) => {
                                match store.add(
                                    &c,
                                    source.name.as_deref(),
                                    source.bundle_id.as_deref(),
                                    now(),
                                ) {
                                    Ok((_, inserted)) => {
                                        log::debug!(
                                            "clipboard: {} {} ({} bytes)",
                                            if inserted { "recorded" } else { "bumped" },
                                            c.kind.as_str(),
                                            c.size()
                                        );
                                        true
                                    }
                                    Err(e) => {
                                        log::warn!("clipboard: store failed: {e}");
                                        false
                                    }
                                }
                            }
                            Read::TooLarge => {
                                log::debug!("clipboard: skipped (image too large)");
                                false
                            }
                            Read::Nothing => false,
                        }
                    });
                    if changed && let Some(v) = me.open_view.lock().upgrade() {
                        v.refresh();
                    }
                    if now() - last_prune > 3600 {
                        last_prune = now();
                        let n = store.prune(last_prune, days, max);
                        if n > 0 {
                            log::info!("clipboard: pruned {n} entries");
                        }
                    }
                }
            })
            .expect("spawn clipboard watcher");
    }
}

impl Provider for ClipboardProvider {
    fn id(&self) -> &'static str {
        "clip"
    }

    fn start(&self, _app: &AppHandle) {
        if !self.cfg.enabled {
            log::info!("clipboard: history disabled in config");
            return;
        }
        if let Some(me) = self.me.upgrade() {
            me.start_watcher();
        }
    }

    fn catalog(&self) -> Option<Arc<Vec<Item>>> {
        self.cfg.enabled.then(|| self.catalog.read().clone())
    }

    fn activate(&self, app: &AppHandle, item_id: &str) -> ProviderResult<Outcome> {
        if self.store.is_none() {
            return Err("Clipboard history database couldn't be opened; see the log".into());
        }
        match item_id {
            "history" => self.open(""),
            "clear" => self.open_clear_confirm(),
            "pause" => {
                let paused = !self.is_paused();
                self.set_paused(app, paused);
                self.gui.toast(
                    "success",
                    if paused {
                        "Clipboard history paused"
                    } else {
                        "Clipboard history resumed"
                    },
                    None,
                    SOURCE,
                );
            }
            other => return Err(format!("unknown clipboard item {other}")),
        }
        Ok(Outcome::KeepOpen)
    }
}

// ---------------------------------------------------------------- the view

struct HistoryView {
    provider: Arc<ClipboardProvider>,
    query: Mutex<String>,
    ui: Mutex<Option<NativeUi>>,
}

impl HistoryView {
    fn store(&self) -> &Store {
        self.provider.store.as_ref().expect("checked in activate")
    }

    fn ui(&self) -> Option<NativeUi> {
        self.ui.lock().clone()
    }

    /// Re-render the list if it's the top view.
    fn refresh(&self) {
        if let Some(ui) = self.ui()
            && ui.depth() == 1
            && ui.is_open()
        {
            ui.render(self.list_view());
        }
    }

    fn list_view(&self) -> Value {
        let q = self.query.lock().clone();
        let entries = self.store().search(&q, LIST_LIMIT);
        let now = now();
        let items: Vec<Value> = entries.iter().map(|e| list_item(e, now)).collect();
        let paused = self.provider.is_paused();
        json!({
            "type": "list",
            "id": "history",
            "title": "Clipboard History",
            "filtering": "extension",
            "isShowingDetail": true,
            "searchText": q,
            "searchBarPlaceholder": if paused { "Search clipboard history (paused)…" } else { "Search clipboard history…" },
            "items": items,
            "emptyView": {
                "title": if q.is_empty() { "Nothing copied yet" } else { "No matches" },
                "description": if paused { "Recording is paused. Resume it with ⌘⇧P." } else { "Copy some text, a link, a file or an image." },
                "icon": "📋",
            },
            "actions": [
                { "id": "toggle-pause", "title": if paused { "Resume Recording" } else { "Pause Recording" }, "shortcut": { "key": "p", "modifiers": ["cmd", "shift"] } },
                { "id": "clear", "title": "Clear History…", "style": "destructive", "shortcut": { "key": "backspace", "modifiers": ["cmd", "shift"] } },
            ],
        })
    }

    fn entry_id(a: &NativeAction) -> Result<i64, String> {
        a.item_id
            .as_deref()
            .and_then(|i| i.parse().ok())
            .ok_or_else(|| "no entry selected".into())
    }

    fn paste(&self, ui: &NativeUi, id: i64, plain_only: bool) -> Result<(), String> {
        if !paste::is_trusted() {
            ui.push(accessibility_view(id, plain_only));
            return Ok(());
        }
        let full = self.store().get(id).ok_or("that entry is gone")?;
        ui.close_panel();
        std::thread::sleep(Duration::from_millis(150));
        write_general(&full, plain_only);
        std::thread::sleep(Duration::from_millis(30));
        self.store().touch(id, now());
        if paste::cmd_v() {
            Ok(())
        } else {
            Err("couldn't post ⌘V".into())
        }
    }

    fn copy(&self, ui: &NativeUi, id: i64, plain_only: bool) -> Result<(), String> {
        let full = self.store().get(id).ok_or("that entry is gone")?;
        write_general(&full, plain_only);
        self.store().touch(id, now());
        ui.close_panel();
        Ok(())
    }
}

fn write_general(full: &store::Full, plain_only: bool) {
    let e = &full.entry;
    let content = Content {
        kind: e.kind,
        plain: &e.plain,
        rich: full.rich.as_ref().map(|(t, d)| (t.as_str(), d.as_slice())),
        files: &e.files,
        png: full.png.as_deref(),
    };
    objc2::rc::autoreleasepool(|_| {
        capture::write(&NSPasteboard::generalPasteboard(), &content, plain_only);
    });
}

impl NativeHandler for HistoryView {
    fn query(&self, ui: &NativeUi, query: &str) {
        *self.query.lock() = query.to_owned();
        if ui.depth() == 1 {
            ui.render(self.list_view());
        }
    }

    fn action(&self, ui: &NativeUi, a: &NativeAction) -> Result<(), String> {
        match a.action_id.as_str() {
            "paste" => self.paste(ui, Self::entry_id(a)?, false),
            "paste-plain" => self.paste(ui, Self::entry_id(a)?, true),
            "copy" => self.copy(ui, Self::entry_id(a)?, false),
            "copy-plain" => self.copy(ui, Self::entry_id(a)?, true),
            "pin" | "unpin" => {
                let id = Self::entry_id(a)?;
                self.store().set_pinned(id, a.action_id == "pin");
                ui.render(self.list_view());
                ui.toast(
                    "success",
                    if a.action_id == "pin" {
                        "Pinned"
                    } else {
                        "Unpinned"
                    },
                    None,
                );
                Ok(())
            }
            "delete" => {
                self.store().delete(Self::entry_id(a)?);
                ui.render(self.list_view());
                ui.toast("success", "Deleted", None);
                Ok(())
            }
            "toggle-pause" => {
                let paused = !self.provider.is_paused();
                self.provider.set_paused(ui.app(), paused);
                ui.render(self.list_view());
                ui.toast(
                    "success",
                    if paused {
                        "Recording paused"
                    } else {
                        "Recording resumed"
                    },
                    None,
                );
                Ok(())
            }
            "clear" => {
                ui.push(clear_confirm_view(&self.provider));
                Ok(())
            }
            "confirm-clear" => {
                let n = self.store().clear_unpinned();
                log::info!("clipboard: cleared {n} entries");
                if ui.depth() > 1 {
                    ui.pop();
                    ui.render(self.list_view());
                } else {
                    ui.end();
                }
                ui.toast(
                    "success",
                    format!("Cleared {n} entries"),
                    Some("Pinned items were kept".into()),
                );
                Ok(())
            }
            "cancel" => {
                if ui.depth() > 1 {
                    ui.pop()
                } else {
                    ui.end()
                }
                Ok(())
            }
            "open-ax" => {
                paste::request_trust();
                let _ = std::process::Command::new("/usr/bin/open")
                    .arg("x-apple.systempreferences:com.apple.preference.security?Privacy_Accessibility")
                    .spawn();
                Ok(())
            }
            "copy-instead" => {
                let (id, plain) = a
                    .view_id
                    .as_deref()
                    .and_then(|v| v.strip_prefix("ax:"))
                    .and_then(|v| v.split_once(':'))
                    .and_then(|(id, p)| Some((id.parse().ok()?, p == "1")))
                    .ok_or("no entry")?;
                self.copy(ui, id, plain)
            }
            "retry-paste" => {
                let (id, plain) = a
                    .view_id
                    .as_deref()
                    .and_then(|v| v.strip_prefix("ax:"))
                    .and_then(|v| v.split_once(':'))
                    .and_then(|(id, p)| Some((id.parse().ok()?, p == "1")))
                    .ok_or("no entry")?;
                if !paste::is_trusted() {
                    ui.toast(
                        "failure",
                        "Still no Accessibility permission",
                        Some("Enable Headlamp in System Settings, then try again".into()),
                    );
                    return Ok(());
                }
                ui.pop();
                self.paste(ui, id, plain)
            }
            other => Err(format!("unknown action {other}")),
        }
    }

    fn popped(&self, ui: &NativeUi, _view_id: Option<&str>) {
        if ui.depth() == 1 {
            ui.render(self.list_view());
        }
    }
}

fn clear_confirm_view(p: &ClipboardProvider) -> Value {
    let n = p.store.as_ref().map(|s| s.count()).unwrap_or(0);
    json!({
        "type": "detail",
        "id": "confirm-clear",
        "title": "Clear Clipboard History",
        "markdown": format!("## Clear clipboard history?\n\nThis deletes every **unpinned** entry ({n} stored in total). Pinned entries are kept. This can't be undone."),
        "actions": [
            { "id": "confirm-clear", "title": "Clear History", "style": "destructive" },
            { "id": "cancel", "title": "Cancel" },
        ],
    })
}

fn accessibility_view(id: i64, plain_only: bool) -> Value {
    json!({
        "type": "detail",
        "id": format!("ax:{id}:{}", if plain_only { 1 } else { 0 }),
        "title": "Allow Headlamp to Paste",
        "markdown": "## Headlamp needs Accessibility permission to paste\n\nTo paste into the app you were using, Headlamp sends ⌘V for you, which macOS only allows with Accessibility permission.\n\n1. Choose **Open Accessibility Settings** (↵).\n2. Turn on **Headlamp** in the list (add it with **+** from /Applications if it's missing).\n3. Come back and choose **Try Again** (⌘↵).\n\nOr use **Copy Instead** (⌘C) and paste yourself.",
        "actions": [
            { "id": "open-ax", "title": "Open Accessibility Settings" },
            { "id": "retry-paste", "title": "Try Again", "shortcut": { "key": "enter", "modifiers": ["cmd"] } },
            { "id": "copy-instead", "title": "Copy Instead", "shortcut": { "key": "c", "modifiers": ["cmd"] } },
        ],
    })
}

fn first_line(s: &str, max: usize) -> String {
    let line = s
        .lines()
        .map(str::trim)
        .find(|l| !l.is_empty())
        .unwrap_or("");
    let mut out: String = line.chars().take(max).collect();
    if line.chars().count() > max {
        out.push('…');
    }
    out
}

pub fn ago(now: i64, then: i64) -> String {
    let d = (now - then).max(0);
    match d {
        0..60 => "now".into(),
        60..3600 => format!("{}m", d / 60),
        3600..86400 => format!("{}h", d / 3600),
        _ => format!("{}d", d / 86400),
    }
}

/// A code fence longer than any backtick run in `s`.
fn fenced(s: &str) -> String {
    let mut longest = 0;
    let mut run = 0;
    for c in s.chars() {
        if c == '`' {
            run += 1;
            longest = longest.max(run);
        } else {
            run = 0;
        }
    }
    let fence = "`".repeat((longest + 1).max(3));
    format!("{fence}\n{s}\n{fence}")
}

fn list_item(e: &Entry, now: i64) -> Value {
    let (title, icon, kind_label) = match e.kind {
        Kind::Image => (
            format!("Image {}×{}", e.width.unwrap_or(0), e.height.unwrap_or(0)),
            format!("icon://localhost/clip/{}/thumb", e.id),
            "Image",
        ),
        Kind::File => {
            let names: Vec<&str> = e
                .files
                .iter()
                .map(|f| f.rsplit('/').next().unwrap_or(f))
                .collect();
            let t = if names.len() == 1 {
                names[0].to_owned()
            } else {
                format!("{} files: {}", names.len(), names.join(", "))
            };
            (
                first_line(&t, 80),
                "text:📄".into(),
                if e.files.len() == 1 { "File" } else { "Files" },
            )
        }
        Kind::Link => (first_line(&e.plain, 80), "text:🔗".into(), "Link"),
        Kind::Rich => (first_line(&e.plain, 80), "text:📝".into(), "Rich text"),
        Kind::Text => (first_line(&e.plain, 80), "text:📃".into(), "Text"),
    };
    let preview_text: String = e.plain.chars().take(4000).collect();
    let markdown = match e.kind {
        Kind::Image => format!("![image](icon://localhost/clip/{}/full)", e.id),
        Kind::File => e
            .files
            .iter()
            .map(|f| format!("- `{}`", f.replace('`', "'")))
            .collect::<Vec<_>>()
            .join("\n"),
        _ => fenced(&preview_text),
    };
    let mut metadata = vec![json!({ "label": "Type", "value": kind_label })];
    if let Some(src) = &e.source_name {
        metadata.push(json!({ "label": "Source", "value": src }));
    }
    metadata.push(json!({ "label": "Copied", "value": format!("{} ago", ago(now, e.last_used)).replace("now ago", "just now") }));
    if e.last_used - e.created > 60 {
        metadata.push(
            json!({ "label": "First copied", "value": format!("{} ago", ago(now, e.created)) }),
        );
    }
    match e.kind {
        Kind::Image => metadata.push(json!({ "label": "Size", "value": format!("{}×{} · {}", e.width.unwrap_or(0), e.height.unwrap_or(0), human_bytes(e.size)) })),
        Kind::Text | Kind::Rich | Kind::Link => metadata.push(json!({ "label": "Characters", "value": e.plain.chars().count().to_string() })),
        Kind::File => {}
    }
    let mut actions = vec![
        json!({ "id": "paste", "title": "Paste" }),
        json!({ "id": "copy", "title": "Copy to Clipboard", "shortcut": { "key": "c", "modifiers": ["cmd"] } }),
    ];
    if e.has_rich || e.kind == Kind::File {
        actions.push(json!({ "id": "paste-plain", "title": "Paste as Plain Text", "shortcut": { "key": "v", "modifiers": ["cmd", "shift"] } }));
    }
    actions.push(if e.pinned {
        json!({ "id": "unpin", "title": "Unpin", "shortcut": { "key": "p", "modifiers": ["cmd"] } })
    } else {
        json!({ "id": "pin", "title": "Pin", "shortcut": { "key": "p", "modifiers": ["cmd"] } })
    });
    actions.push(json!({ "id": "delete", "title": "Delete", "style": "destructive", "shortcut": { "key": "backspace", "modifiers": ["ctrl"] } }));
    let mut acc = Vec::new();
    if e.pinned {
        acc.push(json!({ "text": "📌", "tooltip": "Pinned" }));
    }
    acc.push(json!({ "text": ago(now, e.last_used) }));
    json!({
        "id": e.id.to_string(),
        "title": if title.is_empty() { "(whitespace)".to_owned() } else { title },
        "icon": icon,
        "section": if e.pinned { "Pinned" } else { "Recent" },
        "accessories": acc,
        "detail": { "markdown": markdown, "metadata": metadata },
        "actions": actions,
    })
}

fn human_bytes(n: i64) -> String {
    let n = n as f64;
    if n < 1024.0 {
        format!("{n} B")
    } else if n < 1024.0 * 1024.0 {
        format!("{:.0} KB", n / 1024.0)
    } else {
        format!("{:.1} MB", n / 1024.0 / 1024.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fences_outgrow_backticks_in_content() {
        assert!(fenced("plain").starts_with("```\n"));
        assert!(fenced("has ``` inside").starts_with("````\n"));
    }

    #[test]
    fn ago_is_compact() {
        assert_eq!(ago(100, 100), "now");
        assert_eq!(ago(4000, 100), "1h");
        assert_eq!(ago(200_000, 100), "2d");
    }

    #[test]
    fn list_items_validate_against_the_view_schema() {
        let s = Store::open_in_memory().unwrap();
        s.add(
            &capture::Captured::text("hello\nworld"),
            Some("Notes"),
            None,
            1,
        )
        .unwrap();
        s.add(
            &capture::Captured::text("https://example.com"),
            None,
            None,
            2,
        )
        .unwrap();
        let items: Vec<Value> = s.search("", 10).iter().map(|e| list_item(e, 10)).collect();
        let view = json!({ "type": "list", "isShowingDetail": true, "filtering": "extension", "items": items });
        crate::extensions::schema::schema()
            .validate("ListView", &view)
            .unwrap();
        assert_eq!(view["items"][1]["title"], "hello");
    }
}
