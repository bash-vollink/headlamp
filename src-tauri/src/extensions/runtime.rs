//! Owns the loaded extensions and their processes: lazy start + initialize,
//! command/action/query routing, idle shutdown.

use super::host::Host;
use super::manifest::Extension;
use super::process::ExtProcess;
use super::rpc::{RpcError, code};
use super::schema::schema;
use parking_lot::{Mutex, RwLock};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

pub const INIT_TIMEOUT: Duration = Duration::from_secs(5);
pub const COMMAND_TIMEOUT: Duration = Duration::from_secs(10);
pub const ACTION_TIMEOUT: Duration = Duration::from_secs(30);

pub struct Runtime {
    host: Arc<dyn Host>,
    exts: RwLock<HashMap<String, Arc<Extension>>>,
    procs: Mutex<HashMap<String, Arc<ExtProcess>>>,
    /// Per-extension start lock so concurrent callers don't spawn twice.
    starting: Mutex<HashMap<String, Arc<Mutex<()>>>>,
}

impl Runtime {
    pub fn new(host: Arc<dyn Host>) -> Arc<Self> {
        Arc::new(Self {
            host,
            exts: RwLock::new(HashMap::new()),
            procs: Mutex::new(HashMap::new()),
            starting: Mutex::new(HashMap::new()),
        })
    }

    /// Replace the set of loaded extensions. Processes of removed extensions,
    /// and of those listed in `restart`, are stopped (they restart lazily).
    pub fn set_extensions(&self, list: Vec<Extension>, restart: &[String]) {
        let new: HashMap<String, Arc<Extension>> = list
            .into_iter()
            .map(|e| (e.id().to_owned(), Arc::new(e)))
            .collect();
        let stale: Vec<String> = self
            .procs
            .lock()
            .keys()
            .filter(|id| !new.contains_key(*id) || restart.contains(id))
            .cloned()
            .collect();
        *self.exts.write() = new;
        for id in stale {
            self.stop(&id);
        }
    }

    pub fn extension(&self, id: &str) -> Option<Arc<Extension>> {
        self.exts.read().get(id).cloned()
    }

    pub fn extensions(&self) -> Vec<Arc<Extension>> {
        let mut v: Vec<_> = self.exts.read().values().cloned().collect();
        v.sort_by(|a, b| a.manifest.name.cmp(&b.manifest.name));
        v
    }

    pub fn running(&self, id: &str) -> Option<Arc<ExtProcess>> {
        self.procs.lock().get(id).filter(|p| p.is_alive()).cloned()
    }

    /// Get the running process, starting and initializing it if needed.
    pub fn process(&self, id: &str) -> Result<Arc<ExtProcess>, RpcError> {
        if let Some(p) = self.running(id) {
            return Ok(p);
        }
        let lock = self
            .starting
            .lock()
            .entry(id.to_owned())
            .or_default()
            .clone();
        let _g = lock.lock();
        if let Some(p) = self.running(id) {
            return Ok(p);
        }
        let ext = self
            .extension(id)
            .ok_or_else(|| RpcError::new(code::INTERNAL, format!("no extension {id:?}")))?;
        let proc = ExtProcess::spawn(
            ext.clone(),
            self.host.clone(),
            crate::platform::shellenv::login_path(),
        )
        .map_err(|e| RpcError::new(code::INTERNAL, e))?;
        let params = json!({
            "protocolVersion": schema().protocol_version,
            "hostVersion": env!("CARGO_PKG_VERSION"),
            "extensionId": ext.id(),
            "preferences": Value::Object(self.host.preferences(&ext)),
            "supportPath": self.host.support_dir(&ext).to_string_lossy(),
        });
        if let Err(e) = proc.request("initialize", params, INIT_TIMEOUT) {
            proc.stop();
            return Err(RpcError::new(
                e.code,
                format!("initialize failed: {}", e.message),
            ));
        }
        log::info!("extension {id}: started in {:?}", proc.started.elapsed());
        self.procs.lock().insert(id.to_owned(), proc.clone());
        Ok(proc)
    }

    pub fn run_command(
        &self,
        id: &str,
        command: &str,
        arguments: Option<Value>,
    ) -> Result<Value, RpcError> {
        let mut params = json!({ "command": command });
        if let Some(a) = arguments {
            params["arguments"] = a;
        }
        self.process(id)?
            .request("command/run", params, COMMAND_TIMEOUT)
    }

    pub fn run_action(&self, id: &str, params: Value) -> Result<Value, RpcError> {
        self.process(id)?
            .request("action/run", params, ACTION_TIMEOUT)
    }

    /// Fire-and-forget notification to a running extension (no-op if stopped).
    pub fn notify(&self, id: &str, method: &str, params: Value) {
        if let Some(p) = self.running(id) {
            let _ = p.notify(method, params);
        }
    }

    pub fn stop(&self, id: &str) {
        if let Some(p) = self.procs.lock().remove(id) {
            log::info!("extension {id}: stopping");
            p.stop();
        }
    }

    pub fn stop_all(&self) {
        let ids: Vec<String> = self.procs.lock().keys().cloned().collect();
        for id in ids {
            self.stop(&id);
        }
    }

    /// Background thread that stops processes idle past their manifest's timeout.
    pub fn start_reaper(self: &Arc<Self>) {
        let rt = Arc::downgrade(self);
        std::thread::Builder::new()
            .name("ext-reaper".into())
            .spawn(move || {
                loop {
                    std::thread::sleep(Duration::from_secs(5));
                    let Some(rt) = rt.upgrade() else { return };
                    let procs: Vec<(String, Arc<ExtProcess>)> = rt
                        .procs
                        .lock()
                        .iter()
                        .map(|(k, v)| (k.clone(), v.clone()))
                        .collect();
                    for (id, p) in procs {
                        if !p.is_alive() {
                            rt.procs.lock().remove(&id);
                            continue;
                        }
                        let limit = Duration::from_secs(p.ext.manifest.idle_timeout_seconds);
                        if p.idle_for() > limit && !rt.host.is_busy(&id) {
                            log::info!("extension {id}: idle for {:?}", p.idle_for());
                            rt.stop(&id);
                        }
                    }
                }
            })
            .expect("spawn ext-reaper");
    }
}
