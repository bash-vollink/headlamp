//! Settings: the "Headlamp Settings" search item and the commands behind the
//! settings view (`src/components/SettingsView.tsx`). Every change is written
//! to config.json immediately and applied live (hotkeys re-register, keymap and
//! action overrides are pushed to the UI).

use serde::Serialize;
use serde_json::Value;
use std::sync::Arc;
use tauri::{AppHandle, Emitter, Manager, State};

use crate::config::{CLIPBOARD, Config, LAUNCHER};
use crate::providers::{Item, Outcome, Provider, ProviderResult, global_id};
use crate::search::FALLBACK;
use crate::{AppState, hotkey, panel, tray};

pub struct SettingsProvider {
    catalog: Arc<Vec<Item>>,
}

impl SettingsProvider {
    pub fn new() -> Arc<Self> {
        Arc::new(Self {
            catalog: Arc::new(vec![Item {
                id: "open".into(),
                title: "Headlamp Settings".into(),
                subtitle: Some("Hotkeys and keyboard shortcuts".into()),
                keywords: vec![
                    "preferences".into(),
                    "hotkey".into(),
                    "shortcut".into(),
                    "keyboard".into(),
                    "config".into(),
                ],
                icon: Some("text:⚙️".into()),
                kind: "Command",
            }]),
        })
    }
}

impl Provider for SettingsProvider {
    fn id(&self) -> &'static str {
        "settings"
    }
    fn catalog(&self) -> Option<Arc<Vec<Item>>> {
        Some(self.catalog.clone())
    }
    fn activate(&self, app: &AppHandle, _item_id: &str) -> ProviderResult<Outcome> {
        open(app);
        Ok(Outcome::KeepOpen)
    }
}

/// Switch the panel to the settings view (any thread).
pub fn open(app: &AppHandle) {
    let state = app.state::<AppState>();
    state.extensions.end_session();
    let _ = app.emit_to(panel::LABEL, "settings:open", ());
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CommandRow {
    /// Hotkey target: "launcher", or the command's global id.
    id: String,
    title: String,
    subtitle: Option<String>,
    icon: Option<String>,
    kind: &'static str,
    hotkey: Option<String>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct KeyRow {
    id: &'static str,
    title: &'static str,
    shortcut: Value,
    is_default: bool,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ActionRow {
    /// "<source>#<action id>"
    key: String,
    source_name: String,
    title: String,
    default: Option<Value>,
    /// Absent: default. `null`: removed. Otherwise the user's shortcut.
    #[serde(skip_serializing_if = "Option::is_none")]
    custom: Option<Option<Value>>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SettingsData {
    commands: Vec<CommandRow>,
    keymap: Vec<KeyRow>,
    actions: Vec<ActionRow>,
    /// Problems registering hotkeys right now: (target, message).
    hotkey_errors: Vec<(String, String)>,
    /// Set when HEADLAMP_HOTKEY overrides config (dev builds).
    env_override: Option<String>,
    answers: AnswersSettings,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AnswersSettings {
    distance_unit: String,
    online_fallback: bool,
    driving: bool,
}

fn data(state: &AppState) -> SettingsData {
    let cfg = state.config.read();
    let mut commands = vec![CommandRow {
        id: LAUNCHER.into(),
        title: "Open Headlamp".into(),
        subtitle: Some("Show or hide the launcher".into()),
        icon: Some("text:🔦".into()),
        kind: "Launcher",
        hotkey: cfg.global_hotkey(LAUNCHER).map(str::to_owned),
    }];
    let mut rest = Vec::new();
    for p in state.registry.iter() {
        let Some(cat) = p.catalog() else { continue };
        for item in cat.iter() {
            if item.kind == "Error" || item.kind == FALLBACK {
                continue;
            }
            let id = global_id(p.id(), &item.id);
            rest.push(CommandRow {
                hotkey: cfg.global_hotkey(&id).map(str::to_owned),
                id,
                title: item.title.clone(),
                subtitle: item.subtitle.clone(),
                icon: item.icon.clone(),
                kind: item.kind,
            });
        }
    }
    // Commands before apps, then by title.
    rest.sort_by(|a, b| {
        (a.kind == "Application", a.title.to_lowercase())
            .cmp(&(b.kind == "Application", b.title.to_lowercase()))
    });
    commands.extend(rest);

    let keymap = cfg
        .keymap_resolved()
        .into_iter()
        .map(|(id, title, shortcut)| KeyRow {
            id,
            title,
            shortcut,
            is_default: !cfg.keymap.contains_key(id),
        })
        .collect();
    let actions = state
        .extensions
        .seen_actions()
        .into_iter()
        .map(|(key, a)| ActionRow {
            custom: cfg.action_shortcuts.get(&key).cloned(),
            key,
            source_name: a.source_name,
            title: a.title,
            default: a.default,
        })
        .collect();
    SettingsData {
        commands,
        keymap,
        actions,
        hotkey_errors: Vec::new(),
        env_override: std::env::var("HEADLAMP_HOTKEY").ok(),
        answers: AnswersSettings {
            distance_unit: cfg.answers.distance_unit.clone(),
            online_fallback: cfg.answers.online_fallback,
            driving: cfg.answers.driving,
        },
    }
}

/// Save and broadcast. Called with the new config already in place.
fn persist(app: &AppHandle, state: &AppState) -> Result<(), String> {
    let dir = app.path().app_config_dir().map_err(|e| e.to_string())?;
    state.config.read().save(&dir)?;
    let _ = app.emit_to(
        panel::LABEL,
        "settings:changed",
        keymap_payload(&state.config.read()),
    );
    Ok(())
}

/// `{name: shortcut}` for the UI's in-app keys.
pub fn keymap_payload(cfg: &Config) -> serde_json::Map<String, Value> {
    cfg.keymap_resolved()
        .into_iter()
        .map(|(id, _, v)| (id.to_owned(), v))
        .collect()
}

#[tauri::command]
pub fn settings_get(state: State<'_, AppState>) -> SettingsData {
    data(&state)
}

#[tauri::command]
pub fn settings_keymap(state: State<'_, AppState>) -> serde_json::Map<String, Value> {
    keymap_payload(&state.config.read())
}

/// Set (or clear, with `None`) the global hotkey of a target. Rejects shortcuts
/// that don't parse or are taken; if registration fails the change is undone.
#[tauri::command]
pub fn settings_set_hotkey(
    app: AppHandle,
    state: State<'_, AppState>,
    target: String,
    shortcut: Option<String>,
) -> Result<(), String> {
    let shortcut = shortcut
        .map(|s| s.trim().to_owned())
        .filter(|s| !s.is_empty());
    if target == LAUNCHER && shortcut.is_none() {
        return Err("The launcher needs a hotkey (it's the only way to open Headlamp besides the menu bar icon)".into());
    }
    if let Some(sc) = &shortcut {
        let parsed = hotkey::parse(sc)?;
        let cfg = state.config.read();
        for (other, text) in cfg.global_hotkeys() {
            if other != target && hotkey::parse(&text).is_ok_and(|o| o == parsed) {
                return Err(format!(
                    "{sc} is already the hotkey of {}",
                    title_of(&state, &other)
                ));
            }
        }
    }
    let previous = state
        .config
        .read()
        .global_hotkey(&target)
        .map(str::to_owned);
    state
        .config
        .write()
        .set_global_hotkey(&target, shortcut.clone());
    let errors = hotkey::apply(&app);
    if let Some((_, e)) = errors.iter().find(|(t, _)| *t == target) {
        state.config.write().set_global_hotkey(&target, previous);
        hotkey::apply(&app);
        return Err(e.clone());
    }
    if target == LAUNCHER {
        tray::set_launcher_hotkey(shortcut.as_deref().unwrap_or(""));
    }
    persist(&app, &state)
}

/// Set an in-app key; `None` restores the default.
#[tauri::command]
pub fn settings_set_keymap(
    app: AppHandle,
    state: State<'_, AppState>,
    id: String,
    shortcut: Option<Value>,
) -> Result<(), String> {
    if !crate::config::KEYMAP_DEFAULTS
        .iter()
        .any(|(n, ..)| *n == id)
    {
        return Err(format!("unknown key {id}"));
    }
    if let Some(sc) = &shortcut {
        validate_shortcut(sc)?;
    }
    {
        let mut cfg = state.config.write();
        match shortcut {
            Some(sc) => cfg.keymap.insert(id, sc),
            None => cfg.keymap.remove(&id),
        };
    }
    persist(&app, &state)
}

/// Override an action's shortcut. `reset`: back to the extension's own;
/// otherwise `shortcut` (None removes it).
#[tauri::command]
pub fn settings_set_action_shortcut(
    app: AppHandle,
    state: State<'_, AppState>,
    key: String,
    shortcut: Option<Value>,
    reset: bool,
) -> Result<(), String> {
    if !key.contains('#') {
        return Err("malformed action key".into());
    }
    if let Some(sc) = &shortcut {
        validate_shortcut(sc)?;
    }
    let map = {
        let mut cfg = state.config.write();
        if reset {
            cfg.action_shortcuts.remove(&key);
        } else {
            cfg.action_shortcuts.insert(key, shortcut);
        }
        cfg.action_shortcuts.clone()
    };
    state.extensions.set_action_overrides(map);
    persist(&app, &state)
}

/// Inline answer options: distance unit ("mi"/"km") and the two opt-in online lookups.
#[tauri::command]
pub fn settings_set_answers(
    app: AppHandle,
    state: State<'_, AppState>,
    distance_unit: String,
    online_fallback: bool,
    driving: bool,
) -> Result<(), String> {
    if distance_unit != "mi" && distance_unit != "km" {
        return Err("distance unit must be mi or km".into());
    }
    let answers = {
        let mut cfg = state.config.write();
        cfg.answers.distance_unit = distance_unit;
        cfg.answers.online_fallback = online_fallback;
        cfg.answers.driving = driving;
        cfg.answers.clone()
    };
    state.answers.update(answers);
    persist(&app, &state)
}

/// Pause global hotkeys while the settings view records a key, so pressing
/// e.g. the launcher hotkey records it instead of hiding the panel.
#[tauri::command]
pub fn hotkeys_suspend(app: AppHandle, suspend: bool) {
    if suspend {
        hotkey::suspend(&app);
    } else {
        hotkey::apply(&app);
    }
}

/// Validate against the protocol's Shortcut schema.
fn validate_shortcut(sc: &Value) -> Result<(), String> {
    crate::extensions::schema::schema()
        .validate("Shortcut", sc)
        .map_err(|e| e.join("; "))
}

fn title_of(state: &AppState, target: &str) -> String {
    match target {
        LAUNCHER => "Open Headlamp".into(),
        CLIPBOARD => "Clipboard History".into(),
        _ => {
            let found = crate::providers::split_global_id(target).and_then(|(pid, item)| {
                let cat = state.registry.get(pid)?.catalog()?;
                cat.iter().find(|i| i.id == item).map(|i| i.title.clone())
            });
            found.unwrap_or_else(|| target.to_owned())
        }
    }
}
