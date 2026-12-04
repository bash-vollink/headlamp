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
            catalog: Arc::new(vec![
                Item {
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
                },
                Item {
                    id: "updates".into(),
                    title: "Check for Updates".into(),
                    subtitle: Some(format!("Headlamp {}", crate::version::short())),
                    keywords: vec![
                        "version".into(),
                        "update".into(),
                        "upgrade".into(),
                        "headlamp".into(),
                    ],
                    icon: Some("text:⬆️".into()),
                    kind: "Command",
                },
            ]),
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
    fn activate(&self, app: &AppHandle, item_id: &str) -> ProviderResult<Outcome> {
        if item_id == "updates" {
            crate::updates::install_or_check(app);
        } else {
            open(app);
        }
        Ok(Outcome::Hide)
    }
}

pub const WINDOW: &str = "settings";

/// Open (or bring forward) the Settings window. Any thread.
pub fn open(app: &AppHandle) {
    open_page(app, None);
}

/// Open the Settings window at a page ("hotkeys", "shortcuts", "answers",
/// "ext:<extension id>"). Any thread.
pub fn open_page(app: &AppHandle, page: Option<String>) {
    panel::hide(app);
    panel::on_main(app, move |app| {
        let win = match app.get_webview_window(WINDOW) {
            Some(w) => {
                if let Some(p) = &page {
                    let _ = app.emit_to(WINDOW, "settings:navigate", p);
                }
                w
            }
            None => {
                let url = match &page {
                    Some(p) => format!(
                        "index.html?window=settings&page={}",
                        percent_encoding::utf8_percent_encode(
                            p,
                            percent_encoding::NON_ALPHANUMERIC
                        )
                    ),
                    None => "index.html?window=settings".into(),
                };
                let built = tauri::WebviewWindowBuilder::new(
                    app,
                    WINDOW,
                    tauri::WebviewUrl::App(url.into()),
                )
                .title("Headlamp Settings")
                .inner_size(900.0, 620.0)
                .min_inner_size(720.0, 480.0)
                .center()
                .title_bar_style(tauri::TitleBarStyle::Overlay)
                .hidden_title(true)
                .visible(false)
                .build();
                match built {
                    Ok(w) => {
                        // Headlamp has no menu bar (Accessory app), so text fields get
                        // no ⌘C/⌘V/⌘Z. Give the app an Edit menu while this window is
                        // focused only: in the panel, ⌘C etc. belong to extension actions.
                        let handle = app.clone();
                        w.on_window_event(move |e| {
                            if let tauri::WindowEvent::Focused(focused) = e {
                                if *focused {
                                    if let Ok(m) = edit_menu(&handle) {
                                        let _ = handle.set_menu(m);
                                    }
                                } else {
                                    let _ = handle.remove_menu();
                                }
                            }
                        });
                        w
                    }
                    Err(e) => {
                        log::error!("settings: can't open window: {e}");
                        return;
                    }
                }
            }
        };
        let _ = win.show();
        let _ = win.unminimize();
        // An Accessory app has to activate itself for its window to come forward.
        if let Some(mtm) = objc2_foundation::MainThreadMarker::new() {
            #[allow(deprecated)]
            objc2_app_kit::NSApplication::sharedApplication(mtm).activateIgnoringOtherApps(true);
        }
        let _ = win.set_focus();
    });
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
    hyper: HyperSettings,
    /// "0.2.0 (build 57, abc1234)"
    version: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HyperSettings {
    enabled: bool,
    key: String,
    include_shift: bool,
    alone: String,
    active: bool,
    problem: Option<String>,
    trusted: bool,
    keys: Vec<(&'static str, &'static str)>,
    alone_options: Vec<(&'static str, &'static str)>,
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
        hyper: HyperSettings {
            enabled: cfg.hyper.enabled,
            key: cfg.hyper.key.clone(),
            include_shift: cfg.hyper.include_shift,
            alone: cfg.hyper.alone.clone(),
            active: crate::hyper::is_active(),
            problem: crate::hyper::problem(),
            trusted: crate::platform::paste::is_trusted(),
            keys: crate::hyper::KEYS.iter().map(|k| (k.0, k.1)).collect(),
            alone_options: crate::hyper::ALONE.to_vec(),
        },
        version: crate::version::long(),
    }
}

/// Save and broadcast. Called with the new config already in place.
fn persist(app: &AppHandle, state: &AppState) -> Result<(), String> {
    let dir = app.path().app_config_dir().map_err(|e| e.to_string())?;
    state.config.read().save(&dir)?;
    let _ = app.emit("settings:changed", keymap_payload(&state.config.read()));
    Ok(())
}

/// `{name: shortcut}` for the UI's in-app keys.
/// Also carries `hyper`: the Hyper Key's modifiers while it's on (labels show
/// them as ✦), else null.
pub fn keymap_payload(cfg: &Config) -> serde_json::Map<String, Value> {
    let mut m: serde_json::Map<String, Value> = cfg
        .keymap_resolved()
        .into_iter()
        .map(|(id, _, v)| (id.to_owned(), v))
        .collect();
    let hyper = cfg.hyper.enabled.then(|| {
        let mut mods = vec!["ctrl", "opt", "cmd"];
        if cfg.hyper.include_shift {
            mods.push("shift");
        }
        serde_json::json!({ "key": "", "modifiers": mods })
    });
    m.insert("hyper".into(), hyper.unwrap_or(Value::Null));
    m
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

/// Change the Hyper Key. Applies at once (key mapping + event tap); a problem
/// (usually missing Accessibility permission) is returned and also shown in Settings.
#[tauri::command]
pub async fn settings_set_hyper(
    app: AppHandle,
    enabled: bool,
    key: String,
    include_shift: bool,
    alone: String,
) -> Result<(), String> {
    if !crate::hyper::is_valid_key(&key) {
        return Err(format!("unknown Hyper Key {key:?}"));
    }
    if !crate::hyper::is_valid_alone(&alone) {
        return Err(format!("unknown option {alone:?}"));
    }
    let state = app.state::<AppState>();
    let hyper = {
        let mut cfg = state.config.write();
        cfg.hyper = crate::config::HyperConfig {
            enabled,
            key,
            include_shift,
            alone,
        };
        cfg.hyper.clone()
    };
    persist(&app, &state)?;
    tauri::async_runtime::spawn_blocking(move || crate::hyper::apply(&hyper))
        .await
        .map_err(|e| e.to_string())?
}

/// "Check for Updates" from the Settings window.
#[tauri::command]
pub fn settings_check_updates(app: AppHandle) {
    crate::updates::install_or_check(&app);
}

/// Show macOS's Accessibility prompt (for paste and the Hyper Key).
#[tauri::command]
pub fn settings_request_accessibility() {
    crate::platform::paste::request_trust();
}

fn edit_menu(app: &AppHandle) -> tauri::Result<tauri::menu::Menu<tauri::Wry>> {
    use tauri::menu::{Menu, PredefinedMenuItem, Submenu};
    let edit = Submenu::with_items(
        app,
        "Edit",
        true,
        &[
            &PredefinedMenuItem::undo(app, None)?,
            &PredefinedMenuItem::redo(app, None)?,
            &PredefinedMenuItem::separator(app)?,
            &PredefinedMenuItem::cut(app, None)?,
            &PredefinedMenuItem::copy(app, None)?,
            &PredefinedMenuItem::paste(app, None)?,
            &PredefinedMenuItem::select_all(app, None)?,
        ],
    )?;
    let app_menu = Submenu::with_items(
        app,
        "Headlamp",
        true,
        &[&PredefinedMenuItem::hide(app, None)?],
    )?;
    Menu::with_items(app, &[&app_menu, &edit])
}

/// ⌘W in the Settings window.
#[tauri::command]
pub fn settings_close(app: AppHandle) {
    if let Some(w) = app.get_webview_window(WINDOW) {
        let _ = w.close();
    }
    let _ = app.remove_menu();
}

#[tauri::command]
pub fn settings_extensions(state: State<'_, AppState>) -> Value {
    state.extensions.settings_extensions()
}

/// Save an extension's preferences (the extension restarts on its next use).
#[tauri::command]
pub async fn settings_save_extension_prefs(
    state: State<'_, AppState>,
    ext_id: String,
    values: serde_json::Map<String, Value>,
    clear: Vec<String>,
) -> Result<(), String> {
    state
        .extensions
        .settings_save_prefs(&ext_id, &values, &clear)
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
