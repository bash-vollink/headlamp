//! One running extension process: spawn, newline-delimited JSON-RPC over
//! stdin/stdout, stderr to a log file, request timeouts, crash detection.
//!
//! Threads per process: a stdout reader (dispatches messages; UI
//! notifications are handled inline so their order is kept, everything else on
//! a short-lived worker thread), a stderr reader, and one waiter per pending
//! host→extension request.

use super::host::{ClipboardRequest, Host, Problem, UiEvent};
use super::manifest::Extension;
use super::rpc::{self, Incoming, RpcError, code};
use super::schema::{Direction, Kind, schema};
use parking_lot::Mutex;
use serde_json::{Value, json};
use std::collections::{HashMap, VecDeque};
use std::io::{BufRead, BufReader, Read, Write};
use std::os::unix::process::CommandExt;
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{Sender, channel};
use std::time::{Duration, Instant};

/// Lines longer than this are rejected and the process is stopped.
const MAX_LINE: usize = 16 * 1024 * 1024;
const STDERR_TAIL: usize = 40;

type Pending = HashMap<u64, (String, Sender<Result<Value, RpcError>>)>;

pub struct ExtProcess {
    pub ext: Arc<Extension>,
    host: Arc<dyn Host>,
    child: Mutex<Child>,
    stdin: Mutex<ChildStdin>,
    pending: Mutex<Pending>,
    next_id: AtomicU64,
    last_activity: Mutex<Instant>,
    alive: AtomicBool,
    stopping: AtomicBool,
    stderr_tail: Mutex<VecDeque<String>>,
    pub started: Instant,
}

impl ExtProcess {
    pub fn spawn(
        ext: Arc<Extension>,
        host: Arc<dyn Host>,
        path_env: &str,
    ) -> Result<Arc<Self>, String> {
        let run = &ext.manifest.run;
        let program = if run.command.contains('/') {
            ext.dir.join(&run.command)
        } else {
            crate::platform::shellenv::which(&run.command, path_env).ok_or_else(|| {
                format!("`{}` was not found on your PATH. Install it, or set run.command to a full path.", run.command)
            })?
        };
        let support = host.support_dir(&ext);
        let _ = std::fs::create_dir_all(&support);
        let mut cmd = Command::new(&program);
        cmd.args(&run.args)
            .current_dir(&ext.dir)
            .env("PATH", path_env)
            .env("HEADLAMP", "1")
            .env("HEADLAMP_EXTENSION_ID", ext.id())
            .env(
                "HEADLAMP_PROTOCOL_VERSION",
                schema().protocol_version.to_string(),
            )
            .env("HEADLAMP_SUPPORT_PATH", &support)
            .envs(&run.env)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            // Own process group, so stopping also stops anything it spawned.
            .process_group(0);
        let mut child = cmd
            .spawn()
            .map_err(|e| format!("couldn't start {}: {e}", program.display()))?;
        let stdin = child.stdin.take().expect("piped stdin");
        let stdout = child.stdout.take().expect("piped stdout");
        let stderr = child.stderr.take().expect("piped stderr");

        let proc = Arc::new(Self {
            ext,
            host,
            child: Mutex::new(child),
            stdin: Mutex::new(stdin),
            pending: Mutex::new(HashMap::new()),
            next_id: AtomicU64::new(1),
            last_activity: Mutex::new(Instant::now()),
            alive: AtomicBool::new(true),
            stopping: AtomicBool::new(false),
            stderr_tail: Mutex::new(VecDeque::new()),
            started: Instant::now(),
        });
        let p = proc.clone();
        std::thread::Builder::new()
            .name(format!("ext-{}-out", proc.ext.id()))
            .spawn(move || p.read_stdout(stdout))
            .map_err(|e| e.to_string())?;
        let p = proc.clone();
        std::thread::Builder::new()
            .name(format!("ext-{}-err", proc.ext.id()))
            .spawn(move || p.read_stderr(stderr))
            .map_err(|e| e.to_string())?;
        Ok(proc)
    }

    pub fn is_alive(&self) -> bool {
        self.alive.load(Ordering::SeqCst)
    }

    pub fn idle_for(&self) -> Duration {
        self.last_activity.lock().elapsed()
    }

    fn touch(&self) {
        *self.last_activity.lock() = Instant::now();
    }

    pub fn stderr_tail(&self) -> Vec<String> {
        self.stderr_tail.lock().iter().cloned().collect()
    }

    fn send_line(&self, line: &str) -> Result<(), RpcError> {
        if !self.is_alive() {
            return Err(RpcError::new(code::INTERNAL, "extension is not running"));
        }
        self.host.on_traffic(&self.ext, '>', line);
        self.touch();
        let mut stdin = self.stdin.lock();
        stdin
            .write_all(line.as_bytes())
            .and_then(|_| stdin.write_all(b"\n"))
            .and_then(|_| stdin.flush())
            .map_err(|e| RpcError::new(code::INTERNAL, format!("write to extension failed: {e}")))
    }

    /// Write an arbitrary line (harness robustness tests).
    pub fn send_raw(&self, line: &str) -> Result<(), RpcError> {
        self.send_line(line)
    }

    pub fn notify(&self, method: &str, params: Value) -> Result<(), RpcError> {
        self.send_line(&rpc::notification(method, &params))
    }

    /// Send a request and wait for its response (blocking).
    pub fn request(
        &self,
        method: &str,
        params: Value,
        timeout: Duration,
    ) -> Result<Value, RpcError> {
        let id = self.next_id.fetch_add(1, Ordering::SeqCst);
        let (tx, rx) = channel();
        self.pending.lock().insert(id, (method.to_owned(), tx));
        if let Err(e) = self.send_line(&rpc::request(id, method, &params)) {
            self.pending.lock().remove(&id);
            return Err(e);
        }
        match rx.recv_timeout(timeout) {
            Ok(res) => res,
            Err(_) => {
                self.pending.lock().remove(&id);
                let _ = self.notify("cancel", json!({"id": id}));
                Err(RpcError::new(
                    code::TIMEOUT,
                    format!("{method} timed out after {:.1}s", timeout.as_secs_f64()),
                ))
            }
        }
    }

    /// Ask the process to exit, then kill its process group.
    pub fn stop(self: &Arc<Self>) {
        if self.stopping.swap(true, Ordering::SeqCst) {
            return;
        }
        let _ = self.notify("shutdown", json!({}));
        let p = self.clone();
        std::thread::spawn(move || {
            let deadline = Instant::now() + Duration::from_millis(500);
            while Instant::now() < deadline {
                if let Ok(Some(_)) = p.child.lock().try_wait() {
                    return;
                }
                std::thread::sleep(Duration::from_millis(20));
            }
            let pid = p.child.lock().id() as i32;
            unsafe { libc::killpg(pid, libc::SIGKILL) };
            let _ = p.child.lock().wait();
        });
    }

    fn read_stdout(self: Arc<Self>, stdout: impl Read) {
        let mut reader = BufReader::new(stdout);
        let mut buf = Vec::new();
        loop {
            buf.clear();
            match (&mut reader)
                .take(MAX_LINE as u64 + 1)
                .read_until(b'\n', &mut buf)
            {
                Ok(0) => break,
                Ok(n) if n > MAX_LINE => {
                    self.problem(Problem::InvalidMessage(format!(
                        "message larger than {MAX_LINE} bytes"
                    )));
                    self.stop();
                    break;
                }
                Ok(_) => {
                    let line = String::from_utf8_lossy(&buf);
                    let line = line.trim();
                    if !line.is_empty() {
                        self.touch();
                        self.host.on_traffic(&self.ext, '<', line);
                        self.handle_line(line);
                    }
                }
                Err(_) => break,
            }
        }
        self.on_exit();
    }

    fn read_stderr(self: Arc<Self>, stderr: impl Read) {
        let mut file = self.host.log_file(&self.ext).and_then(|path| {
            if let Some(dir) = path.parent() {
                let _ = std::fs::create_dir_all(dir);
            }
            // Keep logs small: start over past 2 MB.
            if std::fs::metadata(&path)
                .map(|m| m.len() > 2 << 20)
                .unwrap_or(false)
            {
                let _ = std::fs::rename(&path, path.with_extension("log.1"));
            }
            std::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(path)
                .ok()
        });
        if let Some(f) = file.as_mut() {
            let _ = writeln!(
                f,
                "--- {} started (pid {}) ---",
                now_stamp(),
                self.child.lock().id()
            );
        }
        for line in BufReader::new(stderr).lines() {
            let Ok(line) = line else { break };
            if let Some(f) = file.as_mut() {
                let _ = writeln!(f, "{} {line}", now_stamp());
            }
            {
                let mut tail = self.stderr_tail.lock();
                if tail.len() == STDERR_TAIL {
                    tail.pop_front();
                }
                tail.push_back(line.clone());
            }
            self.host.on_stderr(&self.ext, &line);
        }
    }

    fn on_exit(&self) {
        self.alive.store(false, Ordering::SeqCst);
        // Give the stderr reader a moment to drain the last lines.
        std::thread::sleep(Duration::from_millis(30));
        let status = {
            let mut child = self.child.lock();
            let mut status = None;
            for _ in 0..25 {
                if let Ok(Some(s)) = child.try_wait() {
                    status = Some(s);
                    break;
                }
                std::thread::sleep(Duration::from_millis(20));
            }
            status
        };
        let reason = match status {
            Some(s) if s.success() => "exited".to_owned(),
            Some(s) => match s.code() {
                Some(c) => format!("exited with status {c}"),
                None => "was killed by a signal".to_owned(),
            },
            None => "closed its stdout".to_owned(),
        };
        for (_, (method, tx)) in self.pending.lock().drain() {
            let _ = tx.send(Err(RpcError::new(
                code::INTERNAL,
                format!("extension {reason} before answering {method}"),
            )));
        }
        if !self.stopping.load(Ordering::SeqCst) {
            let tail = self.stderr_tail();
            let mut msg = format!("The extension process {reason}.");
            if !tail.is_empty() {
                let last: Vec<_> = tail.iter().rev().take(12).rev().cloned().collect();
                msg.push_str("\n\nLast stderr output:\n");
                msg.push_str(&last.join("\n"));
            }
            self.problem(Problem::Exited(msg));
        }
    }

    fn problem(&self, p: Problem) {
        log::warn!("extension {}: {:?}", self.ext.id(), p);
        self.host.on_problem(&self.ext, p);
    }

    fn handle_line(self: &Arc<Self>, line: &str) {
        match rpc::parse(line) {
            Err((id, err)) => {
                self.problem(Problem::InvalidMessage(err.message.clone()));
                if let Some(id) = id {
                    let _ = self.send_line(&rpc::response(&id, &Err(err)));
                }
            }
            Ok(Incoming::Response { id, result }) => {
                let Some(n) = id.as_u64() else {
                    self.problem(Problem::InvalidMessage(format!(
                        "response with unknown id {id}"
                    )));
                    return;
                };
                let Some((method, tx)) = self.pending.lock().remove(&n) else {
                    // Late reply after a timeout/cancel: ignore.
                    return;
                };
                let result = result.and_then(|r| self.validate_result(&method, r));
                let _ = tx.send(result);
            }
            Ok(Incoming::Notification { method, params }) => {
                if let Err(e) = self.check_incoming(&method, &params) {
                    self.problem_for(&e);
                    return;
                }
                if is_ui(&method) {
                    let _ = self.dispatch(&method, params);
                } else {
                    let p = self.clone();
                    std::thread::spawn(move || {
                        if let Err(e) = p.dispatch(&method, params) {
                            log::warn!("extension {}: {method} failed: {e}", p.ext.id());
                        }
                    });
                }
            }
            Ok(Incoming::Request { id, method, params }) => {
                if let Err(e) = self.check_incoming(&method, &params) {
                    self.problem_for(&e);
                    let _ = self.send_line(&rpc::response(&id, &Err(e)));
                    return;
                }
                if is_ui(&method) {
                    let res = self.dispatch(&method, params);
                    let _ = self.send_line(&rpc::response(&id, &res));
                } else {
                    let p = self.clone();
                    std::thread::spawn(move || {
                        let res = p.dispatch(&method, params);
                        let _ = p.send_line(&rpc::response(&id, &res));
                    });
                }
            }
        }
    }

    fn problem_for(&self, e: &RpcError) {
        if e.code == code::CAPABILITY {
            self.problem(Problem::Capability(e.message.clone()));
        } else {
            self.problem(Problem::InvalidMessage(e.message.clone()));
        }
    }

    /// Method exists, goes extension→host, params match the schema, capability declared.
    fn check_incoming(&self, method: &str, params: &Value) -> Result<(), RpcError> {
        let spec = schema()
            .methods
            .get(method)
            .filter(|s| s.direction == Direction::ExtensionToHost);
        let Some(spec) = spec else {
            return Err(RpcError::new(
                code::METHOD_NOT_FOUND,
                format!("unknown method {method:?}"),
            ));
        };
        schema().validate(&spec.params, params).map_err(|errs| {
            RpcError::new(
                code::INVALID_PARAMS,
                format!("{method}: {}", errs.join("; ")),
            )
        })?;
        if let Some(cap) = &spec.capability
            && !self.ext.has_capability(cap)
        {
            return Err(RpcError::new(
                code::CAPABILITY,
                format!("{method} needs the \"{cap}\" capability in headlamp.json"),
            ));
        }
        let _ = spec.kind == Kind::Request;
        Ok(())
    }

    fn validate_result(&self, method: &str, result: Value) -> Result<Value, RpcError> {
        let Some(def) = schema().methods.get(method).and_then(|s| s.result.clone()) else {
            return Ok(result);
        };
        schema()
            .validate(&def, &result)
            .map(|_| result)
            .map_err(|errs| {
                let msg = format!("result of {method}: {}", errs.join("; "));
                self.problem(Problem::InvalidMessage(msg.clone()));
                RpcError::new(code::INVALID_PARAMS, msg)
            })
    }

    fn dispatch(&self, method: &str, p: Value) -> Result<Value, RpcError> {
        let host = &self.host;
        let ext = &self.ext;
        let s = |k: &str| {
            p.get(k)
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_owned()
        };
        let ok = || Ok(json!({}));
        match method {
            "ui/render" => {
                host.ui(ext, UiEvent::Render(p["view"].clone()));
                ok()
            }
            "ui/push" => {
                host.ui(ext, UiEvent::Push(p["view"].clone()));
                ok()
            }
            "ui/pop" => {
                host.ui(ext, UiEvent::Pop);
                ok()
            }
            "ui/toast" => {
                host.ui(
                    ext,
                    UiEvent::Toast {
                        style: p
                            .get("style")
                            .and_then(Value::as_str)
                            .unwrap_or("info")
                            .to_owned(),
                        title: s("title"),
                        message: p.get("message").and_then(Value::as_str).map(str::to_owned),
                    },
                );
                ok()
            }
            "panel/close" => {
                host.ui(ext, UiEvent::ClosePanel);
                ok()
            }
            "clipboard/copy" | "clipboard/paste" => host
                .clipboard(
                    ext,
                    ClipboardRequest {
                        text: s("text"),
                        concealed: p.get("concealed").and_then(Value::as_bool).unwrap_or(false),
                        clear_after_ms: p.get("clearAfterMs").and_then(Value::as_u64),
                        paste: method == "clipboard/paste",
                    },
                )
                .map(|_| json!({})),
            "open" => host
                .open(
                    ext,
                    &s("target"),
                    p.get("application").and_then(Value::as_str),
                    p.get("background").and_then(Value::as_bool).unwrap_or(false),
                )
                .map(|_| json!({})),
            "storage/get" => host
                .storage_get(ext, &s("key"))
                .map(|v| json!({"value": v})),
            "storage/set" => host
                .storage_set(ext, &s("key"), p["value"].clone())
                .map(|_| json!({})),
            "storage/delete" => host.storage_delete(ext, &s("key")).map(|_| json!({})),
            "secrets/get" => host.secret_get(ext, &s("key")).map(|v| json!({"value": v})),
            "secrets/set" => host
                .secret_set(ext, &s("key"), &s("value"))
                .map(|_| json!({})),
            "secrets/delete" => host.secret_delete(ext, &s("key")).map(|_| json!({})),
            _ => Err(RpcError::new(
                code::METHOD_NOT_FOUND,
                format!("unknown method {method:?}"),
            )),
        }
    }
}

fn is_ui(method: &str) -> bool {
    method.starts_with("ui/") || method == "panel/close"
}

fn now_stamp() -> String {
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs_f64())
        .unwrap_or(0.0);
    format!("[{secs:.3}]")
}
