//! What an extension can ask the launcher to do. The GUI (`gui.rs`) and the
//! test harness (`harness.rs`) each implement `Host`; the runtime and process
//! code is shared, so the harness exercises exactly what the app runs.

use super::manifest::Extension;
use super::rpc::RpcError;
use serde_json::{Map, Value};
use std::path::PathBuf;

#[derive(Debug, Clone)]
pub enum UiEvent {
    /// Replace the extension's current (top) view.
    Render(Value),
    /// Push a new view on top (Esc pops back).
    Push(Value),
    Pop,
    Toast {
        style: String,
        title: String,
        message: Option<String>,
    },
    ClosePanel,
}

#[derive(Debug, Clone)]
pub enum Problem {
    /// The extension sent something that isn't valid per the schema.
    InvalidMessage(String),
    /// Called a method it didn't declare the capability for.
    Capability(String),
    /// The process exited unexpectedly (reason includes recent stderr).
    Exited(String),
}

pub struct ClipboardRequest {
    pub text: String,
    pub concealed: bool,
    pub clear_after_ms: Option<u64>,
    pub paste: bool,
}

pub trait Host: Send + Sync + 'static {
    fn ui(&self, ext: &Extension, event: UiEvent);
    fn clipboard(&self, ext: &Extension, req: ClipboardRequest) -> Result<(), RpcError>;
    fn open(
        &self,
        ext: &Extension,
        target: &str,
        application: Option<&str>,
        background: bool,
    ) -> Result<(), RpcError>;
    fn storage_get(&self, ext: &Extension, key: &str) -> Result<Value, RpcError>;
    fn storage_set(&self, ext: &Extension, key: &str, value: Value) -> Result<(), RpcError>;
    fn storage_delete(&self, ext: &Extension, key: &str) -> Result<(), RpcError>;
    fn secret_get(&self, ext: &Extension, key: &str) -> Result<Option<String>, RpcError>;
    fn secret_set(&self, ext: &Extension, key: &str, value: &str) -> Result<(), RpcError>;
    fn secret_delete(&self, ext: &Extension, key: &str) -> Result<(), RpcError>;
    /// Preference values sent in `initialize` (defaults applied, secrets included).
    fn preferences(&self, ext: &Extension) -> Map<String, Value>;
    /// Writable folder for the extension.
    fn support_dir(&self, ext: &Extension) -> PathBuf;
    /// Where stderr is appended. `None`: only `on_stderr` is called.
    fn log_file(&self, ext: &Extension) -> Option<PathBuf>;
    fn on_stderr(&self, _ext: &Extension, _line: &str) {}
    fn on_problem(&self, ext: &Extension, problem: Problem);
    /// Every raw line in (`'<'`) or out (`'>'`). Used for the harness transcript.
    fn on_traffic(&self, _ext: &Extension, _dir: char, _line: &str) {}
    /// True while the extension has a visible view (don't stop it for idleness).
    fn is_busy(&self, ext_id: &str) -> bool;
}
