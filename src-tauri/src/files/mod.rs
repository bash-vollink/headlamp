//! File search ("files" provider): a "Search Files" command with a live list,
//! a Quick Look preview pane and file actions (open, open with, show in
//! Finder, Quick Look, copy path/file/name, move to Trash), plus a
//! "Search Files for …" fallback row in the main search.
//!
//! Layout: `backend.rs` (platform-neutral request/hit types, scopes,
//! exclusions), `spotlight.rs` (macOS backend), `rank.rs` (ordering),
//! `os.rs` (file actions), `preview.rs` (icons and thumbnails over `icon://`).
//! A Linux port adds a backend and the `os.rs` branches; nothing else changes.

pub mod backend;
pub mod os;
pub mod preview;
pub mod rank;
#[cfg(target_os = "macos")]
pub mod spotlight;

use crate::config::FileSearchConfig;
use crate::extensions::gui::{GuiHost, NativeAction, NativeHandler, NativeUi};
use crate::providers::{Item, Outcome, Provider, ProviderResult};
use backend::{Backend, Filter, Find, Hit, Match, Request};
use parking_lot::{Mutex, RwLock};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Weak};
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use tauri::AppHandle;

const SOURCE: &str = "File Search";
/// Wait this long after a keystroke before searching.
const DEBOUNCE: Duration = Duration::from_millis(80);
/// Raw hits gathered before ranking.
const CAP: usize = 3000;
/// "Recent files" window for an empty query.
const RECENT_DAYS: u32 = 30;

fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

pub struct FilesProvider {
    cfg: RwLock<FileSearchConfig>,
    gui: Arc<GuiHost>,
    backend: Arc<dyn Backend>,
    catalog: Arc<Vec<Item>>,
    me: Weak<FilesProvider>,
}

impl FilesProvider {
    pub fn new(cfg: FileSearchConfig, gui: Arc<GuiHost>) -> Arc<Self> {
        let catalog = vec![Item {
            id: "search".into(),
            title: "Search Files".into(),
            subtitle: Some("Find files and folders with Spotlight".into()),
            keywords: [
                "files",
                "find",
                "spotlight",
                "documents",
                "folders",
                "finder",
            ]
            .map(String::from)
            .to_vec(),
            icon: Some("text:🔎".into()),
            kind: "Command",
        }];
        Arc::new_cyclic(|me| Self {
            cfg: RwLock::new(cfg),
            gui,
            backend: Arc::from(backend::platform()),
            catalog: Arc::new(catalog),
            me: me.clone(),
        })
    }

    /// Settings changed (applies to the next search).
    pub fn set_config(&self, cfg: FileSearchConfig) {
        *self.cfg.write() = cfg;
    }

    /// Open the search view, optionally with text already typed.
    pub fn open(&self, query: &str) {
        let Some(me) = self.me.upgrade() else { return };
        let view = Arc::new(SearchView {
            provider: me,
            query: Mutex::new(query.to_owned()),
            hits: Mutex::new(Vec::new()),
            generation: AtomicU64::new(0),
            ui: Mutex::new(None),
        });
        let first = view.list_view(query, &[], true);
        let ui = self.gui.start_native(SOURCE, SOURCE, view.clone(), first);
        *view.ui.lock() = Some(ui.clone());
        let q = query.to_owned();
        std::thread::spawn(move || view.search(&ui, 0, &q));
    }
}

impl Provider for FilesProvider {
    fn id(&self) -> &'static str {
        "files"
    }

    fn catalog(&self) -> Option<Arc<Vec<Item>>> {
        self.cfg.read().enabled.then(|| self.catalog.clone())
    }

    fn query(&self, query: &str) -> Vec<(Item, u32)> {
        let q = query.trim();
        let cfg = self.cfg.read();
        if q.is_empty() || !cfg.enabled || !cfg.fallback {
            return Vec::new();
        }
        vec![(
            Item {
                id: format!("search:{q}"),
                title: format!("Search Files for “{q}”"),
                subtitle: Some("File Search".into()),
                keywords: Vec::new(),
                icon: Some("text:🔎".into()),
                kind: "Fallback",
            },
            0,
        )]
    }

    fn record_frecency(&self, item_id: &str) -> bool {
        !item_id.starts_with("search:")
    }

    fn activate(&self, _app: &AppHandle, item_id: &str) -> ProviderResult<Outcome> {
        match item_id {
            "search" => self.open(""),
            other => match other.strip_prefix("search:") {
                Some(q) => self.open(q),
                None => return Err(format!("unknown file search item {other}")),
            },
        }
        Ok(Outcome::KeepOpen)
    }
}

// ---------------------------------------------------------------- the view

struct SearchView {
    provider: Arc<FilesProvider>,
    query: Mutex<String>,
    /// What the list shows now (actions look files up here).
    hits: Mutex<Vec<Hit>>,
    /// Bumped on every keystroke; a search whose generation is stale stops.
    generation: AtomicU64,
    ui: Mutex<Option<NativeUi>>,
}

impl SearchView {
    fn current(&self, generation: u64) -> bool {
        self.generation.load(Ordering::SeqCst) == generation
    }

    /// Run one search and render it, including the in-between tiers.
    fn search(&self, ui: &NativeUi, generation: u64, query: &str) {
        let cfg = self.provider.cfg.read().clone();
        let cancelled = || !self.current(generation) || !ui.is_open();
        let mut progress = |hits: &[Hit]| {
            if !cancelled() && ui.depth() == 1 {
                ui.render(self.list_view(query, hits, true));
            }
        };
        let result = gather(
            self.provider.backend.as_ref(),
            &cfg,
            query,
            &cancelled,
            &mut progress,
        );
        if cancelled() {
            return;
        }
        let (hits, error) = match result {
            Ok(h) => (h, None),
            Err((h, e)) => (h, Some(e)),
        };
        *self.hits.lock() = hits.clone();
        if ui.depth() == 1 {
            ui.render(self.list_view(query, &hits, false));
        }
        if let Some(e) = error {
            log::warn!("files: search failed: {e}");
            ui.toast("failure", "File search failed", Some(e));
        }
    }

    fn list_view(&self, query: &str, hits: &[Hit], loading: bool) -> Value {
        let now = now();
        let home = backend::home();
        let recent = query.trim().is_empty();
        let items: Vec<Value> = hits
            .iter()
            .map(|h| list_item(h, &home, now, recent))
            .collect();
        let scopes = self.provider.cfg.read().scopes.join(", ");
        json!({
            "type": "list",
            "id": "files",
            "title": SOURCE,
            "filtering": "extension",
            "isShowingDetail": true,
            "isLoading": loading,
            "searchText": query,
            "searchBarPlaceholder": "Search files by name…",
            "items": items,
            "emptyView": if loading {
                json!({ "title": "Searching…", "icon": "🔎" })
            } else if recent {
                json!({ "title": "Type to search files", "description": format!("Searching {scopes}. Change this in Settings → File Search."), "icon": "🔎" })
            } else {
                json!({ "title": "No files found", "description": format!("Searched {scopes}. Change this in Settings → File Search."), "icon": "🔎" })
            },
        })
    }

    fn path_of(a: &NativeAction) -> Result<PathBuf, String> {
        a.item_id
            .as_deref()
            .filter(|p| p.starts_with('/'))
            .map(PathBuf::from)
            .ok_or_else(|| "no file selected".into())
    }

    fn rerender(&self, ui: &NativeUi) {
        let q = self.query.lock().clone();
        let hits = self.hits.lock().clone();
        ui.render(self.list_view(&q, &hits, false));
    }
}

impl NativeHandler for SearchView {
    fn query(&self, ui: &NativeUi, query: &str) {
        *self.query.lock() = query.to_owned();
        let generation = self.generation.fetch_add(1, Ordering::SeqCst) + 1;
        std::thread::sleep(DEBOUNCE);
        if !self.current(generation) {
            return;
        }
        if ui.depth() == 1 {
            ui.set_loading(true);
        }
        self.search(ui, generation, query);
    }

    fn action(&self, ui: &NativeUi, a: &NativeAction) -> Result<(), String> {
        match a.action_id.as_str() {
            "open" => {
                os::open(&Self::path_of(a)?)?;
                ui.close_panel();
            }
            "reveal" => {
                os::reveal(&Self::path_of(a)?)?;
                ui.close_panel();
            }
            "quick-look" => {
                os::quick_look(&Self::path_of(a)?)?;
                ui.close_panel();
            }
            "open-with" => {
                let path = Self::path_of(a)?;
                ui.push(open_with_view(&path));
            }
            "open-in-app" => {
                let file = a
                    .view_id
                    .as_deref()
                    .and_then(|v| v.strip_prefix("open-with:"))
                    .map(PathBuf::from)
                    .ok_or("no file")?;
                let app = a.item_id.as_deref().map(PathBuf::from).ok_or("no app")?;
                os::open_with(&file, &app)?;
                ui.close_panel();
            }
            "copy-path" => {
                let p = Self::path_of(a)?;
                crate::platform::clipboard::copy(&p.to_string_lossy(), false);
                ui.close_panel();
            }
            "copy-name" => {
                let p = Self::path_of(a)?;
                let name = p.file_name().map(|n| n.to_string_lossy().into_owned());
                crate::platform::clipboard::copy(&name.unwrap_or_default(), false);
                ui.close_panel();
            }
            "copy-file" => {
                os::copy_file(&Self::path_of(a)?)?;
                ui.close_panel();
            }
            "trash" => {
                let p = Self::path_of(a)?;
                os::trash(&p)?;
                let s = p.to_string_lossy();
                self.hits.lock().retain(|h| h.path != s);
                self.rerender(ui);
                let name = p.file_name().map(|n| n.to_string_lossy().into_owned());
                ui.toast("success", "Moved to Trash", name);
            }
            other => return Err(format!("unknown action {other}")),
        }
        Ok(())
    }

    fn popped(&self, ui: &NativeUi, _view_id: Option<&str>) {
        if ui.depth() == 1 {
            self.rerender(ui);
        }
    }

    fn ended(&self) {
        // Stop any search still gathering.
        self.generation.fetch_add(1, Ordering::SeqCst);
    }
}

/// Find, filter and rank files for `query` (recent files when empty).
///
/// Spotlight returns matches unordered and we cap how many it gathers, so a
/// name that matches thousands of files is searched in tiers: exact names,
/// recently opened files, word-start matches, then anywhere-in-name matches.
/// `progress` gets the ranked list after each tier but the last. On error,
/// what was found so far comes back with the message.
pub fn gather(
    backend: &dyn Backend,
    cfg: &FileSearchConfig,
    query: &str,
    cancelled: &dyn Fn() -> bool,
    progress: &mut dyn FnMut(&[Hit]),
) -> Result<Vec<Hit>, (Vec<Hit>, String)> {
    let home = backend::home();
    let terms = rank::terms(query);
    let filter = Filter::new(&cfg.exclude, cfg.show_hidden, &home);
    let scopes: Vec<PathBuf> = cfg
        .scopes
        .iter()
        .filter(|s| !s.trim().is_empty())
        .map(|s| backend::expand(s, &home))
        .collect();
    let (dirs, loose) = backend::effective_scopes(&scopes, &filter);
    let max = cfg.max_results.clamp(10, 500);
    let t = now();
    let finish = |hits: Vec<Hit>| {
        let hits: Vec<Hit> = hits
            .into_iter()
            .filter(|h| !filter.excludes(Path::new(&h.path), &scopes))
            .collect();
        rank::rank(dedupe(hits), &terms, &home, t, max)
    };

    let tiers: Vec<(Find, usize)> = if terms.is_empty() {
        vec![(Find::Recent { days: RECENT_DAYS }, CAP)]
    } else {
        let name = |how, used| Find::Name {
            terms: terms.clone(),
            how,
            used_within_days: used,
        };
        vec![
            (name(Match::Exact, None), 300),
            (name(Match::WordPrefix, Some(365)), 1000),
            (name(Match::WordPrefix, None), CAP),
            (name(Match::Contains, None), CAP),
        ]
    };
    let mut all: Vec<Hit> = Vec::new();
    if !terms.is_empty() {
        all.extend(
            loose
                .iter()
                .filter(|p| {
                    p.file_name()
                        .is_some_and(|n| rank::name_matches(&n.to_string_lossy(), &terms))
                })
                .filter_map(|p| hit_from_fs(p)),
        );
    }
    let all_short = terms.iter().all(|t| t.chars().count() <= 2);
    let last = tiers.len() - 1;
    let mut prefix_capped = false;
    for (i, (find, cap)) in tiers.into_iter().enumerate() {
        let (is_contains, is_prefix) = match &find {
            Find::Name {
                how,
                used_within_days,
                ..
            } => (
                *how == Match::Contains,
                *how == Match::WordPrefix && used_within_days.is_none(),
            ),
            Find::Recent { .. } => (false, false),
        };
        // Word starts already filled the cap, or every term is short (and so
        // already matched at word starts): "contains" adds nothing useful.
        if is_contains && (prefix_capped || all_short) {
            continue;
        }
        let req = Request {
            find,
            scopes: dirs.clone(),
            cap,
        };
        let mut partial = |hits: Vec<Hit>| {
            let mut merged = all.clone();
            merged.extend(hits);
            progress(&finish(merged));
        };
        match backend.search(&req, cancelled, &mut partial) {
            Ok(hits) => {
                prefix_capped |= is_prefix && hits.len() >= cap;
                all.extend(hits);
            }
            Err(e) => return Err((finish(all), e)),
        }
        if cancelled() {
            return Ok(Vec::new());
        }
        if i != last {
            progress(&finish(all.clone()));
        }
    }
    Ok(finish(all))
}

fn dedupe(mut hits: Vec<Hit>) -> Vec<Hit> {
    let mut seen = std::collections::HashSet::new();
    hits.retain(|h| seen.insert(h.path.clone()));
    hits
}

/// A hit for a file we found by listing a folder ourselves.
fn hit_from_fs(p: &Path) -> Option<Hit> {
    let m = std::fs::metadata(p).ok()?;
    let secs = |t: std::io::Result<SystemTime>| {
        t.ok()
            .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
            .map(|d| d.as_secs() as i64)
    };
    let is_package = p.extension().is_some_and(|e| {
        let e = e.to_string_lossy().to_lowercase();
        [
            "app",
            "bundle",
            "framework",
            "pkg",
            "photoslibrary",
            "rtfd",
            "key",
            "pages",
            "numbers",
        ]
        .contains(&e.as_str())
    });
    Some(Hit {
        path: p.to_string_lossy().into_owned(),
        name: p.file_name()?.to_string_lossy().into_owned(),
        is_dir: m.is_dir() && !is_package,
        size: m.is_file().then_some(m.len()),
        modified: secs(m.modified()),
        ..Default::default()
    })
}

/// `/Users/me/Documents/x` → `~/Documents/x`.
fn tilde(path: &Path, home: &Path) -> String {
    match path.strip_prefix(home) {
        Ok(rest) if !home.as_os_str().is_empty() => {
            if rest.as_os_str().is_empty() {
                "~".into()
            } else {
                format!("~/{}", rest.display())
            }
        }
        _ => path.display().to_string(),
    }
}

fn human_bytes(n: u64) -> String {
    const UNITS: [&str; 5] = ["bytes", "KB", "MB", "GB", "TB"];
    if n < 1000 {
        return format!("{n} bytes");
    }
    let mut v = n as f64;
    let mut i = 0;
    while v >= 1000.0 && i < UNITS.len() - 1 {
        v /= 1000.0;
        i += 1;
    }
    if v < 10.0 {
        format!("{v:.1} {}", UNITS[i])
    } else {
        format!("{v:.0} {}", UNITS[i])
    }
}

/// Local date and time, e.g. "Dec 7, 2026 at 1:35 PM".
fn local_time(ts: i64) -> String {
    let t = ts as libc::time_t;
    let mut tm: libc::tm = unsafe { std::mem::zeroed() };
    if unsafe { libc::localtime_r(&t, &mut tm) }.is_null() {
        return String::new();
    }
    let mut buf = [0u8; 64];
    let fmt = c"%b %-d, %Y at %-I:%M %p";
    let n = unsafe { libc::strftime(buf.as_mut_ptr().cast(), buf.len(), fmt.as_ptr(), &tm) };
    String::from_utf8_lossy(&buf[..n]).into_owned()
}

fn list_item(h: &Hit, home: &Path, now: i64, recent: bool) -> Value {
    let path = Path::new(&h.path);
    let parent = path.parent().map(|p| tilde(p, home)).unwrap_or_default();
    let mut metadata = vec![];
    metadata.push(json!({ "label": "Kind", "value": h.kind.clone().unwrap_or_else(|| if h.is_dir { "Folder".into() } else { "File".into() }) }));
    if let Some(s) = h.size.filter(|_| !h.is_dir) {
        metadata.push(json!({ "label": "Size", "value": human_bytes(s) }));
    }
    metadata.push(json!({ "label": "Where", "value": parent }));
    if let Some(m) = h.modified {
        metadata.push(json!({ "label": "Modified", "value": local_time(m) }));
    }
    if let Some(u) = h.last_used {
        metadata.push(json!({ "label": "Last opened", "value": local_time(u) }));
    }
    let when = if recent {
        h.last_used.or(h.modified)
    } else {
        h.modified
    };
    let mut accessories = vec![];
    if let Some(w) = when {
        accessories.push(json!({
            "text": crate::clipboard::ago(now, w),
            "tooltip": if recent && h.last_used.is_some() { "Last opened" } else { "Modified" },
        }));
    }
    let md_path = h.path.replace('`', "'");
    let actions = vec![
        json!({ "id": "open", "title": if h.is_dir { "Open in Finder" } else { "Open" } }),
        json!({ "id": "reveal", "title": "Show in Finder", "shortcut": { "key": "enter", "modifiers": ["cmd"] } }),
        json!({ "id": "open-with", "title": "Open With…", "shortcut": { "key": "o", "modifiers": ["cmd"] } }),
        json!({ "id": "quick-look", "title": "Quick Look", "shortcut": { "key": "y", "modifiers": ["cmd"] } }),
        json!({ "id": "copy-path", "title": "Copy Path", "shortcut": { "key": "c", "modifiers": ["cmd", "shift"] } }),
        json!({ "id": "copy-file", "title": "Copy File", "shortcut": { "key": "f", "modifiers": ["cmd", "shift"] } }),
        json!({ "id": "copy-name", "title": "Copy Name", "shortcut": { "key": "n", "modifiers": ["cmd", "shift"] } }),
        json!({ "id": "trash", "title": "Move to Trash", "style": "destructive", "shortcut": { "key": "backspace", "modifiers": ["ctrl"] } }),
    ];
    json!({
        "id": h.path,
        "title": h.name,
        "subtitle": parent,
        "icon": preview::icon_url(&h.path),
        "section": if recent { "Recent Files" } else { "Files" },
        "accessories": accessories,
        "detail": {
            "markdown": format!("![preview]({})\n\n`{md_path}`", preview::thumb_url(&h.path)),
            "metadata": metadata,
        },
        "actions": actions,
    })
}

fn open_with_view(file: &Path) -> Value {
    let items: Vec<Value> = os::apps_for(file)
        .into_iter()
        .map(|(app, default)| {
            let mut item = json!({
                "id": app.to_string_lossy(),
                "title": os::app_name(&app),
                "icon": crate::providers::apps::icons::icon_url(&app),
                "actions": [{ "id": "open-in-app", "title": "Open" }],
            });
            if default {
                item["accessories"] = json!([{ "tag": "Default" }]);
            }
            item
        })
        .collect();
    let name = file
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    json!({
        "type": "list",
        "id": format!("open-with:{}", file.display()),
        "title": format!("Open “{name}” With"),
        "searchBarPlaceholder": "Search apps…",
        "items": items,
        "emptyView": { "title": "No apps can open this file", "icon": "🤷" },
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn list_items_validate_against_the_view_schema() {
        let home = PathBuf::from("/Users/me");
        let hits = [
            Hit {
                path: "/Users/me/Documents/Report `final`.pdf".into(),
                name: "Report `final`.pdf".into(),
                kind: Some("PDF document".into()),
                size: Some(123_456),
                modified: Some(1_700_000_000),
                last_used: Some(1_700_000_100),
                ..Default::default()
            },
            Hit {
                path: "/Users/me/Code".into(),
                name: "Code".into(),
                is_dir: true,
                ..Default::default()
            },
        ];
        let items: Vec<Value> = hits
            .iter()
            .map(|h| list_item(h, &home, 1_700_001_000, false))
            .collect();
        let view = json!({ "type": "list", "isShowingDetail": true, "filtering": "extension", "isLoading": false, "items": items });
        crate::extensions::schema::schema()
            .validate("ListView", &view)
            .unwrap();
        assert_eq!(view["items"][0]["subtitle"], "~/Documents");
        assert_eq!(view["items"][1]["actions"][0]["title"], "Open in Finder");
        let ow = open_with_view(Path::new("/Users/me/x.txt"));
        crate::extensions::schema::schema()
            .validate("ListView", &ow)
            .unwrap();
    }

    /// Real searches with the default settings:
    /// `cargo test files::tests::live -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn live() {
        let backend = backend::platform();
        let cfg = FileSearchConfig::default();
        let home = backend::home();
        for q in ["", "headlamp", "a", "readme", "agents md", "zzzqqqxx"] {
            let t = std::time::Instant::now();
            let mut tiers = 0;
            let hits = gather(backend.as_ref(), &cfg, q, &|| false, &mut |_| tiers += 1).unwrap();
            eprintln!(
                "{q:?}: {} results in {:?} ({tiers} updates)",
                hits.len(),
                t.elapsed()
            );
            for h in hits.iter().take(5) {
                eprintln!("   {}", tilde(Path::new(&h.path), &home));
            }
        }
    }

    #[test]
    fn formats_sizes_and_paths() {
        assert_eq!(human_bytes(999), "999 bytes");
        assert_eq!(human_bytes(1_500), "1.5 KB");
        assert_eq!(human_bytes(25_000_000), "25 MB");
        let home = Path::new("/Users/me");
        assert_eq!(tilde(Path::new("/Users/me"), home), "~");
        assert_eq!(tilde(Path::new("/Users/me/a/b"), home), "~/a/b");
        assert_eq!(tilde(Path::new("/Volumes/x"), home), "/Volumes/x");
        assert!(!local_time(1_700_000_000).is_empty());
    }
}
