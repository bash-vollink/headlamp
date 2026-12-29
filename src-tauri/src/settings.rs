//! Settings: the "Headlamp Settings" search item and the commands behind the
//! settings view (`src/components/SettingsView.tsx`). Every change is written
//! to config.json immediately and applied live (hotkeys re-register, keymap and
//! action overrides are pushed to the UI).

use serde::Serialize;
use serde_json::Value;
use std::sync::Arc;
use tauri::{AppHandle, Emitter, Manager, State};

use crate::config::{CLIPBOARD, Config, LAUNCHER};
use crate::platform::login_item::{self, State as LoginItem};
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
                        "start at login".into(),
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
                Item {
                    id: "ext-install".into(),
                    title: "Install Extension from Git".into(),
                    subtitle: Some("GitHub repository or git URL".into()),
                    keywords: vec![
                        "extension".into(),
                        "plugin".into(),
                        "github".into(),
                        "add".into(),
                    ],
                    icon: Some("text:🧩".into()),
                    kind: "Command",
                },
                Item {
                    id: "ext-create".into(),
                    title: "Create Extension".into(),
                    subtitle: Some("Start a new extension from a template".into()),
                    keywords: vec![
                        "extension".into(),
                        "plugin".into(),
                        "new".into(),
                        "scaffold".into(),
                        "template".into(),
                    ],
                    icon: Some("text:🛠️".into()),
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
        } else if item_id.starts_with("ext-") {
            open_page(app, Some(item_id.to_owned()));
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

/// Open the Settings window at a page ("general", "hotkeys", "shortcuts", "answers",
/// "scripts", "ext:<extension id>"). Any thread.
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
    file_search: FileSearchSettings,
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
pub struct FileSearchSettings {
    enabled: bool,
    fallback: bool,
    scopes: Vec<String>,
    exclude: Vec<String>,
    show_hidden: bool,
    max_results: usize,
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
        file_search: FileSearchSettings {
            enabled: cfg.file_search.enabled,
            fallback: cfg.file_search.fallback,
            scopes: cfg.file_search.scopes.clone(),
            exclude: cfg.file_search.exclude.clone(),
            show_hidden: cfg.file_search.show_hidden,
            max_results: cfg.file_search.max_results,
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

/// File search options. Folders must exist; blank lines are dropped.
#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub fn settings_set_file_search(
    app: AppHandle,
    state: State<'_, AppState>,
    enabled: bool,
    fallback: bool,
    scopes: Vec<String>,
    exclude: Vec<String>,
    show_hidden: bool,
    max_results: usize,
) -> Result<(), String> {
    let clean = |v: Vec<String>| -> Vec<String> {
        let mut out: Vec<String> = Vec::new();
        for s in v.into_iter().map(|s| s.trim().to_owned()) {
            if !s.is_empty() && !out.contains(&s) {
                out.push(s);
            }
        }
        out
    };
    let scopes = clean(scopes);
    let exclude = clean(exclude);
    if scopes.is_empty() {
        return Err("Add at least one folder to search (~ is your home folder)".into());
    }
    let home = crate::files::backend::home();
    for s in &scopes {
        if !crate::files::backend::expand(s, &home).is_dir() {
            return Err(format!("{s} isn't a folder"));
        }
    }
    if !(10..=500).contains(&max_results) {
        return Err("Results shown must be between 10 and 500".into());
    }
    let fs = {
        let mut cfg = state.config.write();
        cfg.file_search = crate::config::FileSearchConfig {
            enabled,
            fallback,
            scopes,
            exclude,
            show_hidden,
            max_results,
        };
        cfg.file_search.clone()
    };
    state.files.set_config(fs);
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

/// "Start at login" as macOS reports it.
#[tauri::command]
pub async fn settings_login_item() -> Result<LoginItem, String> {
    tauri::async_runtime::spawn_blocking(login_item::state)
        .await
        .map_err(|e| e.to_string())
}

/// Turn "Start at login" on or off; returns the resulting state.
#[tauri::command]
pub async fn settings_set_login_item(enabled: bool) -> Result<LoginItem, String> {
    tauri::async_runtime::spawn_blocking(move || login_item::set(enabled))
        .await
        .map_err(|e| e.to_string())?
}

/// Open System Settings → General → Login Items.
#[tauri::command]
pub fn settings_open_login_items() {
    login_item::open_system_settings();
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

// ------------------------------------------------- installing and creating extensions

/// The last repository fetched by `settings_ext_scan`, until it's installed or
/// replaced (its clone is deleted on drop).
static FETCHED: parking_lot::Mutex<Option<(u64, crate::extensions::install::Fetched)>> =
    parking_lot::Mutex::new(None);

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ScanResult {
    token: u64,
    url: String,
    commit: String,
    candidates: Vec<ScanCandidate>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ScanCandidate {
    #[serde(flatten)]
    candidate: crate::extensions::install::Candidate,
    /// Installing would replace an extension from somewhere else.
    conflict: Option<String>,
}

/// Clone a repository and list the extensions in it (Install from Git…).
#[tauri::command]
pub async fn settings_ext_scan(source: String) -> Result<ScanResult, String> {
    use crate::extensions::install;
    tauri::async_runtime::spawn_blocking(move || {
        let src = install::parse_source(source.trim(), None, None)?;
        let fetched = install::fetch(&src)?;
        let token = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos() as u64)
            .unwrap_or_default();
        let result = ScanResult {
            token,
            url: fetched.source.url.clone(),
            commit: fetched.commit.clone(),
            candidates: fetched
                .candidates
                .iter()
                .map(|c| ScanCandidate {
                    conflict: c
                        .id
                        .as_deref()
                        .and_then(|id| install::conflict(id, &fetched.source)),
                    candidate: c.clone(),
                })
                .collect(),
        };
        log::info!(
            "extensions: scanned {} ({} extension(s))",
            fetched.source.url,
            fetched.candidates.len()
        );
        *FETCHED.lock() = Some((token, fetched));
        Ok(result)
    })
    .await
    .map_err(|e| e.to_string())?
}

#[derive(Serialize)]
pub struct InstallResult {
    id: String,
    error: Option<String>,
}

/// Install the chosen extensions from the scanned repository.
#[tauri::command]
pub async fn settings_ext_install(
    state: State<'_, AppState>,
    token: u64,
    ids: Vec<String>,
    replace: bool,
) -> Result<Vec<InstallResult>, String> {
    use crate::extensions::install;
    let gui = state.extensions.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let fetched = match FETCHED.lock().take() {
            Some((t, f)) if t == token => f,
            other => {
                *FETCHED.lock() = other;
                return Err("That repository is no longer loaded. Fetch it again.".into());
            }
        };
        let results: Vec<InstallResult> = ids
            .iter()
            .map(|id| {
                let error = match install::conflict(id, &fetched.source).filter(|_| !replace) {
                    Some(why) => Some(why),
                    None => fetched.install(id).err(),
                };
                if let Some(e) = &error {
                    log::warn!("extensions: install {id} failed: {e}");
                } else {
                    log::info!("extensions: installed {id} from {}", fetched.source.url);
                }
                InstallResult {
                    id: id.clone(),
                    error,
                }
            })
            .collect();
        crate::extensions::reload_now(&gui, &ids);
        Ok(results)
    })
    .await
    .map_err(|e| e.to_string())?
}

/// Pull the newest commit of an extension installed from git. Returns a
/// sentence for the page ("Updated to abc123" / "Already up to date").
#[tauri::command]
pub async fn settings_ext_update(state: State<'_, AppState>, id: String) -> Result<String, String> {
    let gui = state.extensions.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let (_, rec, old) = crate::extensions::install::update(&id)?;
        let short = |c: &str| c.chars().take(7).collect::<String>();
        Ok(match old {
            Some(old) => {
                log::info!("extensions: updated {id}");
                crate::extensions::reload_now(&gui, std::slice::from_ref(&id));
                format!("Updated from {} to {}.", short(&old), short(&rec.commit))
            }
            None => format!("Already up to date ({}).", short(&rec.commit)),
        })
    })
    .await
    .map_err(|e| e.to_string())?
}

/// Uninstall an installed extension (delete its folder, or its link), or stop
/// loading a development folder (its files stay).
#[tauri::command]
pub async fn settings_ext_remove(
    app: AppHandle,
    state: State<'_, AppState>,
    id: String,
) -> Result<(), String> {
    let gui = state.extensions.clone();
    let ext = gui
        .runtime()
        .extensions()
        .iter()
        .find(|e| e.id() == id)
        .cloned()
        .ok_or_else(|| format!("{id} isn't loaded"))?;
    if ext.dev {
        let dir = ext.dir.clone();
        let before = state.config.read().extension_dev_paths.len();
        state.config.write().extension_dev_paths.retain(|p| {
            let p = crate::config::expand_tilde(p);
            p != dir && std::fs::canonicalize(&p).ok() != std::fs::canonicalize(&dir).ok()
        });
        if state.config.read().extension_dev_paths.len() == before {
            return Err(format!(
                "{} is inside a development folder listed in config.json (extension_dev_paths); remove it there",
                dir.display()
            ));
        }
        persist(&app, &state)?;
        let dev = state.config.read().expanded_dev_paths();
        crate::extensions::set_dev_paths(&gui, dev);
        return Ok(());
    }
    tauri::async_runtime::spawn_blocking(move || {
        crate::extensions::install::uninstall(&id)?;
        log::info!("extensions: uninstalled {id}");
        crate::extensions::reload_now(&gui, &[id]);
        Ok(())
    })
    .await
    .map_err(|e| e.to_string())?
}

/// Where Create Extension suggests putting new extensions.
#[tauri::command]
pub fn settings_ext_default_parent() -> String {
    let home = std::env::var("HOME").unwrap_or_default();
    for d in ["Code", "Developer", "Projects", "src"] {
        if std::path::Path::new(&home).join(d).is_dir() {
            return format!("~/{d}");
        }
    }
    "~".into()
}

#[derive(Serialize)]
pub struct Created {
    dir: String,
    id: String,
    note: String,
}

/// Create Extension…: scaffold into `<parent>/<id>`, then load it as a
/// development folder (it reloads as the user edits it).
#[tauri::command]
pub async fn settings_ext_create(
    app: AppHandle,
    state: State<'_, AppState>,
    parent: String,
    name: String,
    id: String,
    lang: String,
) -> Result<Created, String> {
    use crate::extensions::scaffold;
    let lang = scaffold::Lang::parse(&lang).ok_or("Pick TypeScript or Python")?;
    let id = if id.trim().is_empty() {
        scaffold::slug(&name)
    } else {
        id.trim().to_owned()
    };
    if gui_has(&state, &id) {
        return Err(format!("An extension with the id “{id}” is already loaded"));
    }
    let parent_path = crate::config::expand_tilde(parent.trim());
    if !parent_path.is_dir() {
        return Err(format!("{} isn't a folder", parent_path.display()));
    }
    let dir = parent_path.join(&id);
    let opts = scaffold::Options {
        description: format!("{}: a Headlamp extension.", name.trim()),
        name: name.trim().to_owned(),
        id: id.clone(),
        lang,
        git: true,
    };
    let d = dir.clone();
    let note = tauri::async_runtime::spawn_blocking(move || scaffold::create(&d, &opts))
        .await
        .map_err(|e| e.to_string())??;
    let shown = {
        let home = std::env::var("HOME").unwrap_or_default();
        let s = dir.to_string_lossy().into_owned();
        match s.strip_prefix(&home) {
            Some(rest) if !home.is_empty() => format!("~{rest}"),
            _ => s,
        }
    };
    log::info!("extensions: created {id}");
    state.config.write().extension_dev_paths.push(shown.clone());
    persist(&app, &state)?;
    let dev = state.config.read().expanded_dev_paths();
    crate::extensions::set_dev_paths(&state.extensions, dev);
    Ok(Created {
        dir: shown,
        id,
        note,
    })
}

fn gui_has(state: &AppState, id: &str) -> bool {
    state
        .extensions
        .runtime()
        .extensions()
        .iter()
        .any(|e| e.id() == id)
}

/// Show a folder in Finder.
#[tauri::command]
pub fn settings_reveal(path: String) {
    let p = crate::config::expand_tilde(&path);
    let _ = std::process::Command::new("/usr/bin/open").arg(p).spawn();
}

// ------------------------------------------------- script commands

#[derive(Serialize)]
pub struct ScriptSettings {
    folders: Vec<String>,
    #[serde(flatten)]
    list: Value,
}

/// Script folders, the scripts in them and the ones that didn't load.
#[tauri::command]
pub fn settings_scripts(state: State<'_, AppState>) -> ScriptSettings {
    let mut list = state.scripts.settings_list();
    let cfg = state.config.read();
    for s in list["scripts"].as_array_mut().into_iter().flatten() {
        let hotkey = s["id"].as_str().and_then(|id| cfg.global_hotkey(id));
        s["hotkey"] = serde_json::json!(hotkey);
    }
    ScriptSettings {
        folders: cfg.scripts.folders.clone(),
        list,
    }
}

/// Replace the script folders and load them. New folders must exist.
#[tauri::command]
pub async fn settings_set_script_folders(
    app: AppHandle,
    state: State<'_, AppState>,
    folders: Vec<String>,
) -> Result<(), String> {
    let before = state.config.read().scripts.folders.clone();
    let mut clean: Vec<String> = Vec::new();
    for f in &folders {
        let f = f.trim();
        let f = if f.len() > 1 {
            f.trim_end_matches('/')
        } else {
            f
        };
        if f.is_empty() || clean.iter().any(|c| c == f) {
            continue;
        }
        if !before.iter().any(|b| b == f) {
            check_script_folder(f)?;
        }
        clean.push(f.to_owned());
    }
    save_script_folders(&app, &state, clean).await
}

fn check_script_folder(folder: &str) -> Result<(), String> {
    let path = crate::config::expand_tilde(folder);
    let home = std::env::var_os("HOME").map(std::path::PathBuf::from);
    if folder == "~" || path.parent().is_none() || Some(&path) == home.as_ref() {
        return Err("Pick a folder just for scripts, not your whole home folder or disk".into());
    }
    if !path.is_absolute() {
        return Err(format!("{folder} must start with / or ~/"));
    }
    if !path.is_dir() {
        return Err(format!("{folder} isn't a folder"));
    }
    Ok(())
}

async fn save_script_folders(
    app: &AppHandle,
    state: &AppState,
    folders: Vec<String>,
) -> Result<(), String> {
    let expanded = {
        let mut cfg = state.config.write();
        cfg.scripts.folders = folders;
        cfg.expanded_script_folders()
    };
    persist(app, state)?;
    let scripts = state.scripts.clone();
    tauri::async_runtime::spawn_blocking(move || scripts.set_folders(expanded))
        .await
        .map_err(|e| e.to_string())
}

/// The system folder picker. None if cancelled.
#[tauri::command]
pub async fn settings_pick_folder(app: AppHandle) -> Result<Option<String>, String> {
    use tauri_plugin_dialog::DialogExt;
    tauri::async_runtime::spawn_blocking(move || {
        let mut dialog = app.dialog().file();
        if let Some(w) = app.get_webview_window(WINDOW) {
            dialog = dialog.set_parent(&w);
        }
        dialog
            .blocking_pick_folder()
            .and_then(|p| p.into_path().ok())
            .map(|p| shorten_home(&p.to_string_lossy()))
    })
    .await
    .map_err(|e| e.to_string())
}

fn shorten_home(path: &str) -> String {
    let home = std::env::var("HOME").unwrap_or_default();
    match path.strip_prefix(&home) {
        Some(rest) if !home.is_empty() && rest.starts_with('/') => format!("~{rest}"),
        _ => path.to_owned(),
    }
}

/// Create Script Command: write a template into `folder` (added to the script
/// folders if it's new) and return its path.
#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub async fn settings_create_script(
    app: AppHandle,
    state: State<'_, AppState>,
    folder: String,
    title: String,
    lang: String,
    mode: String,
    icon: String,
    argument: bool,
) -> Result<String, String> {
    let folder = folder.trim().trim_end_matches('/').to_owned();
    let dir = crate::config::expand_tilde(&folder);
    let mut folders = state.config.read().scripts.folders.clone();
    let covered = folders
        .iter()
        .any(|f| dir.starts_with(crate::config::expand_tilde(f)));
    if !covered {
        if folder == "~" || !dir.is_absolute() {
            return Err("Pick a folder for scripts, like ~/scripts".into());
        }
        std::fs::create_dir_all(&dir).map_err(|e| format!("{folder}: {e}"))?;
        check_script_folder(&folder)?;
    }
    let path = crate::scripts::create::create(
        &dir,
        &crate::scripts::create::Options {
            title: &title,
            lang: &lang,
            mode: &mode,
            icon: &icon,
            argument,
        },
    )?;
    if !covered {
        folders.push(folder);
    }
    save_script_folders(&app, &state, folders).await?;
    Ok(path.to_string_lossy().into_owned())
}

/// Edit a script (or one with a problem), or show it in Finder.
#[tauri::command]
pub fn settings_open_script(path: String, reveal: bool) -> Result<(), String> {
    let p = std::path::Path::new(&path);
    if !p.exists() {
        return Err(format!("{path} no longer exists"));
    }
    if reveal {
        crate::files::os::reveal(p)
    } else {
        crate::scripts::open_in_editor(p)
    }
}
