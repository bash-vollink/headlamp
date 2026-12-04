//! `headlamp ext …`: test and validate extensions without the GUI.
//!
//!   headlamp ext validate <dir>...            check headlamp.json against the schema
//!   headlamp ext test <dir> [--script f.json] [--verbose]
//!                                             run an extension, validate every message, print the transcript
//!   headlamp ext install <dir> [--link] [--force]
//!                                             copy (or symlink) into the installed extensions folder
//!   headlamp ext install <owner/repo | git URL>[#ref] [--path p] [--only ids | --all]
//!                                             install from a git repository (see install.rs)
//!   headlamp ext update|uninstall|list, headlamp ext new <dir> (scaffold.rs)
//!
//! The harness uses the same runtime/process code as the app, with a `Host`
//! that records effects instead of performing them (nothing touches your real
//! clipboard, Keychain or browser). Concealed clipboard text, secret
//! preferences, secrets and password form fields are redacted in the output.

use super::host::{ClipboardRequest, Host, Problem, UiEvent};
use super::install;
use super::manifest::{self, Extension};
use super::rpc::RpcError;
use super::runtime::Runtime;
use parking_lot::Mutex;
use serde_json::{Map, Value, json};
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

const USAGE: &str = "usage:
  headlamp ext new <dir> [--name \"My Tool\"] [--id my-tool] [--lang ts|python]
  headlamp ext validate <dir>...
  headlamp ext test <dir> [--script <file.json>] [--verbose]
  headlamp ext install <dir> [--link] [--force]
  headlamp ext install <owner/repo | git URL>[#ref] [--ref <ref>] [--path <folder>] [--only <id,…> | --all] [--force]
  headlamp ext update <id>... | --all
  headlamp ext uninstall <id>...
  headlamp ext list

test: without --script, uses <dir>/test/harness.json if present, else runs every command once.
See docs/extensions/testing.md.";

pub fn cli(args: &[String]) -> i32 {
    let Some(sub) = args.first() else {
        eprintln!("{USAGE}");
        return 2;
    };
    let rest = &args[1..];
    match sub.as_str() {
        "validate" => validate(rest),
        "test" => test(rest),
        "install" => install(rest),
        "update" => update(rest),
        "uninstall" => uninstall(rest),
        "list" => list(rest),
        "new" => super::scaffold::cli(rest),
        "help" | "--help" | "-h" => {
            println!("{USAGE}");
            0
        }
        other => {
            eprintln!("unknown subcommand {other:?}\n{USAGE}");
            2
        }
    }
}

fn validate(args: &[String]) -> i32 {
    if args.is_empty() {
        eprintln!("{USAGE}");
        return 2;
    }
    let mut failed = 0;
    for a in args {
        let dir = PathBuf::from(a);
        match manifest::load(&dir, true) {
            Ok(ext) => {
                let m = &ext.manifest;
                println!(
                    "✓ {} {} ({}): {} command(s), {} preference(s), capabilities: [{}]",
                    m.id,
                    m.version,
                    dir.display(),
                    m.commands.len(),
                    m.preferences.len(),
                    m.capabilities.join(", ")
                );
                if !m.run.command.contains('/')
                    && crate::platform::shellenv::which(
                        &m.run.command,
                        crate::platform::shellenv::login_path(),
                    )
                    .is_none()
                {
                    println!("  warning: `{}` is not on your PATH", m.run.command);
                }
            }
            Err(errs) => {
                failed += 1;
                println!("✗ {}", dir.display());
                for e in errs {
                    println!("  - {e}");
                }
            }
        }
    }
    if failed > 0 { 1 } else { 0 }
}

fn flag<'a>(args: &'a [String], name: &str) -> Option<&'a str> {
    args.iter()
        .position(|a| a == name)
        .and_then(|i| args.get(i + 1))
        .map(String::as_str)
}

/// Positional arguments (skipping flags and the values of `--ref/--path/--only/--id/--name/--lang/--script`).
fn positional(args: &[String]) -> Vec<&str> {
    let mut out = Vec::new();
    let mut skip = false;
    for a in args {
        if skip {
            skip = false;
        } else if matches!(
            a.as_str(),
            "--ref" | "--path" | "--only" | "--id" | "--name" | "--lang" | "--script"
        ) {
            skip = true;
        } else if !a.starts_with("--") {
            out.push(a.as_str());
        }
    }
    out
}

fn short(commit: &str) -> &str {
    &commit[..12.min(commit.len())]
}

fn install(args: &[String]) -> i32 {
    let Some(&src) = positional(args).first() else {
        eprintln!("{USAGE}");
        return 2;
    };
    let link = args.iter().any(|a| a == "--link");
    let force = args.iter().any(|a| a == "--force");
    if Path::new(src).is_dir() {
        return install_local(src, link, force);
    }
    if link {
        eprintln!("✗ --link only works with a local folder");
        return 2;
    }
    let source = match install::parse_source(src, flag(args, "--ref"), flag(args, "--path")) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("✗ {e}");
            return 2;
        }
    };
    println!(
        "fetching {}{} …",
        source.url,
        source
            .git_ref
            .as_deref()
            .map(|r| format!(" ({r})"))
            .unwrap_or_default()
    );
    let fetched = match install::fetch(&source) {
        Ok(f) => f,
        Err(e) => {
            eprintln!("✗ {e}");
            return 1;
        }
    };
    for c in fetched.candidates.iter().filter(|c| !c.errors.is_empty()) {
        eprintln!(
            "  ! {} ({}): invalid: {}",
            c.id.as_deref().unwrap_or("?"),
            if c.folder.is_empty() { "." } else { &c.folder },
            c.errors.join("; ")
        );
    }
    let valid: Vec<&install::Candidate> = fetched
        .candidates
        .iter()
        .filter(|c| c.errors.is_empty())
        .collect();
    let chosen: Vec<String> = if let Some(only) = flag(args, "--only") {
        only.split(',')
            .map(|s| s.trim().to_owned())
            .filter(|s| !s.is_empty())
            .collect()
    } else if valid.len() == 1 || args.iter().any(|a| a == "--all") {
        valid.iter().filter_map(|c| c.id.clone()).collect()
    } else {
        println!("{} extensions in this repository:", valid.len());
        for c in &valid {
            println!(
                "  {:<24} {} {}  ({})",
                c.id.as_deref().unwrap_or("?"),
                c.name.as_deref().unwrap_or(""),
                c.version.as_deref().unwrap_or(""),
                c.folder
            );
        }
        println!("pick with --only <id>[,<id>…] or install all with --all");
        return if valid.is_empty() { 1 } else { 2 };
    };
    let mut failed = 0;
    for id in &chosen {
        if let Some(why) = install::conflict(id, &source).filter(|_| !force) {
            eprintln!("✗ {why} (use --force to replace it)");
            failed += 1;
            continue;
        }
        match fetched.install(id) {
            Ok(dest) => println!(
                "✓ installed {id} → {} ({})",
                dest.display(),
                short(&fetched.commit)
            ),
            Err(e) => {
                eprintln!("✗ {id}: {e}");
                failed += 1;
            }
        }
    }
    i32::from(failed > 0)
}

fn install_local(src: &str, link: bool, force: bool) -> i32 {
    let src = match std::fs::canonicalize(src) {
        Ok(p) => p,
        Err(e) => {
            eprintln!("✗ {src}: {e}");
            return 1;
        }
    };
    let ext = match manifest::load(&src, false) {
        Ok(e) => e,
        Err(errs) => {
            eprintln!("✗ invalid extension:\n  - {}", errs.join("\n  - "));
            return 1;
        }
    };
    let dest = super::discovery::installed_dir().join(ext.id());
    if (dest.exists() || dest.is_symlink()) && !force {
        eprintln!(
            "✗ {} already exists (use --force to replace)",
            dest.display()
        );
        return 1;
    }
    let res = if link {
        let _ = if dest.is_symlink() || dest.is_file() {
            std::fs::remove_file(&dest)
        } else {
            std::fs::remove_dir_all(&dest)
        };
        let _ = std::fs::create_dir_all(dest.parent().unwrap());
        std::os::unix::fs::symlink(&src, &dest).map_err(|e| e.to_string())
    } else {
        install::install_folder(&src, ext.id(), None).map(|_| ())
    };
    match res {
        Ok(()) => {
            println!(
                "✓ installed {} → {}{}",
                ext.id(),
                dest.display(),
                if link { " (symlink)" } else { "" }
            );
            0
        }
        Err(e) => {
            eprintln!("✗ install failed: {e}");
            1
        }
    }
}

fn update(args: &[String]) -> i32 {
    let mut ids: Vec<String> = positional(args).iter().map(|s| (*s).to_owned()).collect();
    if ids.is_empty() {
        if !args.iter().any(|a| a == "--all") {
            eprintln!("{USAGE}");
            return 2;
        }
        let dir = super::discovery::installed_dir();
        ids = std::fs::read_dir(&dir)
            .into_iter()
            .flatten()
            .flatten()
            .filter(|e| install::source_of(&e.path()).is_some())
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .collect();
        ids.sort();
        if ids.is_empty() {
            println!("no extensions installed from git");
            return 0;
        }
    }
    let mut failed = 0;
    for id in ids {
        match install::update(&id) {
            Ok((_, rec, Some(old))) => {
                println!("✓ {id}: updated {} → {}", short(&old), short(&rec.commit))
            }
            Ok((_, rec, None)) => println!("✓ {id}: up to date ({})", short(&rec.commit)),
            Err(e) => {
                eprintln!("✗ {id}: {e}");
                failed += 1;
            }
        }
    }
    i32::from(failed > 0)
}

fn uninstall(args: &[String]) -> i32 {
    let ids = positional(args);
    if ids.is_empty() {
        eprintln!("{USAGE}");
        return 2;
    }
    let mut failed = 0;
    for id in ids {
        match install::uninstall(id) {
            Ok(()) => println!("✓ removed {id}"),
            Err(e) => {
                eprintln!("✗ {e}");
                failed += 1;
            }
        }
    }
    i32::from(failed > 0)
}

fn list(_args: &[String]) -> i32 {
    let dir = super::discovery::installed_dir();
    let mut rows: Vec<_> = std::fs::read_dir(&dir)
        .into_iter()
        .flatten()
        .flatten()
        .collect();
    rows.sort_by_key(|e| e.file_name());
    println!("installed in {}:", dir.display());
    for e in rows {
        let p = e.path();
        let name = e.file_name().to_string_lossy().into_owned();
        if name.starts_with('.') {
            continue;
        }
        let ver = manifest::load(&p, false)
            .map(|x| x.manifest.version)
            .unwrap_or_else(|_| "invalid".into());
        let from = if p.is_symlink() {
            format!(
                "→ {}",
                std::fs::read_link(&p)
                    .map(|l| l.display().to_string())
                    .unwrap_or_default()
            )
        } else if let Some(r) = install::source_of(&p) {
            format!(
                "{}{}{} @ {}",
                r.source.url,
                r.source
                    .git_ref
                    .as_deref()
                    .map(|x| format!("#{x}"))
                    .unwrap_or_default(),
                if r.folder.is_empty() {
                    String::new()
                } else {
                    format!(" ({})", r.folder)
                },
                short(&r.commit)
            )
        } else {
            "local copy".into()
        };
        println!("  {name:<24} {ver:<10} {from}");
    }
    0
}

// ---------------------------------------------------------------- test

struct Recorded {
    method: String,
    params: Value,
}

struct HarnessHost {
    verbose: bool,
    started: Instant,
    messages: Mutex<Vec<Recorded>>,
    storage: Mutex<Map<String, Value>>,
    secrets: Mutex<Map<String, Value>>,
    prefs: Map<String, Value>,
    secret_prefs: HashSet<String>,
    /// Ids of pending secrets/get requests (their results are redacted).
    secret_gets: Mutex<HashSet<String>>,
    /// Password field ids of the most recent form (redacted in action/run).
    password_fields: Mutex<HashSet<String>>,
    problems: AtomicUsize,
    support: PathBuf,
}

impl HarnessHost {
    fn out(&self, s: impl AsRef<str>) {
        println!(
            "[{:>6.0}ms] {}",
            self.started.elapsed().as_secs_f64() * 1000.0,
            s.as_ref()
        );
    }

    fn fail(&self, s: impl AsRef<str>) {
        self.problems.fetch_add(1, Ordering::SeqCst);
        self.out(format!("✗ {}", s.as_ref()));
    }

    fn redact(&self, v: &mut Value) {
        let method = v
            .get("method")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_owned();
        let id = v.get("id").map(Value::to_string);
        if method == "secrets/get" {
            if let Some(id) = &id {
                self.secret_gets.lock().insert(id.clone());
            }
        } else if method.is_empty() {
            if let (Some(id), Some(result)) = (&id, v.get_mut("result"))
                && self.secret_gets.lock().remove(id)
                && result.get("value").is_some_and(|x| !x.is_null())
            {
                result["value"] = json!("<secret>");
            }
            return;
        }
        let Some(params) = v.get_mut("params") else {
            return;
        };
        match method.as_str() {
            "clipboard/copy" | "clipboard/paste"
                if params.get("concealed") == Some(&json!(true)) =>
            {
                let n = params["text"]
                    .as_str()
                    .map(|s| s.chars().count())
                    .unwrap_or(0);
                params["text"] = json!(format!("<concealed: {n} chars>"));
            }
            "secrets/set" => params["value"] = json!("<secret>"),
            "initialize" => {
                if let Some(p) = params.get_mut("preferences").and_then(Value::as_object_mut) {
                    for (k, val) in p.iter_mut() {
                        if self.secret_prefs.contains(k) {
                            *val = json!("<secret>");
                        }
                    }
                }
            }
            "action/run" => {
                let pw = self.password_fields.lock();
                if let Some(f) = params.get_mut("formValues").and_then(Value::as_object_mut) {
                    for (k, val) in f.iter_mut() {
                        if pw.contains(k) {
                            *val = json!("<password>");
                        }
                    }
                }
            }
            "ui/render" | "ui/push" => {
                // Remember password fields so the following submit is redacted.
                if let Some(fields) = params.pointer("/view/fields").and_then(Value::as_array) {
                    let mut pw = self.password_fields.lock();
                    pw.clear();
                    for f in fields {
                        if f["type"] == "password"
                            && let Some(id) = f["id"].as_str()
                        {
                            pw.insert(id.to_owned());
                        }
                    }
                }
                summarize_items(params);
            }
            _ => {}
        }
    }

    fn wait_for(
        &self,
        cursor: &mut usize,
        method: &str,
        path: Option<&str>,
        equals: Option<&Value>,
        contains: Option<&str>,
        timeout: Duration,
    ) -> bool {
        let deadline = Instant::now() + timeout;
        loop {
            {
                let msgs = self.messages.lock();
                for (i, m) in msgs.iter().enumerate().skip(*cursor) {
                    if m.method != method {
                        continue;
                    }
                    if let Some(p) = path {
                        let got = m.params.pointer(p);
                        if let Some(want) = equals {
                            if got != Some(want) {
                                continue;
                            }
                        } else if got.is_none() {
                            continue;
                        }
                    }
                    if let Some(c) = contains
                        && !m.params.to_string().contains(c)
                    {
                        continue;
                    }
                    *cursor = i + 1;
                    return true;
                }
            }
            if Instant::now() > deadline {
                return false;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
    }
}

/// In transcripts, show long item lists as a count plus the first few titles.
fn summarize_items(params: &mut Value) {
    if let Some(items) = params
        .pointer_mut("/view/items")
        .and_then(Value::as_array_mut)
        && items.len() > 3
    {
        let n = items.len();
        items.truncate(3);
        items.push(json!(format!("… {} more items", n - 3)));
    }
}

impl Host for HarnessHost {
    fn ui(&self, _ext: &Extension, event: UiEvent) {
        if let UiEvent::ClosePanel = event {
            self.out("  (panel would close)");
        }
    }
    fn clipboard(&self, _ext: &Extension, req: ClipboardRequest) -> Result<(), RpcError> {
        self.out(format!(
            "  effect: {} {} chars{}{}",
            if req.paste { "paste" } else { "copy" },
            req.text.chars().count(),
            if req.concealed { ", concealed" } else { "" },
            req.clear_after_ms
                .map(|ms| format!(", clears after {ms} ms"))
                .unwrap_or_default()
        ));
        Ok(())
    }
    fn open(
        &self,
        _ext: &Extension,
        target: &str,
        application: Option<&str>,
        background: bool,
    ) -> Result<(), RpcError> {
        self.out(format!(
            "  effect: open {target}{}{}",
            application
                .map(|a| format!(" with {a}"))
                .unwrap_or_default(),
            if background { " (background)" } else { "" }
        ));
        Ok(())
    }
    fn storage_get(&self, _: &Extension, key: &str) -> Result<Value, RpcError> {
        Ok(self.storage.lock().get(key).cloned().unwrap_or(Value::Null))
    }
    fn storage_set(&self, _: &Extension, key: &str, value: Value) -> Result<(), RpcError> {
        self.storage.lock().insert(key.into(), value);
        Ok(())
    }
    fn storage_delete(&self, _: &Extension, key: &str) -> Result<(), RpcError> {
        self.storage.lock().remove(key);
        Ok(())
    }
    fn secret_get(&self, _: &Extension, key: &str) -> Result<Option<String>, RpcError> {
        Ok(self
            .secrets
            .lock()
            .get(key)
            .and_then(Value::as_str)
            .map(str::to_owned))
    }
    fn secret_set(&self, _: &Extension, key: &str, value: &str) -> Result<(), RpcError> {
        self.secrets.lock().insert(key.into(), json!(value));
        Ok(())
    }
    fn secret_delete(&self, _: &Extension, key: &str) -> Result<(), RpcError> {
        self.secrets.lock().remove(key);
        Ok(())
    }
    fn preferences(&self, ext: &Extension) -> Map<String, Value> {
        let mut out = Map::new();
        for p in &ext.manifest.preferences {
            if let Some(v) = self.prefs.get(&p.id).cloned().or_else(|| p.default.clone()) {
                out.insert(p.id.clone(), v);
            }
        }
        out
    }
    fn support_dir(&self, _: &Extension) -> PathBuf {
        self.support.clone()
    }
    fn log_file(&self, _: &Extension) -> Option<PathBuf> {
        None
    }
    fn on_stderr(&self, _: &Extension, line: &str) {
        self.out(format!("  stderr: {line}"));
    }
    fn on_problem(&self, _: &Extension, problem: Problem) {
        match problem {
            Problem::InvalidMessage(m) => self.fail(format!("invalid message: {m}")),
            Problem::Capability(m) => self.fail(format!("capability: {m}")),
            Problem::Exited(m) => self.fail(format!("process exited unexpectedly: {m}")),
        }
    }
    fn on_traffic(&self, _: &Extension, dir: char, line: &str) {
        let mut v: Value = match serde_json::from_str(line) {
            Ok(v) => v,
            Err(_) => {
                self.out(format!("{} {line}", if dir == '<' { "←" } else { "→" }));
                return;
            }
        };
        if dir == '<'
            && let Some(m) = v.get("method").and_then(Value::as_str)
        {
            self.messages.lock().push(Recorded {
                method: m.to_owned(),
                params: v.get("params").cloned().unwrap_or(json!({})),
            });
        }
        self.redact(&mut v);
        let label = match (v.get("method").and_then(Value::as_str), v.get("id")) {
            (Some(m), _) => m.to_owned(),
            (None, Some(id)) if v.get("error").is_some() => format!("error (id {id})"),
            (None, Some(id)) => format!("result (id {id})"),
            _ => "?".into(),
        };
        let body = v
            .get("params")
            .or_else(|| v.get("result"))
            .or_else(|| v.get("error"))
            .cloned()
            .unwrap_or(json!({}));
        let mut text = body.to_string();
        if !self.verbose && text.chars().count() > 400 {
            text = text.chars().take(400).collect::<String>() + "…";
        }
        self.out(format!(
            "{} {label} {text}",
            if dir == '<' { "←" } else { "→" }
        ));
    }
    fn is_busy(&self, _: &str) -> bool {
        true
    }
}

fn test(args: &[String]) -> i32 {
    let mut dir = None;
    let mut script_path = None;
    let mut verbose = false;
    let mut it = args.iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "--script" => script_path = it.next().cloned(),
            "--verbose" | "-v" => verbose = true,
            _ => dir = Some(a.clone()),
        }
    }
    let Some(dir) = dir else {
        eprintln!("{USAGE}");
        return 2;
    };
    let dir = std::fs::canonicalize(&dir).unwrap_or_else(|_| PathBuf::from(&dir));
    let ext = match manifest::load(&dir, true) {
        Ok(e) => e,
        Err(errs) => {
            println!("✗ invalid manifest:\n  - {}", errs.join("\n  - "));
            return 1;
        }
    };
    let script_path = script_path.map(PathBuf::from).or_else(|| {
        let p = dir.join("test/harness.json");
        p.is_file().then_some(p)
    });
    let script: Value = match &script_path {
        Some(p) => match std::fs::read_to_string(p)
            .map_err(|e| e.to_string())
            .and_then(|t| serde_json::from_str(&t).map_err(|e| e.to_string()))
        {
            Ok(v) => v,
            Err(e) => {
                println!("✗ can't read script {}: {e}", p.display());
                return 1;
            }
        },
        None => default_script(&ext),
    };
    if let Some(env) = script.get("env").and_then(Value::as_object) {
        for (k, v) in env {
            // Safe: single-threaded at this point (no extension threads yet).
            unsafe { std::env::set_var(k, v.as_str().unwrap_or_default()) };
        }
    }
    println!(
        "headlamp ext test: {} {} ({})",
        ext.manifest.id,
        ext.manifest.version,
        dir.display()
    );
    println!(
        "script: {}",
        script_path
            .as_ref()
            .map(|p| p.display().to_string())
            .unwrap_or_else(|| "default (run every command)".into())
    );

    let support = std::env::temp_dir().join("headlamp-harness").join(ext.id());
    let host = Arc::new(HarnessHost {
        verbose,
        started: Instant::now(),
        messages: Mutex::new(Vec::new()),
        storage: Mutex::new(
            script
                .get("storage")
                .and_then(Value::as_object)
                .cloned()
                .unwrap_or_default(),
        ),
        secrets: Mutex::new(
            script
                .get("secrets")
                .and_then(Value::as_object)
                .cloned()
                .unwrap_or_default(),
        ),
        prefs: script
            .get("preferences")
            .and_then(Value::as_object)
            .cloned()
            .unwrap_or_default(),
        secret_prefs: ext
            .manifest
            .preferences
            .iter()
            .filter(|p| p.is_secret())
            .map(|p| p.id.clone())
            .collect(),
        secret_gets: Mutex::new(HashSet::new()),
        password_fields: Mutex::new(HashSet::new()),
        problems: AtomicUsize::new(0),
        support,
    });
    let ext_id = ext.id().to_owned();
    let rt = Runtime::new(host.clone());
    rt.set_extensions(vec![ext.clone()], &[]);

    let mut cursor = 0usize;
    let steps = script
        .get("steps")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    for (n, step) in steps.iter().enumerate() {
        let n = n + 1;
        let expect_error = step
            .get("expectError")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        let check = |res: Result<Value, RpcError>, what: &str| match (res, expect_error) {
            (Ok(_), false) => {}
            (Err(e), true) => host.out(format!("✓ step {n}: {what} failed as expected: {e}")),
            (Ok(_), true) => host.fail(format!("step {n}: expected {what} to fail")),
            (Err(e), false) => host.fail(format!("step {n}: {what} failed: {e}")),
        };
        if let Some(c) = step.get("comment").and_then(Value::as_str) {
            host.out(format!("# {c}"));
        }
        // Expectations look at everything the extension sent since the last
        // non-expect step, so several can check the same message.
        let comment_only = step
            .as_object()
            .is_some_and(|o| o.len() == 1 && o.contains_key("comment"));
        if step.get("expect").is_none() && step.get("expectNone").is_none() && !comment_only {
            cursor = host.messages.lock().len();
        }
        if let Some(cmd) = step.get("run").and_then(Value::as_str) {
            let r = rt.run_command(&ext_id, cmd, step.get("arguments").cloned());
            check(r, &format!("command/run {cmd}"));
        } else if let Some(q) = step.get("query").and_then(Value::as_str) {
            match rt.process(&ext_id) {
                Ok(p) => {
                    let _ = p.notify("query/changed", json!({"query": q}));
                }
                Err(e) => host.fail(format!("step {n}: {e}")),
            }
        } else if let Some(a) = step.get("action").and_then(Value::as_str) {
            let mut p = json!({"actionId": a});
            if let Some(i) = step.get("item") {
                p["itemId"] = i.clone();
            }
            if let Some(f) = step.get("form") {
                p["formValues"] = f.clone();
            }
            let r = rt.run_action(&ext_id, p);
            check(r, &format!("action/run {a}"));
        } else if step.get("pop").is_some() {
            rt.notify(&ext_id, "view/popped", json!({}));
        } else if step.get("close").is_some() {
            rt.notify(&ext_id, "view/closed", json!({}));
        } else if let Some(e) = step.get("expectNone") {
            // Passes when no matching message arrives within timeoutMs (default 1000).
            let method = e
                .get("method")
                .and_then(Value::as_str)
                .unwrap_or("ui/render");
            let timeout =
                Duration::from_millis(e.get("timeoutMs").and_then(Value::as_u64).unwrap_or(1000));
            let mut from = cursor;
            if host.wait_for(&mut from, method, None, None, None, timeout) {
                host.fail(format!(
                    "step {n}: expected no {method} within {}ms",
                    timeout.as_millis()
                ));
            } else {
                host.out(format!("✓ no {method} for {}ms", timeout.as_millis()));
            }
        } else if let Some(raw) = step.get("send") {
            let line = raw
                .as_str()
                .map(str::to_owned)
                .unwrap_or_else(|| raw.to_string());
            if let Ok(p) = rt.process(&ext_id) {
                let _ = p.send_raw(&line);
            }
        } else if let Some(ms) = step.get("sleep").and_then(Value::as_u64) {
            std::thread::sleep(Duration::from_millis(ms));
        } else if let Some(e) = step.get("expect") {
            let method = e
                .get("method")
                .and_then(Value::as_str)
                .unwrap_or("ui/render");
            let path = e.get("path").and_then(Value::as_str);
            let equals = e.get("equals");
            let contains = e.get("contains").and_then(Value::as_str);
            let timeout =
                Duration::from_millis(e.get("timeoutMs").and_then(Value::as_u64).unwrap_or(5000));
            let desc = format!(
                "{method}{}{}",
                path.map(|p| format!(
                    " {p}{}",
                    equals.map(|v| format!(" == {v}")).unwrap_or_default()
                ))
                .unwrap_or_default(),
                contains
                    .map(|c| format!(" contains {c:?}"))
                    .unwrap_or_default()
            );
            let mut from = cursor;
            if host.wait_for(&mut from, method, path, equals, contains, timeout) {
                host.out(format!("✓ expect {desc}"));
            } else {
                host.fail(format!(
                    "step {n}: expected {desc} within {}ms",
                    timeout.as_millis()
                ));
            }
        } else if step.get("comment").is_none() {
            host.fail(format!("step {n}: unknown step {step}"));
        }
    }
    std::thread::sleep(Duration::from_millis(200));
    rt.stop_all();
    std::thread::sleep(Duration::from_millis(300));

    let problems = host.problems.load(Ordering::SeqCst);
    let msgs = host.messages.lock().len();
    if problems == 0 {
        println!(
            "PASS: {} steps, {msgs} messages from the extension, all valid",
            steps.len()
        );
        0
    } else {
        println!("FAIL: {problems} problem(s); see ✗ lines above");
        1
    }
}

/// Run every command once; for live-search lists also send a query.
fn default_script(ext: &Extension) -> Value {
    let mut steps = Vec::new();
    for c in &ext.manifest.commands {
        steps.push(json!({"comment": format!("command {} ({:?})", c.id, c.mode)}));
        steps.push(json!({"run": c.id}));
        steps.push(json!({"sleep": 500}));
        if c.mode == manifest::CommandMode::View {
            steps.push(json!({"query": "a"}));
            steps.push(json!({"sleep": 300}));
        }
    }
    json!({ "steps": steps })
}
