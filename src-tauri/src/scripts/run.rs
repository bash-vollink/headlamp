//! Runs a script: interpreter, environment, output capture, stopping.
//! Every script gets its own process group so Stop reaches its children too.

use super::meta::Script;
use crate::config::expand_tilde;
use crate::platform::shellenv;
use parking_lot::Mutex;
use std::io::Read;
use std::os::unix::fs::PermissionsExt;
use std::os::unix::process::{CommandExt, ExitStatusExt};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, OnceLock, Weak};
use std::time::{Duration, Instant};

/// Oldest output is dropped past this.
const MAX_OUTPUT: usize = 4 * 1024 * 1024;

/// Scripts running now (stopped when Headlamp quits).
static RUNNING: Mutex<Vec<Weak<Process>>> = Mutex::new(Vec::new());

pub struct Process {
    pid: i32,
    finished: AtomicBool,
    stopped: AtomicBool,
    out: Mutex<Vec<u8>>,
    err: Mutex<Vec<u8>>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Exit {
    Ok,
    /// Exit code (or 128 + signal).
    Failed(i32),
    Stopped,
    TimedOut,
}

impl Process {
    pub fn stdout(&self) -> String {
        String::from_utf8_lossy(&self.out.lock()).into_owned()
    }
    pub fn stderr(&self) -> String {
        String::from_utf8_lossy(&self.err.lock()).into_owned()
    }

    pub fn output_len(&self) -> usize {
        self.out.lock().len()
    }

    /// SIGTERM to the whole group, SIGKILL two seconds later if it's still there.
    pub fn stop(self: &Arc<Self>) {
        self.stopped.store(true, Ordering::SeqCst);
        self.signal(libc::SIGTERM);
        let me = self.clone();
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_secs(2));
            me.signal(libc::SIGKILL);
        });
    }

    fn signal(&self, sig: libc::c_int) {
        if !self.finished.load(Ordering::SeqCst) {
            unsafe { libc::killpg(self.pid, sig) };
        }
    }
}

/// Ask every running script to stop (the app is quitting).
pub fn stop_all() {
    for p in RUNNING.lock().drain(..).filter_map(|w| w.upgrade()) {
        p.signal(libc::SIGTERM);
    }
}

pub struct Running {
    pub process: Arc<Process>,
    child: Child,
    readers: Vec<std::thread::JoinHandle<()>>,
}

/// Start `script`. With `merge`, stderr goes into the same stream as stdout.
pub fn start(script: &Script, args: &[String], merge: bool) -> Result<Running, String> {
    let mut cmd = command(&script.path)?;
    let cwd = working_dir(script)?;
    cmd.args(args)
        .current_dir(&cwd)
        .env("PATH", shellenv::login_path())
        .env("LANG", lang())
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .process_group(0);
    let mut child = cmd
        .spawn()
        .map_err(|e| format!("couldn't start {}: {e}", script.path.display()))?;
    let process = Arc::new(Process {
        pid: child.id() as i32,
        finished: AtomicBool::new(false),
        stopped: AtomicBool::new(false),
        out: Mutex::default(),
        err: Mutex::default(),
    });
    {
        let mut all = RUNNING.lock();
        all.retain(|w| w.strong_count() > 0);
        all.push(Arc::downgrade(&process));
    }
    let (out, err) = (child.stdout.take(), child.stderr.take());
    let p = process.clone();
    let mut readers = Vec::new();
    readers.extend(out.map(|r| std::thread::spawn(move || pump(r, &p.out))));
    let p = process.clone();
    readers.extend(
        err.map(|r| std::thread::spawn(move || pump(r, if merge { &p.out } else { &p.err }))),
    );
    Ok(Running {
        process,
        child,
        readers,
    })
}

fn pump(mut from: impl Read, to: &Mutex<Vec<u8>>) {
    let mut buf = [0u8; 16 * 1024];
    while let Ok(n) = from.read(&mut buf) {
        if n == 0 {
            break;
        }
        let mut to = to.lock();
        to.extend_from_slice(&buf[..n]);
        if to.len() > MAX_OUTPUT {
            // Drop a quarter at a time, not a little on every read.
            let cut = to.len() - MAX_OUTPUT * 3 / 4;
            to.drain(..cut);
        }
    }
}

impl Running {
    /// Wait for the script to end, calling `tick` every ~100 ms meanwhile.
    pub fn wait(mut self, timeout: Option<Duration>, mut tick: impl FnMut(&Process)) -> Exit {
        let started = Instant::now();
        let mut nap = Duration::from_millis(5);
        let mut timed_out = false;
        let status = loop {
            match self.child.try_wait() {
                Ok(Some(s)) => break Some(s),
                Ok(None) => {}
                Err(_) => break None,
            }
            if !timed_out && timeout.is_some_and(|t| started.elapsed() > t) {
                timed_out = true;
                self.process.stop();
            }
            std::thread::sleep(nap);
            if nap < Duration::from_millis(100) {
                nap = (nap * 2).min(Duration::from_millis(100));
            } else {
                tick(&self.process);
            }
        };
        self.process.finished.store(true, Ordering::SeqCst);
        // Read what's left, but a background child that inherited the pipes may
        // keep them open forever: don't wait for it.
        let deadline = Instant::now() + Duration::from_millis(500);
        while self.readers.iter().any(|r| !r.is_finished()) && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(5));
        }
        if timed_out {
            Exit::TimedOut
        } else if self.process.stopped.load(Ordering::SeqCst) {
            Exit::Stopped
        } else {
            match status {
                Some(s) if s.success() => Exit::Ok,
                Some(s) => Exit::Failed(
                    s.code()
                        .unwrap_or_else(|| 128 + s.signal().unwrap_or_default()),
                ),
                None => Exit::Failed(-1),
            }
        }
    }
}

/// Run the file itself when it can run itself (executable, with a shebang);
/// otherwise start the shebang's interpreter, or one chosen by file extension.
fn command(path: &Path) -> Result<Command, String> {
    let meta = path
        .metadata()
        .map_err(|e| format!("{}: {e}", path.display()))?;
    let mut head = Vec::new();
    std::fs::File::open(path)
        .and_then(|f| f.take(512).read_to_end(&mut head))
        .map_err(|e| format!("{}: {e}", path.display()))?;
    let head = String::from_utf8_lossy(&head);
    let first = head.lines().next().unwrap_or_default();
    let mut words: Vec<String> = match first.strip_prefix("#!") {
        // A CRLF shebang can't be run by the kernel ("bash\r" isn't a program).
        Some(_) if meta.permissions().mode() & 0o111 != 0 && !head.contains("\r\n") => {
            return Ok(Command::new(path));
        }
        Some(s) => s.split_whitespace().map(str::to_owned).collect(),
        None => Vec::new(),
    };
    if words.is_empty() {
        let ext = path
            .extension()
            .map(|e| e.to_string_lossy().to_ascii_lowercase());
        words = match ext.as_deref() {
            Some("applescript" | "scpt") => vec!["/usr/bin/osascript"],
            Some("py") => vec!["/usr/bin/env", "python3"],
            Some("js" | "mjs") => vec!["/usr/bin/env", "node"],
            Some("rb") => vec!["/usr/bin/env", "ruby"],
            Some("php") => vec!["/usr/bin/env", "php"],
            Some("swift") => vec!["/usr/bin/swift"],
            Some("ps1") => vec!["/usr/bin/env", "pwsh"],
            Some("zsh") => vec!["/bin/zsh"],
            _ => vec!["/bin/bash"],
        }
        .into_iter()
        .map(str::to_owned)
        .collect();
    }
    let mut cmd = Command::new(&words[0]);
    cmd.args(&words[1..]).arg(path);
    Ok(cmd)
}

fn working_dir(s: &Script) -> Result<PathBuf, String> {
    let own = s.path.parent().unwrap_or(Path::new("/"));
    let dir = match s.cwd.as_deref() {
        None => return Ok(own.to_owned()),
        Some("~") => PathBuf::from(std::env::var_os("HOME").unwrap_or_default()),
        // `join` keeps absolute paths and resolves relative ones from the script.
        Some(p) => own.join(expand_tilde(p)),
    };
    if dir.is_dir() {
        Ok(dir)
    } else {
        Err(format!(
            "currentDirectoryPath {} isn't a folder",
            dir.display()
        ))
    }
}

/// The user's locale if macOS has it, else C.UTF-8 (apps get no LANG from launchd).
fn lang() -> &'static str {
    static LANG: OnceLock<String> = OnceLock::new();
    LANG.get_or_init(|| {
        if let Ok(l) = std::env::var("LANG")
            && !l.is_empty()
        {
            return l;
        }
        let id = objc2_foundation::NSLocale::currentLocale()
            .localeIdentifier()
            .to_string();
        // "en_US@rg=gbzzzz" → "en_US"
        let name = format!("{}.UTF-8", id.split('@').next().unwrap_or_default());
        if Path::new("/usr/share/locale").join(&name).is_dir() {
            name
        } else {
            "C.UTF-8".into()
        }
    })
}

#[cfg(test)]
mod tests {
    use super::super::meta::{self, Parsed};
    use super::*;

    fn script(name: &str, extra: &str, body: &str, mode: u32) -> Script {
        let dir = std::env::temp_dir().join(format!("headlamp-run-{}-{name}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join(name);
        let text = format!(
            "#!/bin/bash\n# @raycast.schemaVersion 1\n# @raycast.title T\n# @raycast.mode compact\n{extra}\n{body}\n"
        );
        std::fs::write(&path, text).unwrap();
        std::fs::set_permissions(&path, PermissionsExt::from_mode(mode)).unwrap();
        match meta::load(&path) {
            Parsed::Ok(s) => *s,
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn arguments_folder_and_streams() {
        // Not executable: runs through its shebang's interpreter.
        for mode in [0o755, 0o644] {
            let s = script(
                &format!("args{mode}.sh"),
                "",
                "echo \"$1|$2|$#\"; pwd; echo oops >&2; exit 3",
                mode,
            );
            let r = start(&s, &["a b".into(), "".into()], false).unwrap();
            let p = r.process.clone();
            assert_eq!(r.wait(None, |_| {}), Exit::Failed(3));
            let out = p.stdout();
            let mut lines = out.lines();
            assert_eq!(lines.next(), Some("a b||2"));
            let pwd = std::fs::canonicalize(lines.next().unwrap()).unwrap();
            let own = std::fs::canonicalize(s.path.parent().unwrap()).unwrap();
            assert_eq!(pwd, own);
            assert_eq!(p.stderr(), "oops\n");
        }
    }

    #[test]
    fn working_directory() {
        let s = script("cwd.sh", "# @raycast.currentDirectoryPath /", "pwd", 0o755);
        let r = start(&s, &[], true).unwrap();
        let p = r.process.clone();
        assert_eq!(r.wait(None, |_| {}), Exit::Ok);
        assert_eq!(p.stdout(), "/\n");
        let s = script(
            "nocwd.sh",
            "# @raycast.currentDirectoryPath nope",
            "",
            0o755,
        );
        assert!(
            start(&s, &[], true)
                .err()
                .unwrap()
                .contains("isn't a folder")
        );
    }

    #[test]
    fn stop_and_timeout_reach_children() {
        let s = script("slow.sh", "", "sleep 30 | cat", 0o755);
        let t = Instant::now();
        let r = start(&s, &[], true).unwrap();
        r.process.stop();
        assert_eq!(r.wait(None, |_| {}), Exit::Stopped);
        let r = start(&s, &[], true).unwrap();
        let exit = r.wait(Some(Duration::from_millis(200)), |_| {});
        assert_eq!(exit, Exit::TimedOut);
        assert!(t.elapsed() < Duration::from_secs(5));
    }

    #[test]
    fn a_background_child_does_not_block() {
        let s = script("bg.sh", "", "sleep 4 & echo done", 0o755);
        let t = Instant::now();
        let r = start(&s, &[], false).unwrap();
        let p = r.process.clone();
        assert_eq!(r.wait(None, |_| {}), Exit::Ok);
        assert_eq!(p.stdout(), "done\n");
        assert!(t.elapsed() < Duration::from_secs(3));
    }
}
