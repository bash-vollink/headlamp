//! Puts extension commands into the main search.

use super::gui::GuiHost;
use crate::providers::{Item, Outcome, Provider, ProviderResult};
use std::sync::Arc;
use tauri::AppHandle;

pub struct ExtensionsProvider {
    pub gui: Arc<GuiHost>,
}

impl Provider for ExtensionsProvider {
    fn id(&self) -> &'static str {
        "ext"
    }

    fn catalog(&self) -> Option<Arc<Vec<Item>>> {
        Some(self.gui.catalog())
    }

    fn activate(&self, _app: &AppHandle, item_id: &str) -> ProviderResult<Outcome> {
        self.gui.activate(item_id)?;
        // The panel switches to the extension view (or shows toasts for no-view commands).
        Ok(Outcome::KeepOpen)
    }
}
