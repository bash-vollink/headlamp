//! The app's `Host`: extension views shown in the panel, effects performed for
//! real (pasteboard, Keychain, `open`), preferences, and the Tauri commands the
//! UI uses while an extension view is open.
//!
//! One *session* at a time: the extension command currently shown in the
//! panel, with its view stack. Rust owns the stack; the UI renders the top view
//! from `ext:session` events and reports the user's input back.

use super::discovery::LoadError;
use super::host::{ClipboardRequest, Host, Problem, UiEvent};
use super::manifest::{CommandMode, Extension, is_icon_file};
use super::rpc::{RpcError, code};
use super::runtime::Runtime;
use crate::panel;
use crate::platform::{clipboard, keychain, paste};
use crate::providers::Item;
use parking_lot::{Mutex, RwLock};
use serde::Serialize;
use serde_json::{Map, Value, json};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, OnceLock};
use std::time::Duration;
use tauri::{AppHandle, Emitter, Manager};

const PREFS_SERVICE: &str = "dev.headlamp.launcher";
const SAVE_PREFS_ACTION: &str = "__headlamp_save_preferences";
pub const CONFIGURE_CMD: &str = "__configure";

#[derive(Clone)]
enum SessionKind {
    Command,
    /// Host-made preferences form; optionally run a command after saving.
    Configure {
        then_run: Option<String>,
    },
    /// Host-made detail view describing a manifest that failed to load.
    LoadError,
    /// A built-in feature (clipboard history, AI chat...) driving the views from Rust.
    Native(Arc<dyn NativeHandler>),
}

/// A built-in feature that shows views in the panel without a child process.
/// Calls arrive on worker threads; use the `NativeUi` handle to update views.
pub trait NativeHandler: Send + Sync + 'static {
    /// The user typed in a list with `filtering: "extension"`.
    fn query(&self, _ui: &NativeUi, _query: &str) {}
    /// The user ran an action (Enter, shortcut or ⌘K).
    fn action(&self, ui: &NativeUi, action: &NativeAction) -> Result<(), String>;
    /// The user popped a view with Esc (the stack is already popped).
    fn popped(&self, _ui: &NativeUi, _view_id: Option<&str>) {}
    /// The session ended (Esc at the root, panel hidden, or replaced).
    fn ended(&self) {}
}

#[derive(Debug, Clone)]
pub struct NativeAction {
    pub action_id: String,
    pub item_id: Option<String>,
    pub view_id: Option<String>,
    pub form_values: Map<String, Value>,
}

/// Handle a native feature uses to update its session. Calls after the session
/// ended are ignored.
#[derive(Clone)]
pub struct NativeUi {
    host: Arc<GuiHost>,
    sid: u64,
}

impl NativeUi {
    pub fn is_open(&self) -> bool {
        self.host.with_session(self.sid, |_| ()).is_some()
    }
    /// Replace the top view.
    pub fn render(&self, view: Value) {
        if self
            .host
            .with_session(self.sid, |s| {
                match s.stack.last_mut() {
                    Some(top) => *top = view,
                    None => s.stack.push(view),
                }
                s.loading = false;
                s.error = None;
            })
            .is_some()
        {
            self.host.emit_session();
        }
    }
    pub fn push(&self, view: Value) {
        if self
            .host
            .with_session(self.sid, |s| {
                s.stack.push(view);
                s.nav += 1;
                s.loading = false;
            })
            .is_some()
        {
            self.host.emit_session();
        }
    }
    pub fn pop(&self) {
        if self
            .host
            .with_session(self.sid, |s| {
                if s.stack.len() > 1 {
                    s.stack.pop();
                    s.nav += 1;
                }
            })
            .is_some()
        {
            self.host.emit_session();
        }
    }
    pub fn set_loading(&self, loading: bool) {
        if self
            .host
            .with_session(self.sid, |s| s.loading = loading)
            .is_some()
        {
            self.host.emit_session();
        }
    }
    /// Depth of the view stack (0 when the session is gone).
    pub fn depth(&self) -> usize {
        self.host
            .with_session(self.sid, |s| s.stack.len())
            .unwrap_or(0)
    }
    pub fn toast(&self, style: &str, title: impl Into<String>, message: Option<String>) {
        let source = self
            .host
            .with_session(self.sid, |s| s.ext_name.clone())
            .unwrap_or_default();
        self.host.toast(style, title, message, &source);
    }
    pub fn close_panel(&self) {
        panel::hide(&self.host.app);
    }
    /// End this session and go back to the main search.
    pub fn end(&self) {
        let ended = {
            let mut g = self.host.session.lock();
            if g.as_ref().is_some_and(|s| s.id == self.sid) {
                g.take()
            } else {
                None
            }
        };
        if let Some(s) = ended {
            if let SessionKind::Native(h) = s.kind {
                h.ended();
            }
            self.host.emit_session();
        }
    }
    pub fn app(&self) -> &AppHandle {
        &self.host.app
    }
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionError {
    title: String,
    message: String,
    log_path: Option<String>,
    can_retry: bool,
}

#[derive(Clone)]
struct Session {
    id: u64,
    ext_id: String,
    ext_name: String,
    command_id: String,
    command_title: String,
    kind: SessionKind,
    stack: Vec<Value>,
    /// Bumped on push/pop/restart so the UI knows to reset local view state.
    nav: u64,
    loading: bool,
    error: Option<SessionError>,
}

/// Payload of `ext:session` (null when no session).
#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct Snapshot<'a> {
    session_id: u64,
    extension_id: &'a str,
    extension_name: &'a str,
    command_title: &'a str,
    view: Option<&'a Value>,
    depth: usize,
    nav: u64,
    loading: bool,
    error: Option<&'a SessionError>,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct Toast {
    style: String,
    title: String,
    message: Option<String>,
    source: String,
}

pub struct GuiHost {
    app: AppHandle,
    runtime: OnceLock<Arc<Runtime>>,
    session: Mutex<Option<Session>>,
    next_session: AtomicU64,
    catalog: RwLock<Arc<Vec<Item>>>,
    load_errors: RwLock<Vec<LoadError>>,
    file_lock: Mutex<()>,
    config_dir: PathBuf,
    data_dir: PathBuf,
    /// User overrides of action shortcuts: "<source>#<action id>" → shortcut or null.
    action_overrides: RwLock<BTreeMap<String, Option<Value>>>,
    /// Actions seen in views (for the settings list), persisted to seen-actions.json.
    seen_actions: Mutex<BTreeMap<String, SeenAction>>,
}

/// An action shown in some view, offered for remapping in Settings.
#[derive(Debug, Clone, Serialize, serde::Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct SeenAction {
    /// Extension or feature name.
    pub source_name: String,
    pub title: String,
    /// The shortcut the extension/feature itself declares.
    pub default: Option<Value>,
}

impl GuiHost {
    pub fn new(app: &AppHandle) -> Arc<Self> {
        Arc::new(Self {
            app: app.clone(),
            runtime: OnceLock::new(),
            session: Mutex::new(None),
            next_session: AtomicU64::new(1),
            catalog: RwLock::new(Arc::new(Vec::new())),
            load_errors: RwLock::new(Vec::new()),
            file_lock: Mutex::new(()),
            config_dir: app.path().app_config_dir().unwrap_or_default(),
            data_dir: app.path().app_data_dir().unwrap_or_default(),
            action_overrides: RwLock::new(BTreeMap::new()),
            seen_actions: Mutex::new(load_seen(app)),
        })
    }

    // ---------- user-remapped action shortcuts ----------

    pub fn set_action_overrides(&self, map: BTreeMap<String, Option<Value>>) {
        *self.action_overrides.write() = map;
        self.emit_session();
    }

    pub fn seen_actions(&self) -> BTreeMap<String, SeenAction> {
        self.seen_actions.lock().clone()
    }

    /// Remember the actions of a view (for Settings) and return a copy with the
    /// user's shortcut overrides applied, or None if nothing changes.
    fn remap_actions(&self, source: &str, source_name: &str, view: &Value) -> Option<Value> {
        let mut found = Vec::new();
        collect_actions(view, &mut found);
        if !found.is_empty() {
            let mut seen = self.seen_actions.lock();
            let mut changed = false;
            for a in found {
                let Some(id) = a.get("id").and_then(Value::as_str) else {
                    continue;
                };
                let entry = SeenAction {
                    source_name: source_name.to_owned(),
                    title: a
                        .get("title")
                        .and_then(Value::as_str)
                        .unwrap_or(id)
                        .to_owned(),
                    default: a.get("shortcut").cloned(),
                };
                let key = format!("{source}#{id}");
                if seen.get(&key) != Some(&entry) {
                    seen.insert(key, entry);
                    changed = true;
                }
            }
            if changed {
                save_seen(&self.data_dir, &seen);
            }
        }
        let overrides = self.action_overrides.read();
        let prefix = format!("{source}#");
        if !overrides.keys().any(|k| k.starts_with(&prefix)) {
            return None;
        }
        let mut copy = view.clone();
        apply_overrides(&mut copy, &prefix, &overrides);
        Some(copy)
    }

    pub fn set_runtime(&self, rt: Arc<Runtime>) {
        let _ = self.runtime.set(rt);
    }

    pub fn runtime(&self) -> &Arc<Runtime> {
        self.runtime.get().expect("runtime set in extensions::init")
    }

    // ---------- catalog (main search items) ----------

    pub fn catalog(&self) -> Arc<Vec<Item>> {
        self.catalog.read().clone()
    }

    pub fn set_load_errors(&self, errs: Vec<LoadError>) {
        for e in &errs {
            log::warn!(
                "extension at {} failed to load: {}",
                e.dir.display(),
                e.errors.join("; ")
            );
        }
        *self.load_errors.write() = errs;
    }

    pub fn rebuild_catalog(&self) {
        let mut items = Vec::new();
        for ext in self.runtime().extensions() {
            let m = &ext.manifest;
            for c in &m.commands {
                let mut keywords = c.keywords.clone();
                keywords.push(m.name.clone());
                items.push(Item {
                    id: format!("{}/{}", m.id, c.id),
                    title: c.title.clone(),
                    subtitle: Some(match &c.subtitle {
                        Some(s) => format!("{} · {s}", m.name),
                        None => m.name.clone(),
                    }),
                    keywords,
                    icon: icon_url(&ext, c.icon.as_ref().or(m.icon.as_ref())),
                    kind: "Command",
                });
            }
            if !m.preferences.is_empty() {
                items.push(Item {
                    id: format!("{}/{CONFIGURE_CMD}", m.id),
                    title: format!("Configure {}", m.name),
                    subtitle: Some("Extension preferences".into()),
                    keywords: vec!["settings".into(), "preferences".into(), m.id.clone()],
                    icon: icon_url(&ext, m.icon.as_ref()),
                    kind: "Extension",
                });
            }
        }
        for (i, e) in self.load_errors.read().iter().enumerate() {
            let name = e
                .dir
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default();
            items.push(Item {
                id: format!("__error/{i}"),
                title: format!("{name}: extension failed to load"),
                subtitle: Some(e.dir.to_string_lossy().into_owned()),
                keywords: vec!["extension".into(), "error".into()],
                icon: Some("text:⚠️".into()),
                kind: "Error",
            });
        }
        *self.catalog.write() = Arc::new(items);
    }

    // ---------- sessions ----------

    fn emit_session(&self) {
        let guard = self.session.lock();
        let remapped = guard.as_ref().and_then(|s| {
            s.stack
                .last()
                .and_then(|v| self.remap_actions(&s.ext_id, &s.ext_name, v))
        });
        let payload = guard.as_ref().map(|s| Snapshot {
            session_id: s.id,
            extension_id: &s.ext_id,
            extension_name: &s.ext_name,
            command_title: &s.command_title,
            view: remapped.as_ref().or(s.stack.last()),
            depth: s.stack.len(),
            nav: s.nav,
            loading: s.loading,
            error: s.error.as_ref(),
        });
        let _ = self.app.emit_to(panel::LABEL, "ext:session", payload);
    }

    pub fn toast(
        &self,
        style: &str,
        title: impl Into<String>,
        message: Option<String>,
        source: &str,
    ) {
        let _ = self.app.emit_to(
            panel::LABEL,
            "ext:toast",
            Toast {
                style: style.into(),
                title: title.into(),
                message,
                source: source.into(),
            },
        );
    }

    fn with_session<R>(&self, id: u64, f: impl FnOnce(&mut Session) -> R) -> Option<R> {
        let mut g = self.session.lock();
        g.as_mut().filter(|s| s.id == id).map(f)
    }

    fn new_session(
        &self,
        ext: &Extension,
        command_id: &str,
        title: &str,
        kind: SessionKind,
    ) -> u64 {
        self.new_session_raw(ext.id(), &ext.manifest.name, command_id, title, kind)
    }

    /// Replace the current session, telling a native handler it ended and an
    /// extension that its command's views are gone (`view/closed`).
    fn set_session(&self, new: Option<Session>) {
        let old = std::mem::replace(&mut *self.session.lock(), new);
        match old.map(|s| (s.kind, s.ext_id)) {
            Some((SessionKind::Native(h), _)) => h.ended(),
            Some((SessionKind::Command, ext_id)) => {
                self.runtime().notify(&ext_id, "view/closed", json!({}))
            }
            _ => {}
        }
    }

    fn new_session_raw(
        &self,
        ext_id: &str,
        ext_name: &str,
        command_id: &str,
        title: &str,
        kind: SessionKind,
    ) -> u64 {
        let id = self.next_session.fetch_add(1, Ordering::SeqCst);
        self.set_session(Some(Session {
            id,
            ext_id: ext_id.to_owned(),
            ext_name: ext_name.to_owned(),
            command_id: command_id.to_owned(),
            command_title: title.to_owned(),
            kind,
            stack: Vec::new(),
            nav: id * 1000,
            loading: true,
            error: None,
        }));
        id
    }

    /// Open a built-in feature's view in the panel. `source` names the feature
    /// (shown in the footer); `first_view` is shown immediately.
    pub fn start_native(
        self: &Arc<Self>,
        source: &str,
        title: &str,
        handler: Arc<dyn NativeHandler>,
        first_view: Value,
    ) -> NativeUi {
        let sid = self.new_session_raw(
            &format!("builtin:{source}"),
            source,
            "",
            title,
            SessionKind::Native(handler),
        );
        self.with_session(sid, |s| {
            s.stack.push(first_view);
            s.loading = false;
        });
        self.emit_session();
        NativeUi {
            host: self.clone(),
            sid,
        }
    }

    /// Main-search activation of `<ext>/<command>` (or a load error item).
    pub fn activate(self: &Arc<Self>, item_id: &str) -> Result<(), String> {
        if let Some(i) = item_id.strip_prefix("__error/") {
            return self.show_load_error(i.parse().unwrap_or(0));
        }
        let (ext_id, cmd) = item_id.split_once('/').ok_or("malformed command id")?;
        let ext = self
            .runtime()
            .extension(ext_id)
            .ok_or_else(|| format!("extension {ext_id} is not loaded"))?;
        if cmd == CONFIGURE_CMD {
            // Extension preferences live in the Settings window.
            crate::settings::open_page(&self.app, Some(format!("ext:{}", ext.id())));
            return Ok(());
        }
        let command = ext
            .command(cmd)
            .ok_or_else(|| format!("{ext_id} has no command {cmd}"))?
            .clone();
        if !self.missing_required(&ext).is_empty() {
            self.show_configure(&ext, Some(cmd.to_owned()));
            return Ok(());
        }
        if command.mode == CommandMode::NoView {
            self.set_session(None);
            self.emit_session();
            self.toast(
                "loading",
                format!("Running {}…", command.title),
                None,
                &ext.manifest.name,
            );
            let me = self.clone();
            let (ext_id, cmd, name) =
                (ext_id.to_owned(), cmd.to_owned(), ext.manifest.name.clone());
            std::thread::spawn(move || {
                if let Err(e) = me.runtime().run_command(&ext_id, &cmd, None) {
                    me.toast(
                        "failure",
                        format!("{} failed", command.title),
                        Some(e.message),
                        &name,
                    );
                }
            });
            return Ok(());
        }
        let sid = self.new_session(&ext, cmd, &command.title, SessionKind::Command);
        self.emit_session();
        self.spawn_run(sid, ext_id.to_owned(), cmd.to_owned());
        Ok(())
    }

    fn spawn_run(self: &Arc<Self>, sid: u64, ext_id: String, cmd: String) {
        let me = self.clone();
        std::thread::spawn(move || {
            let res = me.runtime().run_command(&ext_id, &cmd, None);
            let log_path = me.log_file_for(&ext_id);
            me.with_session(sid, |s| match res {
                Err(e) => {
                    s.loading = false;
                    s.error = Some(SessionError {
                        title: format!("{} couldn't run {}", s.ext_name, s.command_title),
                        message: e.message,
                        log_path: Some(log_path.to_string_lossy().into_owned()),
                        can_retry: true,
                    });
                }
                Ok(_) => {
                    if !s.stack.is_empty() {
                        s.loading = false;
                    }
                }
            });
            me.emit_session();
        });
    }

    fn show_load_error(&self, i: usize) -> Result<(), String> {
        let e = self
            .load_errors
            .read()
            .get(i)
            .cloned()
            .ok_or("no such load error")?;
        let id = self.next_session.fetch_add(1, Ordering::SeqCst);
        let md = format!(
            "# Extension failed to load\n\n`{}`\n\n{}\n\nCheck it with:\n\n```\nheadlamp ext validate \"{}\"\n```",
            e.dir.display(),
            e.errors
                .iter()
                .map(|x| format!("- {x}"))
                .collect::<Vec<_>>()
                .join("\n"),
            e.dir.display()
        );
        self.set_session(Some(Session {
            id,
            ext_id: String::new(),
            ext_name: "Headlamp".into(),
            command_id: String::new(),
            command_title: "Extension error".into(),
            kind: SessionKind::LoadError,
            stack: vec![json!({"type": "detail", "markdown": md, "actions": []})],
            nav: id * 1000,
            loading: false,
            error: None,
        }));
        self.emit_session();
        Ok(())
    }

    // ---------- preferences ----------

    fn prefs_file(&self) -> PathBuf {
        self.config_dir.join("extension-preferences.json")
    }

    fn read_prefs_file(&self) -> Map<String, Value> {
        std::fs::read_to_string(self.prefs_file())
            .ok()
            .and_then(|t| serde_json::from_str(&t).ok())
            .unwrap_or_default()
    }

    fn stored_pref(
        &self,
        ext: &Extension,
        file: &Map<String, Value>,
        pref: &super::manifest::Preference,
    ) -> Option<Value> {
        if pref.is_secret() {
            keychain::get(PREFS_SERVICE, &format!("pref:{}:{}", ext.id(), pref.id))
                .ok()
                .flatten()
                .map(Value::String)
        } else {
            file.get(ext.id()).and_then(|m| m.get(&pref.id)).cloned()
        }
    }

    fn missing_required(&self, ext: &Extension) -> Vec<String> {
        let file = self.read_prefs_file();
        ext.manifest
            .preferences
            .iter()
            .filter(|p| p.required && p.default.is_none())
            .filter(|p| match self.stored_pref(ext, &file, p) {
                None => true,
                Some(Value::String(s)) => s.is_empty(),
                _ => false,
            })
            .map(|p| p.id.clone())
            .collect()
    }

    fn show_configure(&self, ext: &Extension, then_run: Option<String>) {
        let file = self.read_prefs_file();
        let fields: Vec<Value> = ext
            .manifest
            .preferences
            .iter()
            .map(|p| {
                let current = self.stored_pref(ext, &file, p).or_else(|| p.default.clone());
                let (ftype, value) = match p.kind.as_str() {
                    "checkbox" => ("checkbox", json!(current.and_then(|v| v.as_bool()).unwrap_or(false))),
                    "dropdown" => ("dropdown", json!(current.map(value_to_string).unwrap_or_default())),
                    "password" => ("password", json!("")),
                    _ if p.is_secret() => ("password", json!("")),
                    _ => ("text", json!(current.map(value_to_string).unwrap_or_default())),
                };
                let mut f = json!({ "id": p.id, "type": ftype, "title": p.title, "value": value, "required": p.required });
                if p.is_secret() && self.stored_pref(ext, &file, p).is_some() {
                    f["placeholder"] = json!("Saved. Leave empty to keep it.");
                } else if let Some(ph) = &p.placeholder {
                    f["placeholder"] = json!(ph);
                }
                if let Some(d) = &p.description {
                    f["info"] = json!(d);
                }
                if !p.options.is_empty() {
                    f["options"] = Value::Array(p.options.clone());
                }
                f
            })
            .collect();
        let description = if then_run.is_some() {
            format!(
                "{} needs a few settings before first use.",
                ext.manifest.name
            )
        } else {
            ext.manifest.description.clone()
        };
        let view = json!({
            "type": "form",
            "title": format!("Configure {}", ext.manifest.name),
            "description": description,
            "fields": fields,
            "actions": [{ "id": SAVE_PREFS_ACTION, "title": "Save Preferences" }],
        });
        let sid = self.new_session(
            ext,
            CONFIGURE_CMD,
            &format!("Configure {}", ext.manifest.name),
            SessionKind::Configure { then_run },
        );
        self.with_session(sid, |s| {
            s.stack.push(view);
            s.loading = false;
        });
        self.emit_session();
    }

    fn save_preferences(
        self: &Arc<Self>,
        ext: &Extension,
        values: &Map<String, Value>,
    ) -> Result<(), String> {
        let _g = self.file_lock.lock();
        let mut file = self.read_prefs_file();
        let entry = file.entry(ext.id().to_owned()).or_insert_with(|| json!({}));
        for p in &ext.manifest.preferences {
            let Some(v) = values.get(&p.id) else { continue };
            let v = match (p.kind.as_str(), v) {
                ("number", Value::String(s)) if !s.trim().is_empty() => {
                    json!(
                        s.trim()
                            .parse::<f64>()
                            .map_err(|_| format!("{} must be a number", p.title))?
                    )
                }
                _ => v.clone(),
            };
            if p.is_secret() {
                let s = v.as_str().unwrap_or_default();
                if !s.is_empty() {
                    keychain::set(PREFS_SERVICE, &format!("pref:{}:{}", ext.id(), p.id), s)?;
                }
            } else {
                entry[&p.id] = v;
            }
        }
        if let Some(dir) = self.prefs_file().parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        std::fs::write(
            self.prefs_file(),
            serde_json::to_string_pretty(&file).unwrap_or_default(),
        )
        .map_err(|e| e.to_string())?;
        drop(_g);
        let missing = self.missing_required(ext);
        if !missing.is_empty() {
            return Err(format!("Required: {}", missing.join(", ")));
        }
        // New preferences take effect on the next start.
        self.runtime().stop(ext.id());
        Ok(())
    }

    /// Every loaded extension with its preferences, for the Settings window.
    /// Secret values are never included, only whether one is saved.
    pub fn settings_extensions(&self) -> Value {
        let file = self.read_prefs_file();
        let mut exts: Vec<Value> = self
            .runtime()
            .extensions()
            .iter()
            .map(|ext| {
                let m = &ext.manifest;
                let prefs: Vec<Value> = m
                    .preferences
                    .iter()
                    .map(|p| {
                        let stored = self.stored_pref(ext, &file, p);
                        let secret = p.is_secret();
                        json!({
                            "id": p.id,
                            "title": p.title,
                            "description": p.description,
                            "type": p.kind,
                            "required": p.required,
                            "secret": secret,
                            "placeholder": p.placeholder,
                            "options": p.options,
                            "value": if secret { Value::Null } else { stored.clone().or_else(|| p.default.clone()).unwrap_or(Value::Null) },
                            "isSet": stored.as_ref().is_some_and(|v| !matches!(v, Value::String(s) if s.is_empty())),
                        })
                    })
                    .collect();
                let commands: Vec<Value> = m
                    .commands
                    .iter()
                    .map(|c| json!({ "id": format!("ext:{}/{}", m.id, c.id), "title": c.title, "subtitle": c.subtitle }))
                    .collect();
                json!({
                    "id": m.id,
                    "name": m.name,
                    "version": m.version,
                    "description": m.description,
                    "author": m.author,
                    "icon": icon_url(ext, m.icon.as_ref()),
                    "dir": ext.dir.to_string_lossy(),
                    "dev": ext.dev,
                    "linked": !ext.dev && super::discovery::installed_dir().join(&m.id).is_symlink(),
                    "source": if ext.dev { None } else { super::install::source_of(&ext.dir) }.map(|r| json!({
                        "url": r.source.url,
                        "gitRef": r.source.git_ref,
                        "folder": r.folder,
                        "commit": r.commit,
                        "installedAt": r.installed_at,
                    })),
                    "capabilities": m.capabilities,
                    "preferences": prefs,
                    "commands": commands,
                    "missing": self.missing_required(ext),
                })
            })
            .collect();
        exts.sort_by_key(|e| e["name"].as_str().unwrap_or_default().to_lowercase());
        let errors: Vec<Value> = self
            .load_errors
            .read()
            .iter()
            .map(|e| json!({ "dir": e.dir.to_string_lossy(), "errors": e.errors }))
            .collect();
        json!({ "extensions": exts, "loadErrors": errors })
    }

    /// Save preferences from the Settings window. Empty secret fields keep the
    /// saved value; ids in `clear` delete it.
    pub fn settings_save_prefs(
        self: &Arc<Self>,
        ext_id: &str,
        values: &Map<String, Value>,
        clear: &[String],
    ) -> Result<(), String> {
        let ext = self
            .runtime()
            .extension(ext_id)
            .ok_or_else(|| format!("extension {ext_id} is not loaded"))?;
        for id in clear {
            if ext
                .manifest
                .preferences
                .iter()
                .any(|p| &p.id == id && p.is_secret())
            {
                keychain::delete(PREFS_SERVICE, &format!("pref:{}:{id}", ext.id()))?;
            }
        }
        self.save_preferences(&ext, values)
    }

    fn log_file_for(&self, ext_id: &str) -> PathBuf {
        let home = std::env::var_os("HOME")
            .map(PathBuf::from)
            .unwrap_or_default();
        home.join("Library/Logs/Headlamp/extensions")
            .join(format!("{ext_id}.log"))
    }

    fn storage_path(&self, ext: &Extension) -> PathBuf {
        self.support_dir(ext).join("storage.json")
    }

    fn read_storage(&self, ext: &Extension) -> Map<String, Value> {
        std::fs::read_to_string(self.storage_path(ext))
            .ok()
            .and_then(|t| serde_json::from_str(&t).ok())
            .unwrap_or_default()
    }

    fn write_storage(&self, ext: &Extension, m: &Map<String, Value>) -> Result<(), RpcError> {
        let path = self.storage_path(ext);
        let _ = std::fs::create_dir_all(path.parent().unwrap());
        let tmp = path.with_extension("json.tmp");
        std::fs::write(&tmp, serde_json::to_string(m).unwrap_or_default())
            .and_then(|_| std::fs::rename(&tmp, &path))
            .map_err(|e| RpcError::new(code::INTERNAL, format!("storage write failed: {e}")))
    }

    /// Serve `icon://localhost/ext/<id>/<path>` from inside the extension folder.
    pub fn icon_bytes(&self, ext_id: &str, rel: &str) -> Option<(Vec<u8>, &'static str)> {
        let ext = self.runtime().extension(ext_id)?;
        let dir = std::fs::canonicalize(&ext.dir).ok()?;
        let file = std::fs::canonicalize(dir.join(rel)).ok()?;
        if !file.starts_with(&dir) {
            return None;
        }
        let mime = match file.extension()?.to_str()?.to_ascii_lowercase().as_str() {
            "png" => "image/png",
            "svg" => "image/svg+xml",
            "jpg" | "jpeg" => "image/jpeg",
            "gif" => "image/gif",
            "webp" => "image/webp",
            _ => return None,
        };
        Some((std::fs::read(file).ok()?, mime))
    }

    /// Called by the watcher after files of these extensions changed.
    pub fn on_extensions_changed(self: &Arc<Self>, changed: &[String]) {
        let rerun = {
            let g = self.session.lock();
            g.as_ref()
                .filter(|s| matches!(s.kind, SessionKind::Command) && changed.contains(&s.ext_id))
                .map(|s| (s.id, s.ext_id.clone(), s.command_id.clone()))
        };
        if let Some((sid, ext, cmd)) = rerun {
            log::info!("extension {ext}: reloaded, re-running {cmd}");
            self.with_session(sid, |s| {
                s.stack.clear();
                s.error = None;
                s.loading = true;
                s.nav += 1;
            });
            self.emit_session();
            self.toast("info", "Extension reloaded", None, &ext);
            self.spawn_run(sid, ext, cmd);
        }
    }
}

fn value_to_string(v: Value) -> String {
    match v {
        Value::String(s) => s,
        other => other.to_string(),
    }
}

pub fn icon_url(ext: &Extension, icon: Option<&String>) -> Option<String> {
    let icon = icon?;
    if is_icon_file(icon) {
        let enc = percent_encoding::utf8_percent_encode(icon, percent_encoding::NON_ALPHANUMERIC);
        Some(format!("icon://localhost/ext/{}/{enc}", ext.id()))
    } else {
        Some(format!("text:{icon}"))
    }
}

impl Host for GuiHost {
    fn ui(&self, ext: &Extension, event: UiEvent) {
        let active = {
            let g = self.session.lock();
            g.as_ref()
                .filter(|s| s.ext_id == ext.id() && matches!(s.kind, SessionKind::Command))
                .map(|s| s.id)
        };
        match event {
            UiEvent::Toast {
                style,
                title,
                message,
            } => self.toast(&style, title, message, &ext.manifest.name),
            UiEvent::ClosePanel => panel::hide(&self.app),
            UiEvent::Render(view) | UiEvent::Push(view) if active.is_none() => {
                log::debug!(
                    "extension {}: view update with no open session ignored ({})",
                    ext.id(),
                    view["type"]
                );
            }
            UiEvent::Render(view) => {
                self.with_session(active.unwrap(), |s| {
                    match s.stack.last_mut() {
                        Some(top) => *top = view,
                        None => s.stack.push(view),
                    }
                    s.loading = false;
                    s.error = None;
                });
                self.emit_session();
            }
            UiEvent::Push(view) => {
                self.with_session(active.unwrap(), |s| {
                    s.stack.push(view);
                    s.nav += 1;
                    s.loading = false;
                });
                self.emit_session();
            }
            UiEvent::Pop => {
                if let Some(id) = active {
                    self.with_session(id, |s| {
                        if s.stack.len() > 1 {
                            s.stack.pop();
                            s.nav += 1;
                        }
                    });
                    self.emit_session();
                }
            }
        }
    }

    fn clipboard(&self, _ext: &Extension, req: ClipboardRequest) -> Result<(), RpcError> {
        let clear = req.clear_after_ms.map(Duration::from_millis);
        if !req.paste {
            clipboard::copy_with_expiry(&req.text, req.concealed, clear);
            return Ok(());
        }
        // Paste: hide so the previous app is frontmost again, then Cmd+V.
        panel::hide(&self.app);
        std::thread::sleep(Duration::from_millis(150));
        clipboard::copy_with_expiry(&req.text, req.concealed, clear);
        if !paste::is_trusted() {
            paste::request_trust();
            return Err(RpcError::new(
                code::NOT_AVAILABLE,
                "Headlamp needs Accessibility permission to paste (System Settings → Privacy & Security → Accessibility). The text was copied instead.",
            ));
        }
        std::thread::sleep(Duration::from_millis(30));
        if paste::cmd_v() {
            Ok(())
        } else {
            Err(RpcError::new(code::INTERNAL, "couldn't post Cmd+V"))
        }
    }

    fn open(
        &self,
        _ext: &Extension,
        target: &str,
        application: Option<&str>,
        background: bool,
    ) -> Result<(), RpcError> {
        let looks_ok = target.starts_with('/')
            || target.split_once(':').is_some_and(|(s, _)| {
                !s.is_empty()
                    && s.chars()
                        .all(|c| c.is_ascii_alphanumeric() || "+-.".contains(c))
            });
        if !looks_ok {
            return Err(RpcError::new(
                code::INVALID_PARAMS,
                "target must be a URL with a scheme or an absolute path",
            ));
        }
        let mut cmd = std::process::Command::new("/usr/bin/open");
        if background {
            cmd.arg("-g");
        }
        if let Some(app) = application {
            cmd.arg("-a").arg(app);
        }
        cmd.arg(target)
            .spawn()
            .map(|_| ())
            .map_err(|e| RpcError::new(code::INTERNAL, e.to_string()))
    }

    fn storage_get(&self, ext: &Extension, key: &str) -> Result<Value, RpcError> {
        let _g = self.file_lock.lock();
        Ok(self
            .read_storage(ext)
            .get(key)
            .cloned()
            .unwrap_or(Value::Null))
    }

    fn storage_set(&self, ext: &Extension, key: &str, value: Value) -> Result<(), RpcError> {
        let _g = self.file_lock.lock();
        let mut m = self.read_storage(ext);
        m.insert(key.to_owned(), value);
        self.write_storage(ext, &m)
    }

    fn storage_delete(&self, ext: &Extension, key: &str) -> Result<(), RpcError> {
        let _g = self.file_lock.lock();
        let mut m = self.read_storage(ext);
        m.remove(key);
        self.write_storage(ext, &m)
    }

    fn secret_get(&self, ext: &Extension, key: &str) -> Result<Option<String>, RpcError> {
        keychain::get(&secret_service(ext), key).map_err(|e| RpcError::new(code::INTERNAL, e))
    }

    fn secret_set(&self, ext: &Extension, key: &str, value: &str) -> Result<(), RpcError> {
        keychain::set(&secret_service(ext), key, value)
            .map_err(|e| RpcError::new(code::INTERNAL, e))
    }

    fn secret_delete(&self, ext: &Extension, key: &str) -> Result<(), RpcError> {
        keychain::delete(&secret_service(ext), key).map_err(|e| RpcError::new(code::INTERNAL, e))
    }

    fn preferences(&self, ext: &Extension) -> Map<String, Value> {
        let file = self.read_prefs_file();
        let mut out = Map::new();
        for p in &ext.manifest.preferences {
            if let Some(v) = self
                .stored_pref(ext, &file, p)
                .or_else(|| p.default.clone())
            {
                out.insert(p.id.clone(), v);
            }
        }
        out
    }

    fn support_dir(&self, ext: &Extension) -> PathBuf {
        self.data_dir.join("extension-data").join(ext.id())
    }

    fn log_file(&self, ext: &Extension) -> Option<PathBuf> {
        Some(self.log_file_for(ext.id()))
    }

    fn on_problem(&self, ext: &Extension, problem: Problem) {
        let active = {
            let g = self.session.lock();
            g.as_ref()
                .filter(|s| s.ext_id == ext.id() && matches!(s.kind, SessionKind::Command))
                .map(|s| (s.id, s.stack.is_empty()))
        };
        let log_path = Some(self.log_file_for(ext.id()).to_string_lossy().into_owned());
        let name = &ext.manifest.name;
        match (problem, active) {
            (Problem::Exited(msg), Some((sid, _))) => {
                self.with_session(sid, |s| {
                    s.loading = false;
                    s.error = Some(SessionError {
                        title: format!("{name} stopped unexpectedly"),
                        message: msg,
                        log_path,
                        can_retry: true,
                    });
                });
                self.emit_session();
            }
            (Problem::InvalidMessage(msg), Some((sid, true))) => {
                self.with_session(sid, |s| {
                    s.loading = false;
                    s.error = Some(SessionError {
                        title: format!("{name} sent an invalid message"),
                        message: msg,
                        log_path,
                        can_retry: true,
                    });
                });
                self.emit_session();
            }
            (Problem::Exited(msg), None) => self.toast(
                "failure",
                format!("{name} stopped unexpectedly"),
                Some(msg),
                name,
            ),
            (Problem::InvalidMessage(msg), _) => self.toast(
                "failure",
                format!("{name} sent an invalid message"),
                Some(msg),
                name,
            ),
            (Problem::Capability(msg), _) => self.toast(
                "failure",
                format!("{name}: capability not declared"),
                Some(msg),
                name,
            ),
        }
    }

    fn is_busy(&self, ext_id: &str) -> bool {
        self.session
            .lock()
            .as_ref()
            .is_some_and(|s| s.ext_id == ext_id)
    }
}

fn secret_service(ext: &Extension) -> String {
    format!("dev.headlamp.launcher.ext.{}", ext.id())
}

// ---------- Tauri commands used by the UI ----------

fn gui(app: &AppHandle) -> Arc<GuiHost> {
    app.state::<crate::AppState>().extensions.clone()
}

/// The user typed in an extension list's search bar.
#[tauri::command]
pub fn ext_query(app: AppHandle, session_id: u64, query: String) {
    let g = gui(&app);
    let native = g.with_session(session_id, |s| match &s.kind {
        SessionKind::Native(h) => Some(h.clone()),
        _ => None,
    });
    if let Some(Some(h)) = native {
        let ui = NativeUi {
            host: g.clone(),
            sid: session_id,
        };
        std::thread::spawn(move || h.query(&ui, &query));
        return;
    }
    let target = g.with_session(session_id, |s| {
        let top = s.stack.last()?;
        (top.get("filtering").and_then(Value::as_str) == Some("extension"))
            .then(|| (s.ext_id.clone(), top.get("id").cloned()))
    });
    if let Some(Some((ext, view_id))) = target {
        let mut p = json!({ "query": query });
        if let Some(v) = view_id {
            p["viewId"] = v;
        }
        g.runtime().notify(&ext, "query/changed", p);
    }
}

/// Run an action. Resolves when the extension has answered (the UI shows a spinner meanwhile).
#[tauri::command]
pub async fn ext_action(
    app: AppHandle,
    session_id: u64,
    action_id: String,
    item_id: Option<String>,
    form_values: Option<Map<String, Value>>,
) -> Result<(), String> {
    let g = gui(&app);
    let Some((ext_id, kind, view_id)) = g.with_session(session_id, |s| {
        (
            s.ext_id.clone(),
            s.kind.clone(),
            s.stack.last().and_then(|v| v.get("id").cloned()),
        )
    }) else {
        return Err("this view is no longer open".into());
    };
    if let SessionKind::Native(h) = kind {
        let ui = NativeUi {
            host: g.clone(),
            sid: session_id,
        };
        let a = NativeAction {
            action_id,
            item_id,
            view_id: view_id.and_then(|v| v.as_str().map(str::to_owned)),
            form_values: form_values.unwrap_or_default(),
        };
        return tauri::async_runtime::spawn_blocking(move || h.action(&ui, &a))
            .await
            .map_err(|e| e.to_string())?;
    }
    if let SessionKind::Configure { then_run } = kind {
        let ext = g.runtime().extension(&ext_id).ok_or("extension unloaded")?;
        g.save_preferences(&ext, &form_values.unwrap_or_default())?;
        g.toast("success", "Preferences saved", None, &ext.manifest.name);
        match then_run {
            Some(cmd) => g.activate(&format!("{ext_id}/{cmd}"))?,
            None => {
                g.set_session(None);
                g.emit_session();
            }
        }
        return Ok(());
    }
    let mut params = json!({ "actionId": action_id });
    if let Some(i) = item_id {
        params["itemId"] = json!(i);
    }
    if let Some(v) = view_id {
        params["viewId"] = v;
    }
    if let Some(f) = form_values {
        params["formValues"] = Value::Object(f);
    }
    let rt = g.runtime().clone();
    tauri::async_runtime::spawn_blocking(move || rt.run_action(&ext_id, params))
        .await
        .map_err(|e| e.to_string())?
        .map(|_| ())
        .map_err(|e| e.message)
}

/// Esc in an extension view. Returns true when the session ended (back to main search).
#[tauri::command]
pub fn ext_pop(app: AppHandle, session_id: u64) -> bool {
    let g = gui(&app);
    let popped = g.with_session(session_id, |s| {
        if s.stack.len() > 1 && s.error.is_none() {
            let v = s.stack.pop();
            s.nav += 1;
            let native = match &s.kind {
                SessionKind::Native(h) => Some(h.clone()),
                _ => None,
            };
            Some((
                s.ext_id.clone(),
                v.and_then(|v| v.get("id").cloned()),
                native,
            ))
        } else {
            None
        }
    });
    if let Some(Some((_, view_id, Some(h)))) = popped {
        g.emit_session();
        let ui = NativeUi {
            host: g.clone(),
            sid: session_id,
        };
        std::thread::spawn(move || {
            h.popped(&ui, view_id.as_ref().and_then(Value::as_str));
        });
        return false;
    }
    let popped = popped.map(|o| o.map(|(e, v, _)| (e, v)));
    match popped {
        Some(Some((ext, view_id))) => {
            let mut p = json!({});
            if let Some(v) = view_id {
                p["viewId"] = v;
            }
            g.runtime().notify(&ext, "view/popped", p);
            g.emit_session();
            false
        }
        _ => {
            ext_end(app);
            true
        }
    }
}

/// Leave the extension view (panel hidden or Esc at the root view).
#[tauri::command]
pub fn ext_end(app: AppHandle) {
    gui(&app).end_session();
}

impl GuiHost {
    /// Whether a view is open (or opening) in the panel.
    pub fn has_session(&self) -> bool {
        self.session.lock().is_some()
    }

    /// End the current session, if any, and tell the UI.
    pub fn end_session(&self) {
        let had = self.session.lock().is_some();
        if had {
            self.set_session(None);
            self.emit_session();
        }
    }
}

/// Restart the extension and run the session's command again.
#[tauri::command]
pub fn ext_retry(app: AppHandle, session_id: u64) {
    let g = gui(&app);
    let Some((ext, cmd)) = g.with_session(session_id, |s| {
        s.stack.clear();
        s.error = None;
        s.loading = true;
        s.nav += 1;
        (s.ext_id.clone(), s.command_id.clone())
    }) else {
        return;
    };
    g.runtime().stop(&ext);
    g.emit_session();
    g.spawn_run(session_id, ext, cmd);
}

#[tauri::command]
pub fn ext_open_log(path: String) {
    if path.ends_with(".log") {
        let _ = std::process::Command::new("/usr/bin/open")
            .arg(path)
            .spawn();
    }
}

// ---------------------------------------------------------------- action remapping

/// Every action object in a view (view actions, item actions, form/chat actions).
fn collect_actions<'a>(v: &'a Value, out: &mut Vec<&'a Value>) {
    match v {
        Value::Object(m) => {
            for (k, child) in m {
                if k == "actions"
                    && let Value::Array(items) = child
                {
                    out.extend(items.iter().filter(|a| a.get("id").is_some()));
                } else {
                    collect_actions(child, out);
                }
            }
        }
        Value::Array(items) => items.iter().for_each(|c| collect_actions(c, out)),
        _ => {}
    }
}

fn apply_overrides(v: &mut Value, prefix: &str, overrides: &BTreeMap<String, Option<Value>>) {
    match v {
        Value::Object(m) => {
            for (k, child) in m.iter_mut() {
                if k == "actions"
                    && let Value::Array(items) = child
                {
                    for a in items.iter_mut() {
                        let Some(id) = a.get("id").and_then(Value::as_str) else {
                            continue;
                        };
                        let Some(o) = overrides.get(&format!("{prefix}{id}")) else {
                            continue;
                        };
                        if let Value::Object(am) = a {
                            match o {
                                Some(sc) => {
                                    am.insert("shortcut".into(), sc.clone());
                                }
                                None => {
                                    am.remove("shortcut");
                                }
                            }
                        }
                    }
                } else {
                    apply_overrides(child, prefix, overrides);
                }
            }
        }
        Value::Array(items) => items
            .iter_mut()
            .for_each(|c| apply_overrides(c, prefix, overrides)),
        _ => {}
    }
}

fn load_seen(app: &AppHandle) -> BTreeMap<String, SeenAction> {
    app.path()
        .app_data_dir()
        .ok()
        .and_then(|d| std::fs::read_to_string(d.join("seen-actions.json")).ok())
        .and_then(|t| serde_json::from_str(&t).ok())
        .unwrap_or_default()
}

fn save_seen(dir: &Path, seen: &BTreeMap<String, SeenAction>) {
    let _ = std::fs::create_dir_all(dir);
    if let Ok(text) = serde_json::to_string_pretty(seen) {
        let _ = std::fs::write(dir.join("seen-actions.json"), text);
    }
}

#[cfg(test)]
mod remap_tests {
    use super::*;

    #[test]
    fn overrides_replace_and_remove_shortcuts() {
        let mut view = json!({"type": "list", "items": [
            {"id": "a", "title": "A", "actions": [
                {"id": "copy", "title": "Copy", "shortcut": {"key": "c", "modifiers": ["cmd"]}},
                {"id": "del", "title": "Delete", "shortcut": {"key": "backspace", "modifiers": ["ctrl"]}}
            ]}],
            "actions": [{"id": "new", "title": "New"}]});
        let mut found = Vec::new();
        collect_actions(&view, &mut found);
        assert_eq!(found.len(), 3);
        let mut o = BTreeMap::new();
        o.insert(
            "x#copy".to_string(),
            Some(json!({"key": "y", "modifiers": ["cmd", "shift"]})),
        );
        o.insert("x#del".to_string(), None);
        o.insert(
            "x#new".to_string(),
            Some(json!({"key": "n", "modifiers": ["cmd"]})),
        );
        o.insert("other#copy".to_string(), None);
        apply_overrides(&mut view, "x#", &o);
        let acts = &view["items"][0]["actions"];
        assert_eq!(acts[0]["shortcut"]["key"], "y");
        assert!(acts[1].get("shortcut").is_none());
        assert_eq!(view["actions"][0]["shortcut"]["key"], "n");
    }
}
