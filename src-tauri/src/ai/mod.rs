//! AI chat with any OpenAI-compatible API (base URL + key + model). Provider
//! profiles, streamed chat in a native "chat" view, saved conversations, and
//! "Ask AI" / "Quick Answer" fallback rows at the bottom of the main search.

pub mod client;
pub mod profiles;
pub mod store;

use crate::clipboard::now;
use crate::extensions::gui::{GuiHost, NativeAction, NativeHandler, NativeUi};
use crate::platform::clipboard;
use crate::providers::{Item, Outcome, Provider, ProviderResult};
use client::{AiError, ChatRequest, Endpoint, Message};
use parking_lot::Mutex;
use profiles::{Profile, Profiles};
use serde_json::{Map, Value, json};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Weak};
use std::time::{Duration, Instant};
use store::Store;
use tauri::AppHandle;

const SOURCE: &str = "AI Chat";
const QUICK_PROMPT: &str = "Answer in as few words as possible. No preamble. Use Markdown only when it helps (code, lists).";

pub struct AiProvider {
    gui: Arc<GuiHost>,
    profiles: Arc<Profiles>,
    store: Option<Arc<Store>>,
    catalog: Arc<Vec<Item>>,
    me: Weak<AiProvider>,
}

impl AiProvider {
    pub fn new(
        gui: Arc<GuiHost>,
        config_dir: &std::path::Path,
        data_dir: &std::path::Path,
    ) -> Arc<Self> {
        let store = match Store::open(&data_dir.join("ai.sqlite")) {
            Ok(s) => Some(Arc::new(s)),
            Err(e) => {
                log::error!("ai: can't open conversations database: {e}");
                None
            }
        };
        let item = |id: &str, title: &str, sub: &str, icon: &str, kw: &[&str]| Item {
            id: id.into(),
            title: title.into(),
            subtitle: Some(sub.into()),
            keywords: kw.iter().map(|s| (*s).to_owned()).collect(),
            icon: Some(format!("text:{icon}")),
            kind: "Command",
        };
        let catalog = vec![
            item(
                "chat",
                "AI Chat",
                "Start a new conversation",
                "✨",
                &["ai", "chat", "gpt", "llm", "ask"],
            ),
            item(
                "conversations",
                "AI Conversations",
                "Reopen or delete saved chats",
                "💬",
                &["ai", "chat", "history"],
            ),
            item(
                "providers",
                "Manage AI Providers",
                "OpenAI-compatible APIs: base URL, key, model",
                "⚙️",
                &["ai", "settings", "api", "key", "model"],
            ),
        ];
        Arc::new_cyclic(|me| Self {
            gui,
            profiles: Arc::new(Profiles::load(config_dir.join("ai-providers.json"))),
            store,
            catalog: Arc::new(catalog),
            me: me.clone(),
        })
    }

    fn me(&self) -> Arc<AiProvider> {
        self.me.upgrade().expect("provider alive")
    }

    /// Open a chat. `first` is sent straight away; `quick` uses the short-answer
    /// prompt and isn't saved unless continued.
    fn open_chat(&self, first: Option<String>, quick: bool, conversation: Option<i64>) {
        let Some(profile) = self.profiles.default_profile() else {
            self.open_providers(true, first.map(|q| (q, quick)));
            return;
        };
        let mut st = ChatState::new(profile, quick);
        if let Some(id) = conversation
            && let Some(c) = self.store.as_ref().and_then(|s| s.get(id))
        {
            if let Some(p) = self.profiles.get(&c.profile_id) {
                st.profile = p;
            }
            st.model = c.model;
            st.messages = c.messages;
            st.conv_id = Some(c.id);
            st.title = c.title;
        }
        let chat = Arc::new_cyclic(|me| ChatView {
            provider: self.me(),
            state: Mutex::new(st),
            ui: Mutex::new(None),
            me: me.clone(),
        });
        let view = chat.view();
        let title = if quick { "Quick Answer" } else { SOURCE };
        let ui = self.gui.start_native(SOURCE, title, chat.clone(), view);
        *chat.ui.lock() = Some(ui.clone());
        if let Some(q) = first {
            chat.send(&ui, q);
        }
    }

    fn open_conversations(&self) {
        let h = Arc::new(ConversationsView {
            provider: self.me(),
        });
        let v = h.view();
        self.gui.start_native(SOURCE, "AI Conversations", h, v);
    }

    /// `setup`: opened because nothing is configured; `then`: a pending question.
    fn open_providers(&self, setup: bool, then: Option<(String, bool)>) {
        let h = Arc::new(ProvidersView {
            provider: self.me(),
            draft: Mutex::new(None),
            then: Mutex::new(then),
        });
        let v = if setup || self.profiles.all().is_empty() {
            h.form_view(None, &Map::new(), None, setup)
        } else {
            h.list_view()
        };
        self.gui.start_native(SOURCE, "AI Providers", h, v);
    }

    fn endpoint(&self, p: &Profile) -> Endpoint {
        Endpoint {
            base_url: p.base_url.clone(),
            api_key: self.profiles.api_key(&p.id).unwrap_or_default(),
            headers: p
                .headers
                .iter()
                .map(|(k, v)| (k.clone(), v.clone()))
                .collect(),
        }
    }
}

impl Provider for AiProvider {
    fn id(&self) -> &'static str {
        "ai"
    }

    fn catalog(&self) -> Option<Arc<Vec<Item>>> {
        Some(self.catalog.clone())
    }

    /// The two fallback rows; the search core always puts "Fallback" rows last.
    fn query(&self, query: &str) -> Vec<(Item, u32)> {
        let q = query.trim();
        if q.is_empty() {
            return Vec::new();
        }
        let sub = match self.profiles.default_profile() {
            Some(p) if !p.default_model.is_empty() => format!("{} · {}", p.name, p.default_model),
            Some(p) => p.name,
            None => "Set up an AI provider first".into(),
        };
        vec![
            (
                Item {
                    id: format!("ask:{q}"),
                    title: format!("Ask AI: {q}"),
                    subtitle: Some(sub.clone()),
                    keywords: Vec::new(),
                    icon: Some("text:✨".into()),
                    kind: "Fallback",
                },
                0,
            ),
            (
                Item {
                    id: format!("quick:{q}"),
                    title: format!("Quick Answer: {q}"),
                    subtitle: Some(sub),
                    keywords: Vec::new(),
                    icon: Some("text:⚡".into()),
                    kind: "Fallback",
                },
                0,
            ),
        ]
    }

    fn record_frecency(&self, item_id: &str) -> bool {
        // Don't keep typed questions in frecency.json.
        !(item_id.starts_with("ask:") || item_id.starts_with("quick:"))
    }

    fn activate(&self, _app: &AppHandle, item_id: &str) -> ProviderResult<Outcome> {
        if self.store.is_none() {
            return Err("The AI conversations database couldn't be opened; see the log".into());
        }
        match item_id {
            "chat" => self.open_chat(None, false, None),
            "conversations" => self.open_conversations(),
            "providers" => self.open_providers(false, None),
            other => {
                if let Some(q) = other.strip_prefix("ask:") {
                    self.open_chat(Some(q.to_owned()), false, None)
                } else if let Some(q) = other.strip_prefix("quick:") {
                    self.open_chat(Some(q.to_owned()), true, None)
                } else {
                    return Err(format!("unknown AI item {other}"));
                }
            }
        }
        Ok(Outcome::KeepOpen)
    }
}

// ---------------------------------------------------------------- chat

struct ChatState {
    profile: Profile,
    model: String,
    messages: Vec<Message>,
    conv_id: Option<i64>,
    title: String,
    quick: bool,
    streaming: bool,
    partial: String,
    error: Option<String>,
    cancel: Arc<AtomicBool>,
}

impl ChatState {
    fn new(profile: Profile, quick: bool) -> Self {
        Self {
            model: profile.default_model.clone(),
            profile,
            messages: Vec::new(),
            conv_id: None,
            title: String::new(),
            quick,
            streaming: false,
            partial: String::new(),
            error: None,
            cancel: Arc::new(AtomicBool::new(false)),
        }
    }
}

struct ChatView {
    provider: Arc<AiProvider>,
    state: Mutex<ChatState>,
    ui: Mutex<Option<NativeUi>>,
    me: Weak<ChatView>,
}

impl ChatView {
    fn view(&self) -> Value {
        let s = self.state.lock();
        let mut messages: Vec<Value> = s
            .messages
            .iter()
            .map(|m| json!({ "role": m.role, "content": m.content }))
            .collect();
        if s.streaming {
            messages.push(json!({ "role": "assistant", "content": s.partial, "streaming": true }));
        }
        let mut actions = vec![
            json!({ "id": "send", "title": "Send" }),
            json!({ "id": "copy-last", "title": "Copy Last Answer", "shortcut": { "key": "c", "modifiers": ["cmd", "shift"] } }),
        ];
        if s.streaming {
            actions.push(json!({ "id": "stop", "title": "Stop", "shortcut": { "key": ".", "modifiers": ["cmd"] } }));
        }
        if s.quick {
            actions.push(json!({ "id": "continue", "title": "Continue in Chat", "shortcut": { "key": "s", "modifiers": ["cmd"] } }));
        }
        actions.push(json!({ "id": "change-model", "title": "Change Model…", "shortcut": { "key": "m", "modifiers": ["cmd"] } }));
        actions.push(json!({ "id": "new", "title": "New Chat", "shortcut": { "key": "n", "modifiers": ["cmd"] } }));
        actions.push(json!({ "id": "conversations", "title": "Conversations…", "shortcut": { "key": "y", "modifiers": ["cmd"] } }));
        let model = if s.model.is_empty() {
            "no model set"
        } else {
            &s.model
        };
        json!({
            "type": "chat",
            "id": "chat",
            "title": if s.quick { "Quick Answer".to_owned() } else if s.title.is_empty() { "New Chat".to_owned() } else { s.title.clone() },
            "subtitle": format!("{} · {model}", s.profile.name),
            "messages": messages,
            "streaming": s.streaming,
            "error": s.error,
            "placeholder": if s.quick { "Ask a follow-up (continues in a saved chat)…" } else { "Message…  (↵ send, ⇧↵ new line)" },
            "actions": actions,
        })
    }

    fn render(&self, ui: &NativeUi) {
        // Only when the chat is the top view (not the model picker).
        if ui.depth() == 1 {
            ui.render(self.view());
        }
    }

    fn save(&self) {
        let Some(store) = self.provider.store.as_ref() else {
            return;
        };
        let mut s = self.state.lock();
        if s.quick || s.messages.is_empty() {
            return;
        }
        if s.title.is_empty() {
            let first = s
                .messages
                .iter()
                .find(|m| m.role == "user")
                .map(|m| m.content.as_str())
                .unwrap_or("Chat");
            let line = first.lines().next().unwrap_or("").trim();
            let mut t: String = line.chars().take(60).collect();
            if line.chars().count() > 60 {
                t.push('…');
            }
            s.title = t;
        }
        match store.save(
            s.conv_id,
            &s.title,
            &s.profile.id,
            &s.model,
            &s.messages,
            now(),
        ) {
            Ok(id) => s.conv_id = Some(id),
            Err(e) => log::warn!("ai: saving conversation failed: {e}"),
        }
    }

    fn send(self: &Arc<Self>, ui: &NativeUi, text: String) {
        let text = text.trim().to_owned();
        if text.is_empty() {
            return;
        }
        let (endpoint, req_msgs, model, temp, cancel) = {
            let mut s = self.state.lock();
            if s.streaming {
                return;
            }
            if s.quick && !s.messages.is_empty() {
                // A follow-up turns a quick answer into a saved chat.
                s.quick = false;
            }
            s.messages.push(Message {
                role: "user".into(),
                content: text,
            });
            s.streaming = true;
            s.partial.clear();
            s.error = None;
            s.cancel = Arc::new(AtomicBool::new(false));
            let system = if s.quick {
                QUICK_PROMPT.to_owned()
            } else {
                s.profile.system_prompt.clone()
            };
            let mut msgs = Vec::new();
            if !system.trim().is_empty() {
                msgs.push(Message {
                    role: "system".into(),
                    content: system,
                });
            }
            msgs.extend(s.messages.iter().cloned());
            (
                self.provider.endpoint(&s.profile),
                msgs,
                s.model.clone(),
                s.profile.temperature,
                s.cancel.clone(),
            )
        };
        self.render(ui);
        let me = self.clone();
        let ui = ui.clone();
        std::thread::spawn(move || {
            if model.is_empty() {
                let mut s = me.state.lock();
                s.streaming = false;
                s.error = Some("No model selected. Choose one with ⌘M, or set a default model for this provider.".into());
                drop(s);
                me.render(&ui);
                return;
            }
            log::info!("ai: request to {} ({model})", host_of(&endpoint.base_url));
            let t0 = Instant::now();
            let mut last_render = Instant::now();
            let result = client::chat(
                &endpoint,
                &ChatRequest {
                    model: &model,
                    messages: &req_msgs,
                    temperature: temp,
                },
                &cancel,
                |delta| {
                    me.state.lock().partial.push_str(delta);
                    if last_render.elapsed() > Duration::from_millis(50) {
                        last_render = Instant::now();
                        me.render(&ui);
                    }
                },
            );
            {
                let mut s = me.state.lock();
                if !Arc::ptr_eq(&s.cancel, &cancel) {
                    return; // a newer request (or Stop) took over
                }
                s.streaming = false;
                let partial = std::mem::take(&mut s.partial);
                match result {
                    Ok(full) => {
                        log::info!("ai: reply in {:?} ({} chars)", t0.elapsed(), full.len());
                        s.messages.push(Message {
                            role: "assistant".into(),
                            content: full,
                        });
                    }
                    Err(AiError::Cancelled) => {
                        if !partial.is_empty() {
                            s.messages.push(Message {
                                role: "assistant".into(),
                                content: partial,
                            });
                        }
                    }
                    Err(e) => {
                        log::info!("ai: request failed: {}", error_kind(&e));
                        if !partial.is_empty() {
                            s.messages.push(Message {
                                role: "assistant".into(),
                                content: partial,
                            });
                        }
                        s.error = Some(e.to_string());
                    }
                }
            }
            me.save();
            me.render(&ui);
        });
    }

    fn stop(&self, ui: &NativeUi) {
        let mut s = self.state.lock();
        if !s.streaming {
            return;
        }
        s.cancel.store(true, Ordering::Relaxed);
        s.streaming = false;
        let partial = std::mem::take(&mut s.partial);
        if !partial.is_empty() {
            s.messages.push(Message {
                role: "assistant".into(),
                content: partial,
            });
        }
        // Detach the worker: it sees a different token and won't touch the state.
        s.cancel = Arc::new(AtomicBool::new(false));
        drop(s);
        self.save();
        self.render(ui);
        ui.toast("info", "Stopped", None);
    }
}

fn host_of(url: &str) -> &str {
    url.split("://")
        .nth(1)
        .and_then(|r| r.split('/').next())
        .unwrap_or(url)
}

fn error_kind(e: &AiError) -> &'static str {
    match e {
        AiError::BadKey(_) => "bad key",
        AiError::ModelNotFound(_) => "model not found",
        AiError::BadUrl(_) => "bad URL",
        AiError::Network(_) => "network",
        AiError::Server(..) => "server error",
        AiError::Protocol(_) => "protocol",
        AiError::Cancelled => "cancelled",
    }
}

impl NativeHandler for ChatView {
    fn action(&self, ui: &NativeUi, a: &NativeAction) -> Result<(), String> {
        let me = self.provider.clone();
        match a.action_id.as_str() {
            "send" => {
                let text = a
                    .form_values
                    .get("text")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_owned();
                let chat = self.me.upgrade().ok_or("chat closed")?;
                chat.send(ui, text);
                Ok(())
            }
            "stop" => {
                self.stop(ui);
                Ok(())
            }
            "copy-last" => {
                let s = self.state.lock();
                let last = s
                    .messages
                    .iter()
                    .rev()
                    .find(|m| m.role == "assistant")
                    .ok_or("no answer yet")?;
                clipboard::copy(&last.content, false);
                drop(s);
                ui.toast("success", "Copied", None);
                Ok(())
            }
            "continue" => {
                self.state.lock().quick = false;
                self.save();
                self.render(ui);
                ui.toast("success", "Saved as a conversation", None);
                Ok(())
            }
            "new" => {
                self.stop_silently();
                let profile = me
                    .profiles
                    .default_profile()
                    .ok_or("no AI provider configured")?;
                *self.state.lock() = ChatState::new(profile, false);
                self.render(ui);
                Ok(())
            }
            "conversations" => {
                ui.push(conversations_list(&me, true));
                Ok(())
            }
            "open-conversation" => {
                let id: i64 = a
                    .item_id
                    .as_deref()
                    .and_then(|i| i.parse().ok())
                    .ok_or("no conversation")?;
                let c = me
                    .store
                    .as_ref()
                    .and_then(|s| s.get(id))
                    .ok_or("that conversation is gone")?;
                self.stop_silently();
                let mut st = ChatState::new(
                    me.profiles
                        .get(&c.profile_id)
                        .or_else(|| me.profiles.default_profile())
                        .ok_or("no provider")?,
                    false,
                );
                st.model = c.model;
                st.messages = c.messages;
                st.conv_id = Some(c.id);
                st.title = c.title;
                *self.state.lock() = st;
                ui.pop();
                self.render(ui);
                Ok(())
            }
            "delete-conversation" => {
                let id: i64 = a
                    .item_id
                    .as_deref()
                    .and_then(|i| i.parse().ok())
                    .ok_or("no conversation")?;
                if let Some(s) = me.store.as_ref() {
                    s.delete(id);
                }
                if self.state.lock().conv_id == Some(id) {
                    let mut s = self.state.lock();
                    s.conv_id = None;
                    s.title.clear();
                }
                ui.render(conversations_list(&me, true));
                ui.toast("success", "Deleted", None);
                Ok(())
            }
            "change-model" => {
                let profile = self.state.lock().profile.clone();
                ui.push(json!({ "type": "list", "id": "models", "title": "Choose Model", "isLoading": true, "items": [] }));
                match client::list_models(&me.endpoint(&profile)) {
                    Ok(models) => ui.render(models_list(&models, &self.state.lock().model)),
                    Err(e) => {
                        ui.pop();
                        return Err(e.to_string());
                    }
                }
                Ok(())
            }
            "pick-model" => {
                let m = a.item_id.clone().ok_or("no model")?;
                self.state.lock().model = m.clone();
                ui.pop();
                self.render(ui);
                ui.toast("success", format!("Model: {m}"), None);
                Ok(())
            }
            other => Err(format!("unknown action {other}")),
        }
    }

    fn popped(&self, ui: &NativeUi, _view_id: Option<&str>) {
        self.render(ui);
    }

    fn ended(&self) {
        self.stop_silently();
    }
}

impl ChatView {
    fn stop_silently(&self) {
        let mut s = self.state.lock();
        if s.streaming {
            s.cancel.store(true, Ordering::Relaxed);
            s.streaming = false;
            let partial = std::mem::take(&mut s.partial);
            if !partial.is_empty() {
                s.messages.push(Message {
                    role: "assistant".into(),
                    content: partial,
                });
            }
            s.cancel = Arc::new(AtomicBool::new(false));
            drop(s);
            self.save();
        }
    }
}

fn models_list(models: &[String], current: &str) -> Value {
    let items: Vec<Value> = models
        .iter()
        .map(|m| {
            let mut it = json!({ "id": m, "title": m, "actions": [{ "id": "pick-model", "title": "Use This Model" }] });
            if m == current {
                it["accessories"] = json!([{ "tag": "current" }]);
            }
            it
        })
        .collect();
    json!({
        "type": "list",
        "id": "models",
        "title": "Choose Model",
        "searchBarPlaceholder": format!("Search {} models…", models.len()),
        "items": items,
        "emptyView": { "title": "The server listed no models" },
    })
}

fn conversations_list(p: &AiProvider, inside_chat: bool) -> Value {
    let list = p.store.as_ref().map(|s| s.list(500)).unwrap_or_default();
    let t = now();
    let items: Vec<Value> = list
        .iter()
        .map(|c| {
            json!({
                "id": c.id.to_string(),
                "title": c.title,
                "subtitle": c.model,
                "accessories": [{ "text": crate::clipboard::ago(t, c.updated) }],
                "actions": [
                    { "id": "open-conversation", "title": "Open" },
                    { "id": "delete-conversation", "title": "Delete", "style": "destructive", "shortcut": { "key": "backspace", "modifiers": ["ctrl"] } },
                ],
            })
        })
        .collect();
    let mut actions = vec![];
    if !inside_chat {
        actions.push(json!({ "id": "new", "title": "New Chat", "shortcut": { "key": "n", "modifiers": ["cmd"] } }));
    }
    json!({
        "type": "list",
        "id": "conversations",
        "title": "AI Conversations",
        "searchBarPlaceholder": "Search conversations…",
        "items": items,
        "emptyView": { "title": "No saved conversations", "description": "Chats are saved here automatically." },
        "actions": actions,
    })
}

struct ConversationsView {
    provider: Arc<AiProvider>,
}

impl ConversationsView {
    fn view(&self) -> Value {
        conversations_list(&self.provider, false)
    }
}

impl NativeHandler for ConversationsView {
    fn action(&self, ui: &NativeUi, a: &NativeAction) -> Result<(), String> {
        match a.action_id.as_str() {
            "open-conversation" => {
                let id = a
                    .item_id
                    .as_deref()
                    .and_then(|i| i.parse().ok())
                    .ok_or("no conversation")?;
                self.provider.open_chat(None, false, Some(id));
                Ok(())
            }
            "delete-conversation" => {
                let id: i64 = a
                    .item_id
                    .as_deref()
                    .and_then(|i| i.parse().ok())
                    .ok_or("no conversation")?;
                if let Some(s) = self.provider.store.as_ref() {
                    s.delete(id);
                }
                ui.render(self.view());
                ui.toast("success", "Deleted", None);
                Ok(())
            }
            "new" => {
                self.provider.open_chat(None, false, None);
                Ok(())
            }
            other => Err(format!("unknown action {other}")),
        }
    }
}

// ---------------------------------------------------------------- providers

/// A provider form being edited: (profile id, None when new; field values).
type Draft = (Option<String>, Map<String, Value>);

struct ProvidersView {
    provider: Arc<AiProvider>,
    /// Form being edited: (profile id or None for new, values).
    draft: Mutex<Option<Draft>>,
    /// Question to ask once a provider is set up.
    then: Mutex<Option<(String, bool)>>,
}

impl ProvidersView {
    fn list_view(&self) -> Value {
        let profiles = self.provider.profiles.all();
        let default = self.provider.profiles.default_id();
        let items: Vec<Value> = profiles
            .iter()
            .map(|p| {
                let mut acc = vec![json!({ "text": if p.default_model.is_empty() { "no default model".to_owned() } else { p.default_model.clone() } })];
                if default.as_deref() == Some(&p.id) {
                    acc.insert(0, json!({ "tag": "default" }));
                }
                json!({
                    "id": p.id,
                    "title": p.name,
                    "subtitle": p.base_url,
                    "icon": "🔌",
                    "accessories": acc,
                    "actions": [
                        { "id": "edit", "title": "Edit" },
                        { "id": "set-default", "title": "Set as Default", "shortcut": { "key": "d", "modifiers": ["cmd"] } },
                        { "id": "delete", "title": "Delete", "style": "destructive", "shortcut": { "key": "backspace", "modifiers": ["ctrl"] } },
                    ],
                })
            })
            .collect();
        json!({
            "type": "list",
            "id": "providers",
            "title": "AI Providers",
            "items": items,
            "emptyView": { "title": "No AI providers", "description": "Add one with ⌘N" },
            "actions": [{ "id": "add", "title": "Add Provider", "shortcut": { "key": "n", "modifiers": ["cmd"] } }],
        })
    }

    /// The add/edit form. `values` overrides what's shown (after a model pick or an error).
    fn form_view(
        &self,
        id: Option<&str>,
        values: &Map<String, Value>,
        error: Option<String>,
        setup: bool,
    ) -> Value {
        let p = id
            .and_then(|i| self.provider.profiles.get(i))
            .unwrap_or_default();
        let has_key = id.is_some_and(|i| self.provider.profiles.api_key(i).is_some());
        let v = |k: &str, dflt: String| {
            values
                .get(k)
                .and_then(Value::as_str)
                .map(str::to_owned)
                .unwrap_or(dflt)
        };
        let description = if setup {
            "Connect any OpenAI-compatible API (OpenAI, Nano-GPT, OpenRouter, Groq, a local Ollama or LM Studio server…). The key is stored in your Keychain."
        } else {
            "Any OpenAI-compatible API. The key is stored in your Keychain; everything else in ai-providers.json."
        };
        json!({
            "type": "form",
            "id": format!("provider:{}", id.unwrap_or("")),
            "title": if id.is_some() { format!("Edit {}", p.name) } else { "Add AI Provider".into() },
            "description": description,
            "error": error,
            "fields": [
                { "id": "name", "type": "text", "title": "Name", "required": true, "placeholder": "Nano-GPT", "value": v("name", p.name.clone()) },
                { "id": "baseUrl", "type": "text", "title": "Base URL", "required": true, "placeholder": "https://nano-gpt.com/api/v1", "info": "The part before /chat/completions", "value": v("baseUrl", p.base_url.clone()) },
                { "id": "apiKey", "type": "password", "title": "API key", "placeholder": if has_key { "Saved. Leave empty to keep it." } else { "sk-…  (leave empty for local servers)" }, "value": v("apiKey", String::new()) },
                { "id": "defaultModel", "type": "text", "title": "Default model", "placeholder": "Fetch the list with ⌘M", "value": v("defaultModel", p.default_model.clone()) },
                { "id": "systemPrompt", "type": "textarea", "title": "System prompt", "value": v("systemPrompt", p.system_prompt.clone()) },
                { "id": "temperature", "type": "text", "title": "Temperature", "placeholder": "Server default", "info": "0–2; empty for the server's default", "value": v("temperature", p.temperature.map(|t| t.to_string()).unwrap_or_default()) },
                { "id": "headers", "type": "textarea", "title": "Extra headers", "placeholder": "X-Title: Headlamp", "info": "One per line, Name: value", "value": v("headers", profiles::format_headers(&p.headers)) },
            ],
            "actions": [
                { "id": "save", "title": "Save Provider" },
                { "id": "fetch-models", "title": "Fetch Models", "shortcut": { "key": "m", "modifiers": ["cmd"] } },
            ],
        })
    }

    fn form_id(a: &NativeAction) -> Option<String> {
        a.view_id
            .as_deref()
            .and_then(|v| v.strip_prefix("provider:"))
            .filter(|s| !s.is_empty())
            .map(str::to_owned)
    }

    /// Build a profile (and key) from form values.
    fn parse_form(
        &self,
        id: Option<&str>,
        f: &Map<String, Value>,
    ) -> Result<(Profile, Option<String>), String> {
        let s = |k: &str| {
            f.get(k)
                .and_then(Value::as_str)
                .unwrap_or("")
                .trim()
                .to_owned()
        };
        let name = s("name");
        if name.is_empty() {
            return Err("Name is required".into());
        }
        let temperature = match s("temperature") {
            t if t.is_empty() => None,
            t => {
                let v: f32 = t
                    .parse()
                    .map_err(|_| "Temperature must be a number like 0.7")?;
                if !(0.0..=2.0).contains(&v) {
                    return Err("Temperature must be between 0 and 2".into());
                }
                Some(v)
            }
        };
        let p = Profile {
            id: id.unwrap_or("").to_owned(),
            name,
            base_url: profiles::check_base_url(&s("baseUrl"))?,
            default_model: s("defaultModel"),
            headers: profiles::parse_headers(&s("headers"))?,
            system_prompt: f
                .get("systemPrompt")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_owned(),
            temperature,
        };
        let key = Some(s("apiKey")).filter(|k| !k.is_empty());
        Ok((p, key))
    }
}

impl NativeHandler for ProvidersView {
    fn action(&self, ui: &NativeUi, a: &NativeAction) -> Result<(), String> {
        let profiles = &self.provider.profiles;
        match a.action_id.as_str() {
            "add" => {
                ui.push(self.form_view(None, &Map::new(), None, false));
                Ok(())
            }
            "edit" => {
                let id = a.item_id.clone().ok_or("no provider")?;
                ui.push(self.form_view(Some(&id), &Map::new(), None, false));
                Ok(())
            }
            "set-default" => {
                profiles.set_default(a.item_id.as_deref().ok_or("no provider")?)?;
                ui.render(self.list_view());
                ui.toast("success", "Default provider set", None);
                Ok(())
            }
            "delete" => {
                profiles.delete(a.item_id.as_deref().ok_or("no provider")?)?;
                ui.render(self.list_view());
                ui.toast("success", "Provider deleted", None);
                Ok(())
            }
            "save" => {
                let id = Self::form_id(a);
                let (p, key) = match self.parse_form(id.as_deref(), &a.form_values) {
                    Ok(x) => x,
                    Err(e) => {
                        ui.render(self.form_view(id.as_deref(), &a.form_values, Some(e), false));
                        return Ok(());
                    }
                };
                let saved = profiles.upsert(p)?;
                if let Some(k) = key {
                    profiles.set_api_key(&saved.id, &k)?;
                }
                log::info!("ai: saved provider {}", saved.id);
                ui.toast("success", format!("Saved {}", saved.name), None);
                if let Some((q, quick)) = self.then.lock().take() {
                    self.provider.open_chat(Some(q), quick, None);
                } else if ui.depth() > 1 {
                    ui.pop();
                    ui.render(self.list_view());
                } else {
                    ui.render(self.list_view());
                }
                Ok(())
            }
            "fetch-models" => {
                let id = Self::form_id(a);
                let s = |k: &str| {
                    a.form_values
                        .get(k)
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .trim()
                        .to_owned()
                };
                let base = match profiles::check_base_url(&s("baseUrl")) {
                    Ok(b) => b,
                    Err(e) => {
                        ui.render(self.form_view(id.as_deref(), &a.form_values, Some(e), false));
                        return Ok(());
                    }
                };
                let key = Some(s("apiKey"))
                    .filter(|k| !k.is_empty())
                    .or_else(|| id.as_deref().and_then(|i| profiles.api_key(i)))
                    .unwrap_or_default();
                let headers = match profiles::parse_headers(&s("headers")) {
                    Ok(h) => h.into_iter().collect(),
                    Err(e) => {
                        ui.render(self.form_view(id.as_deref(), &a.form_values, Some(e), false));
                        return Ok(());
                    }
                };
                match client::list_models(&Endpoint {
                    base_url: base,
                    api_key: key,
                    headers,
                }) {
                    Ok(models) => {
                        *self.draft.lock() = Some((id, a.form_values.clone()));
                        let current = s("defaultModel");
                        ui.push(models_list(&models, &current));
                        Ok(())
                    }
                    Err(e) => {
                        ui.render(self.form_view(
                            id.as_deref(),
                            &a.form_values,
                            Some(e.to_string()),
                            false,
                        ));
                        Ok(())
                    }
                }
            }
            "pick-model" => {
                let m = a.item_id.clone().ok_or("no model")?;
                let (id, mut values) = self.draft.lock().take().unwrap_or((None, Map::new()));
                values.insert("defaultModel".into(), Value::String(m));
                ui.pop();
                ui.render(self.form_view(id.as_deref(), &values, None, false));
                Ok(())
            }
            other => Err(format!("unknown action {other}")),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn model_picker_is_a_valid_list() {
        let v = models_list(&["a".into(), "b".into()], "b");
        crate::extensions::schema::schema()
            .validate("ListView", &v)
            .unwrap();
        assert_eq!(v["items"][1]["accessories"][0]["tag"], "current");
    }

    #[test]
    fn host_is_extracted_for_logs() {
        assert_eq!(host_of("https://nano-gpt.com/api/v1"), "nano-gpt.com");
        assert_eq!(host_of("http://127.0.0.1:8787/v1"), "127.0.0.1:8787");
    }
}
