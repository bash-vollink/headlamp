//! Script Commands ("script" provider): executable scripts in the user's
//! folders, described by Raycast-style header comments, as launcher commands.
//! User docs: docs/script-commands.md.
//!
//! - `meta.rs`   header parsing and argument checking (pure)
//! - `scan.rs`   finding scripts in folders
//! - `run.rs`    processes: interpreter, environment, capture, stop
//! - `ansi.rs`   terminal colors → spans
//! - `icons.rs`  script icons over `icon://localhost/script/…`
//! - `create.rs` new scripts from a template
//! - `cli.rs`    `headlamp script check|run`
//!
//! Never log arguments or output: they can hold passwords and private text.

pub mod ansi;
pub mod cli;
pub mod create;
pub mod icons;
pub mod meta;
pub mod run;
pub mod scan;

use crate::extensions::discovery::{self, WatchRoots};
use crate::extensions::gui::{GuiHost, NativeAction, NativeHandler, NativeUi};
use crate::platform::{clipboard, hud};
use crate::providers::{Item, Outcome, Provider, ProviderResult};
use crate::{panel, settings};
use ansi::Span;
use meta::{ArgKind, Argument, Mode, Script};
use parking_lot::{Condvar, Mutex, RwLock};
use run::{Exit, Process};
use serde::Serialize;
use serde_json::{Value, json};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock, Weak};
use std::time::{Duration, Instant};
use tauri::{AppHandle, Emitter};

const SOURCE: &str = "Script Commands";
const CREATE: &str = "__create";
/// Raycast refreshes the first ten inline scripts on their own.
pub const MAX_AUTO_REFRESH: usize = 10;
const INLINE_TIMEOUT: Duration = Duration::from_secs(60);
/// The output view shows at most this much (Copy Output copies everything kept).
const MAX_SHOWN: usize = 300 * 1024;

/// What the main search shows next to a script's row.
#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RowExtra {
    pub arguments: Vec<Argument>,
    /// Latest output of an inline script.
    pub output: Vec<Span>,
}

#[derive(Default)]
struct Loaded {
    scripts: Vec<Arc<Script>>,
    problems: Vec<scan::Problem>,
    items: Arc<Vec<Item>>,
}

/// Refresh state of an inline script.
struct Inline {
    output: Vec<Span>,
    busy: bool,
    /// None: only refreshed by hand.
    next: Option<Instant>,
}

pub struct ScriptsProvider {
    me: Weak<Self>,
    app: AppHandle,
    gui: Arc<GuiHost>,
    folders: RwLock<Vec<PathBuf>>,
    loaded: RwLock<Loaded>,
    /// Only one scan at a time, so an older one can't overwrite a newer one.
    scanning: Mutex<()>,
    inline: Mutex<HashMap<PathBuf, Inline>>,
    wake: Condvar,
    /// fullOutput runs in progress, so reopening the command shows them again.
    live: Mutex<HashMap<PathBuf, Arc<Live>>>,
    watcher: OnceLock<WatchRoots>,
    pub icons: icons::Icons,
}

impl ScriptsProvider {
    pub fn new(
        app: &AppHandle,
        gui: Arc<GuiHost>,
        folders: Vec<PathBuf>,
        cache_dir: PathBuf,
    ) -> Arc<Self> {
        Arc::new_cyclic(|me| Self {
            me: me.clone(),
            app: app.clone(),
            gui,
            folders: RwLock::new(folders),
            loaded: RwLock::default(),
            scanning: Mutex::new(()),
            inline: Mutex::default(),
            wake: Condvar::new(),
            live: Mutex::default(),
            watcher: OnceLock::new(),
            icons: icons::Icons::new(cache_dir),
        })
    }

    /// Settings changed the folder list.
    pub fn set_folders(&self, folders: Vec<PathBuf>) {
        if let Some(w) = self.watcher.get() {
            let old = self.folders.read();
            for f in folders.iter().filter(|f| !old.contains(f) && f.is_dir()) {
                w.add(f.clone());
            }
        }
        *self.folders.write() = folders;
        self.rescan();
    }

    /// Read every folder again. Blocks briefly; not for the main thread.
    pub fn rescan(&self) {
        let _one = self.scanning.lock();
        let t = Instant::now();
        let found = scan::scan(&self.folders.read().clone());
        let scripts: Vec<Arc<Script>> = found.scripts.into_iter().map(Arc::new).collect();
        let mut items: Vec<Item> = scripts.iter().map(|s| item(s)).collect();
        items.push(Item {
            id: CREATE.into(),
            title: "Create Script Command".into(),
            subtitle: Some("Turn a script into a command".into()),
            keywords: ["script", "new", "bash", "shell", "python", "applescript"]
                .map(String::from)
                .to_vec(),
            icon: Some("text:📜".into()),
            kind: "Command",
        });
        {
            let old = self.loaded.read();
            let mut inline = self.inline.lock();
            let mut kept = HashMap::new();
            let auto = scripts.iter().filter(|s| s.mode == Mode::Inline);
            for (i, s) in auto.enumerate() {
                let now = (i < MAX_AUTO_REFRESH).then(Instant::now);
                let entry = match inline.remove(&s.path) {
                    // Same header: keep the output and the timer.
                    Some(mut e) if old.scripts.contains(s) => {
                        e.next = now.map(|n| e.next.unwrap_or(n));
                        e
                    }
                    Some(e) => Inline { next: now, ..e },
                    None => Inline {
                        output: Vec::new(),
                        busy: false,
                        next: now,
                    },
                };
                kept.insert(s.path.clone(), entry);
            }
            *inline = kept;
        }
        log::info!(
            "scripts: {} loaded, {} with problems in {:?}",
            scripts.len(),
            found.problems.len(),
            t.elapsed()
        );
        *self.loaded.write() = Loaded {
            scripts,
            problems: found.problems,
            items: Arc::new(items),
        };
        self.wake.notify_all();
        let _ = self.app.emit("scripts:changed", ());
        self.refresh_search();
    }

    fn refresh_search(&self) {
        let _ = self.app.emit_to(panel::LABEL, "search:refresh", ());
    }

    pub fn find(&self, path: &Path) -> Option<Arc<Script>> {
        self.loaded
            .read()
            .scripts
            .iter()
            .find(|s| s.path == path)
            .cloned()
    }

    /// Arguments and inline output for a row of the main search.
    pub fn row_extra(&self, item_id: &str) -> Option<RowExtra> {
        let path = Path::new(item_id);
        let script = self.find(path)?;
        let output = match script.mode {
            Mode::Inline => self
                .inline
                .lock()
                .get(path)
                .map(|e| e.output.clone())
                .unwrap_or_default(),
            _ => Vec::new(),
        };
        Some(RowExtra {
            arguments: script.arguments.clone(),
            output,
        })
    }

    /// Scripts and problems for the Settings page.
    pub fn settings_list(&self) -> Value {
        let l = self.loaded.read();
        let mut inline = 0;
        let scripts: Vec<Value> = l
            .scripts
            .iter()
            .map(|s| {
                let mut notes = s.warnings.clone();
                if s.mode == Mode::Inline {
                    inline += 1;
                    if inline > MAX_AUTO_REFRESH {
                        notes.push(format!(
                            "only the first {MAX_AUTO_REFRESH} inline scripts refresh on their own; run this one to refresh it"
                        ));
                    }
                }
                json!({
                    "id": crate::providers::global_id("script", &s.path.to_string_lossy()),
                    "path": s.path,
                    "title": s.title,
                    "package": s.package,
                    "description": s.description,
                    "author": s.author,
                    "icon": icons::url(s),
                    "mode": s.mode,
                    "notes": notes,
                })
            })
            .collect();
        json!({ "scripts": scripts, "problems": l.problems })
    }

    // ---------- running ----------

    /// Run a script. `values`: what the user typed for its arguments, or None
    /// when nothing asked yet (a global hotkey), which shows a form if needed.
    fn launch(&self, path: &Path, values: Option<Vec<String>>) -> ProviderResult<Outcome> {
        let me = self.me.upgrade().ok_or("shutting down")?;
        let script = self
            .find(path)
            .ok_or_else(|| format!("{} isn't a loaded script", path.display()))?;
        let values = match values {
            None if !script.arguments.is_empty() => {
                let view = form(&script);
                let title = script.title.clone();
                let prompt = Arc::new(Prompt {
                    provider: me,
                    script,
                    argv: Mutex::default(),
                });
                self.gui.start_native(SOURCE, &title, prompt, view);
                return Ok(Outcome::KeepOpen);
            }
            v => v.unwrap_or_default(),
        };
        let argv = meta::argv(&script.arguments, &values)?;
        if script.needs_confirmation {
            let (view, title) = (confirmation(&script), script.title.clone());
            let prompt = Arc::new(Prompt {
                provider: me,
                script,
                argv: Mutex::new(argv),
            });
            self.gui.start_native(SOURCE, &title, prompt, view);
            return Ok(Outcome::KeepOpen);
        }
        Ok(me.run(script, argv))
    }

    fn run(self: &Arc<Self>, script: Arc<Script>, argv: Vec<String>) -> Outcome {
        match script.mode {
            Mode::FullOutput => {
                self.show_output(script, argv);
                Outcome::KeepOpen
            }
            Mode::Inline => {
                self.gui.end_session();
                self.toast("loading", format!("Refreshing {}…", script.title), None);
                let me = self.clone();
                std::thread::spawn(move || me.refresh_inline(&script.path, true, &argv));
                Outcome::KeepOpen
            }
            Mode::Compact => {
                self.gui.end_session();
                self.toast("loading", format!("Running {}…", script.title), None);
                let me = self.clone();
                std::thread::spawn(move || me.run_quietly(&script, &argv));
                Outcome::KeepOpen
            }
            Mode::Silent => {
                let me = self.clone();
                std::thread::spawn(move || {
                    // Close first: the script may type into or ask about the front app.
                    panel::hide(&me.app);
                    std::thread::sleep(Duration::from_millis(120));
                    me.run_quietly(&script, &argv);
                });
                Outcome::Hide
            }
        }
    }

    fn toast(&self, style: &str, title: impl Into<String>, message: Option<String>) {
        self.gui.toast(style, title, message, SOURCE);
    }

    /// Compact and silent scripts: run, then report the last line.
    fn run_quietly(&self, script: &Script, argv: &[String]) {
        let (exit, out, err) = run_to_end(script, argv, None);
        let last = last_line(&out);
        match exit {
            Exit::Ok if script.mode == Mode::Silent => {
                if let Some(l) = last {
                    self.report(true, l, None);
                }
            }
            Exit::Ok => self.report(true, last.unwrap_or_else(|| "Done".into()), None),
            Exit::Stopped => {}
            e => self.report(
                false,
                format!("{} failed", script.title),
                Some(failure(&e, last.or_else(|| last_line(&err)))),
            ),
        }
    }

    /// A toast in the panel if it's open, else a floating message.
    fn report(&self, ok: bool, title: String, message: Option<String>) {
        let gui = self.gui.clone();
        panel::on_main(&self.app, move |app| {
            if panel::is_visible(app) {
                gui.toast(
                    if ok { "success" } else { "failure" },
                    title,
                    message,
                    SOURCE,
                );
            } else {
                let text = match message {
                    Some(m) => format!("{title}: {m}"),
                    None => title,
                };
                hud::show(app, ok, &text);
            }
        });
    }

    fn refresh_inline(&self, path: &Path, by_hand: bool, argv: &[String]) {
        let Some(script) = self.find(path) else {
            return;
        };
        match self.inline.lock().get_mut(path) {
            Some(e) if !e.busy => e.busy = true,
            _ => return,
        }
        let (exit, out, err) = run_to_end(&script, argv, Some(INLINE_TIMEOUT));
        let ok = exit == Exit::Ok;
        let (output, error) = if ok {
            (ansi::spans(out.lines().next().unwrap_or_default()), None)
        } else {
            let why = failure(&exit, last_line(&out).or_else(|| last_line(&err)));
            let span = Span {
                text: why.clone(),
                fg: Some("#ff6363".into()),
                ..Default::default()
            };
            (vec![span], Some(why))
        };
        let changed = {
            let mut all = self.inline.lock();
            let Some(e) = all.get_mut(path) else { return };
            e.busy = false;
            if e.next.is_some() {
                e.next = script.refresh.map(|r| Instant::now() + r);
            }
            let changed = e.output != output;
            e.output = output;
            changed
        };
        self.wake.notify_all();
        if changed {
            self.refresh_search();
        }
        if by_hand {
            match error {
                None => self.toast("success", format!("{} refreshed", script.title), None),
                Some(why) => self.report(false, format!("{} failed", script.title), Some(why)),
            }
        }
    }

    /// Runs due inline scripts; sleeps until the next one is due.
    fn refresh_loop(self: Arc<Self>) {
        let mut all = self.inline.lock();
        loop {
            let now = Instant::now();
            let mut soonest = now + Duration::from_secs(3600);
            for (path, e) in all.iter().filter(|(_, e)| !e.busy) {
                let Some(next) = e.next else { continue };
                if next <= now {
                    let (me, path) = (self.clone(), path.clone());
                    std::thread::spawn(move || me.refresh_inline(&path, false, &blank(&me, &path)));
                    // It marks itself busy; look again shortly in case it can't.
                    soonest = soonest.min(now + Duration::from_secs(1));
                } else {
                    soonest = soonest.min(next);
                }
            }
            self.wake.wait_until(&mut all, soonest);
        }
    }

    // ---------- full output ----------

    fn show_output(self: &Arc<Self>, script: Arc<Script>, argv: Vec<String>) {
        let running = self.live.lock().get(&script.path).cloned();
        let (live, fresh) = match running {
            Some(l) => (l, false),
            None => {
                let l = Arc::new(Live {
                    provider: Arc::downgrade(self),
                    script: script.clone(),
                    argv,
                    process: OnceLock::new(),
                    state: Mutex::default(),
                });
                self.live.lock().insert(script.path.clone(), l.clone());
                (l, true)
            }
        };
        let handler = Arc::new(OutputView(live.clone()));
        let ui = self
            .gui
            .start_native(SOURCE, &script.title, handler, live.view());
        live.state.lock().ui = Some(ui);
        if !fresh {
            // It may have finished while the view opened.
            live.render();
        } else {
            let me = self.clone();
            std::thread::spawn(move || live.run(&me));
        }
    }
}

/// Arguments for an unattended refresh: all empty.
fn blank(me: &ScriptsProvider, path: &Path) -> Vec<String> {
    me.find(path)
        .map(|s| vec![String::new(); s.arguments.len()])
        .unwrap_or_default()
}

impl Provider for ScriptsProvider {
    fn id(&self) -> &'static str {
        "script"
    }

    fn start(&self, _app: &AppHandle) {
        let Some(me) = self.me.upgrade() else { return };
        std::thread::spawn(move || {
            let mut roots = me.folders.read().clone();
            roots.retain(|f| f.is_dir());
            let weak = me.me.clone();
            let watcher = discovery::watch(roots, move |_| {
                if let Some(me) = weak.upgrade() {
                    me.rescan();
                }
            });
            let _ = me.watcher.set(watcher);
            me.rescan();
            me.refresh_loop();
        });
    }

    fn catalog(&self) -> Option<Arc<Vec<Item>>> {
        Some(self.loaded.read().items.clone())
    }

    fn activate(&self, app: &AppHandle, item_id: &str) -> ProviderResult<Outcome> {
        if item_id == CREATE {
            settings::open_page(app, Some("scripts".into()));
            return Ok(Outcome::Hide);
        }
        self.launch(Path::new(item_id), None)
    }

    fn activate_with(
        &self,
        _app: &AppHandle,
        item_id: &str,
        arguments: Vec<String>,
    ) -> ProviderResult<Outcome> {
        self.launch(Path::new(item_id), Some(arguments))
    }
}

fn item(s: &Script) -> Item {
    let mut keywords = vec![s.package.clone()];
    if let Some(stem) = s.path.file_stem() {
        keywords.push(stem.to_string_lossy().replace(['-', '_'], " "));
    }
    Item {
        id: s.path.to_string_lossy().into_owned(),
        title: s.title.clone(),
        subtitle: Some(s.package.clone()),
        keywords,
        icon: Some(icons::url(s)),
        kind: "Script",
    }
}

fn run_to_end(
    script: &Script,
    argv: &[String],
    timeout: Option<Duration>,
) -> (Exit, String, String) {
    match run::start(script, argv, false) {
        Ok(r) => {
            let p = r.process.clone();
            let exit = r.wait(timeout, |_| {});
            log::debug!("scripts: {} ended: {exit:?}", script.path.display());
            (exit, p.stdout(), p.stderr())
        }
        Err(e) => {
            log::warn!("scripts: {} didn't start", script.path.display());
            (Exit::Failed(-1), String::new(), e)
        }
    }
}

/// The last line with something on it, without colors.
fn last_line(text: &str) -> Option<String> {
    ansi::plain(text)
        .lines()
        .rev()
        .map(str::trim)
        .find(|l| !l.is_empty())
        .map(|l| l.chars().take(300).collect())
}

fn failure(exit: &Exit, line: Option<String>) -> String {
    line.unwrap_or_else(|| describe(exit))
}

fn describe(exit: &Exit) -> String {
    match exit {
        Exit::Ok => "Finished".into(),
        Exit::Failed(-1) => "Didn't start".into(),
        Exit::Failed(c) => format!("Failed (exit code {c})"),
        Exit::Stopped => "Stopped".into(),
        Exit::TimedOut => format!("Stopped after {} seconds", INLINE_TIMEOUT.as_secs()),
    }
}

// ---------------------------------------------------------------- arguments and confirmation

fn form(s: &Script) -> Value {
    let fields: Vec<Value> = s
        .arguments
        .iter()
        .enumerate()
        .map(|(i, a)| {
            let title = if a.placeholder.is_empty() {
                format!("Argument {}", i + 1)
            } else {
                a.placeholder.clone()
            };
            let mut f = json!({ "id": format!("arg{i}"), "title": title, "required": !a.optional });
            f["type"] = json!(match a.kind {
                ArgKind::Text => "text",
                ArgKind::Password => "password",
                ArgKind::Dropdown => "dropdown",
            });
            if a.kind == ArgKind::Dropdown {
                let mut options: Vec<Value> = a
                    .options
                    .iter()
                    .map(|o| json!({ "value": o.value, "title": o.title }))
                    .collect();
                if a.optional {
                    options.insert(0, json!({ "value": "", "title": "None" }));
                }
                f["options"] = json!(options);
            }
            f
        })
        .collect();
    json!({
        "type": "form",
        "id": "arguments",
        "title": s.title,
        "fields": fields,
        "actions": [{ "id": "submit", "title": "Run Script" }],
    })
}

fn confirmation(s: &Script) -> Value {
    let what = s.description.as_deref().unwrap_or_default();
    // Titles are plain text; keep them from turning into markup.
    let esc = |t: &str| -> String {
        t.chars()
            .flat_map(|c| {
                c.is_ascii_punctuation()
                    .then_some('\\')
                    .into_iter()
                    .chain([c])
            })
            .collect()
    };
    json!({
        "type": "detail",
        "id": "confirm",
        "title": s.title,
        "markdown": format!("## Run {}?\n\n{}\n\nEnter runs it, Esc goes back.", esc(&s.title), esc(what)),
        "actions": [
            { "id": "confirm", "title": "Run Script" },
            { "id": "cancel", "title": "Cancel" },
        ],
    })
}

/// The argument form and the "are you sure" view.
struct Prompt {
    provider: Arc<ScriptsProvider>,
    script: Arc<Script>,
    /// Checked arguments, once there's only the confirmation left.
    argv: Mutex<Vec<String>>,
}

impl NativeHandler for Prompt {
    fn action(&self, ui: &NativeUi, a: &NativeAction) -> Result<(), String> {
        match a.action_id.as_str() {
            "submit" => {
                let values: Vec<String> = (0..self.script.arguments.len())
                    .map(|i| {
                        let v = a.form_values.get(&format!("arg{i}"));
                        v.and_then(Value::as_str).unwrap_or_default().to_owned()
                    })
                    .collect();
                let argv = meta::argv(&self.script.arguments, &values)?;
                if self.script.needs_confirmation {
                    *self.argv.lock() = argv;
                    ui.push(confirmation(&self.script));
                } else {
                    self.provider.run(self.script.clone(), argv);
                }
            }
            "confirm" => {
                let argv = std::mem::take(&mut *self.argv.lock());
                self.provider.run(self.script.clone(), argv);
            }
            "cancel" => ui.end(),
            other => return Err(format!("unknown action {other}")),
        }
        Ok(())
    }
}

// ---------------------------------------------------------------- the output view

/// One fullOutput run. It keeps going when its view closes; running the
/// command again meanwhile shows the same run.
struct Live {
    provider: Weak<ScriptsProvider>,
    script: Arc<Script>,
    argv: Vec<String>,
    process: OnceLock<Arc<Process>>,
    state: Mutex<LiveState>,
}

#[derive(Default)]
struct LiveState {
    ui: Option<NativeUi>,
    exit: Option<Exit>,
    /// The script couldn't start at all.
    error: Option<String>,
}

impl Live {
    fn output(&self) -> String {
        self.process.get().map(|p| p.stdout()).unwrap_or_default()
    }

    fn render(&self) {
        let ui = self.state.lock().ui.clone();
        if let Some(ui) = ui {
            ui.render(self.view());
        }
    }

    fn run(&self, provider: &ScriptsProvider) {
        let exit = match run::start(&self.script, &self.argv, true) {
            Ok(r) => {
                let _ = self.process.set(r.process.clone());
                let mut shown = 0;
                r.wait(None, |p| {
                    let len = p.output_len();
                    if len != shown {
                        shown = len;
                        self.render();
                    }
                })
            }
            Err(e) => {
                self.state.lock().error = Some(e);
                Exit::Failed(-1)
            }
        };
        provider.live.lock().remove(&self.script.path);
        let watched = {
            let mut s = self.state.lock();
            s.exit = Some(exit.clone());
            s.ui.as_ref().is_some_and(NativeUi::is_open)
        };
        if watched {
            self.render();
        } else if exit != Exit::Stopped {
            provider.report(
                exit == Exit::Ok,
                format!("{}: {}", self.script.title, describe(&exit)),
                None,
            );
        }
    }

    fn view(&self) -> Value {
        let text = self.output();
        let start = text.len().saturating_sub(MAX_SHOWN);
        let start = (start..text.len())
            .find(|i| text.is_char_boundary(*i))
            .unwrap_or(0);
        let state = self.state.lock();
        let running = state.exit.is_none();
        let mut actions = vec![
            json!({ "id": "copy", "title": "Copy Output", "shortcut": { "key": "c", "modifiers": ["cmd"] } }),
        ];
        if running {
            actions.push(json!({ "id": "stop", "title": "Stop Script", "shortcut": { "key": ".", "modifiers": ["cmd"] } }));
        } else {
            actions.push(json!({ "id": "again", "title": "Run Again", "shortcut": { "key": "r", "modifiers": ["cmd"] } }));
        }
        actions.push(json!({ "id": "edit", "title": "Edit Script", "shortcut": { "key": "e", "modifiers": ["cmd"] } }));
        json!({
            "type": "output",
            "id": "output",
            "title": self.script.title,
            "subtitle": state.exit.as_ref().map_or("Running…".into(), describe),
            "isLoading": running,
            "failed": state.exit.as_ref().is_some_and(|e| *e != Exit::Ok),
            "truncated": start > 0,
            "error": state.error,
            "output": ansi::spans(&text[start..]),
            "actions": actions,
        })
    }
}

struct OutputView(Arc<Live>);

impl NativeHandler for OutputView {
    fn action(&self, ui: &NativeUi, a: &NativeAction) -> Result<(), String> {
        let live = &self.0;
        match a.action_id.as_str() {
            "copy" => {
                clipboard::copy(ansi::plain(&live.output()).trim_end(), false);
                ui.toast("success", "Output copied", None);
            }
            "stop" => {
                if let Some(p) = live.process.get() {
                    p.stop();
                }
            }
            "again" => {
                let me = live.provider.upgrade().ok_or("shutting down")?;
                me.show_output(live.script.clone(), live.argv.clone());
            }
            "edit" => {
                open_in_editor(&live.script.path)?;
                ui.close_panel();
            }
            other => return Err(format!("unknown action {other}")),
        }
        Ok(())
    }

    fn ended(&self) {
        self.0.state.lock().ui = None;
    }
}

/// Open a script in the default text editor (`open` alone could run it in Terminal).
pub fn open_in_editor(path: &Path) -> Result<(), String> {
    std::process::Command::new("/usr/bin/open")
        .arg("-t")
        .arg(path)
        .spawn()
        .map(|_| ())
        .map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn last_line_skips_blanks_and_colors() {
        assert_eq!(
            last_line("one\n\u{1b}[32mtwo\u{1b}[0m \n\n").as_deref(),
            Some("two")
        );
        assert_eq!(last_line(" \n"), None);
        assert_eq!(failure(&Exit::Failed(3), None), "Failed (exit code 3)");
    }

    #[test]
    fn prompt_views_match_the_protocol() {
        let head = "# @raycast.schemaVersion 1\n# @raycast.title A *b*\n# @raycast.mode silent\n\
            # @raycast.argument1 {\"type\":\"dropdown\",\"placeholder\":\"p\",\"optional\":true,\"data\":[{\"title\":\"x\",\"value\":\"y\"}]}\n\
            # @raycast.argument2 {\"type\":\"password\",\"placeholder\":\"\"}";
        let meta::Parsed::Ok(s) = meta::parse(Path::new("/a/b.sh"), head) else {
            panic!()
        };
        let schema = crate::extensions::schema::schema();
        for view in [form(&s), confirmation(&s)] {
            schema.validate("View", &view).unwrap();
        }
    }
}
