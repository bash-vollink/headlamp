//! Providers supply launcher items. The core (`search.rs`) merges, ranks and
//! returns them; the UI never talks to a provider directly.
//!
//! Two ways to contribute results:
//! - **Catalog** (`catalog()`): a snapshot of static items that the core
//!   fuzzy-matches. Apps use this. Cheap and consistent ranking across providers.
//! - **Dynamic** (`query()`): the provider computes its own scored results for a
//!   query (calculator, AI chat entry, clipboard search, stdio extensions...).
//!
//! To add a provider: implement `Provider`, then register it in `lib.rs`
//! (`Registry::new(vec![...])`). Item ids are provider-scoped; the core prefixes
//! them as `"<provider_id>:<item_id>"` for frecency and activation.

pub mod apps;

use serde::Serialize;
use std::sync::Arc;
use tauri::AppHandle;

/// One row the UI can show.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Item {
    /// Provider-scoped stable id (e.g. the bundle path for apps).
    pub id: String,
    pub title: String,
    pub subtitle: Option<String>,
    /// Extra strings matched against the query (bundle name, aliases...).
    #[serde(skip)]
    pub keywords: Vec<String>,
    /// URL the webview can load directly (e.g. `icon://localhost/...`).
    pub icon: Option<String>,
    /// Short label shown on the right of the row ("Application", "Command"...).
    pub kind: &'static str,
}

/// What the UI should do after an item is activated.
#[derive(Debug, Clone, Copy, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Outcome {
    /// Hide the panel (the common case: something was launched).
    Hide,
    /// Keep the panel open (e.g. a provider pushed a sub-view).
    KeepOpen,
}

pub type ProviderResult<T> = Result<T, String>;

pub trait Provider: Send + Sync + 'static {
    /// Short, stable id, used as the global id prefix. No ':' allowed.
    fn id(&self) -> &'static str;

    /// Called once on startup (on the main thread, inside Tauri's setup).
    /// Spawn background work here; don't block.
    fn start(&self, _app: &AppHandle) {}

    /// Static items for the core to fuzzy-match. Return a cheap Arc snapshot.
    fn catalog(&self) -> Option<Arc<Vec<Item>>> {
        None
    }

    /// Dynamic results for a non-empty query, with provider-assigned scores on
    /// the same scale as nucleo's (roughly 0..=300; a strong prefix match of a
    /// short word lands around 100).
    fn query(&self, _query: &str) -> Vec<(Item, u32)> {
        Vec::new()
    }

    /// Whether activating this item should count toward frecency (false for
    /// items whose id carries user input, like "Ask AI: <query>").
    fn record_frecency(&self, _item_id: &str) -> bool {
        true
    }

    /// Run the item. Called off the main thread.
    fn activate(&self, app: &AppHandle, item_id: &str) -> ProviderResult<Outcome>;

    /// Run the item with the arguments typed next to the search field
    /// (`ResultRow::arguments`). Called off the main thread.
    fn activate_with(
        &self,
        app: &AppHandle,
        item_id: &str,
        _arguments: Vec<String>,
    ) -> ProviderResult<Outcome> {
        self.activate(app, item_id)
    }
}

/// All registered providers, in registration order.
pub struct Registry {
    providers: Vec<Arc<dyn Provider>>,
}

impl Registry {
    pub fn new(providers: Vec<Arc<dyn Provider>>) -> Self {
        for p in &providers {
            debug_assert!(!p.id().contains(':'), "provider id must not contain ':'");
        }
        Self { providers }
    }

    pub fn iter(&self) -> impl Iterator<Item = &Arc<dyn Provider>> {
        self.providers.iter()
    }

    pub fn get(&self, id: &str) -> Option<&Arc<dyn Provider>> {
        self.providers.iter().find(|p| p.id() == id)
    }
}

/// Build the global id the UI and frecency store use.
pub fn global_id(provider: &str, item: &str) -> String {
    format!("{provider}:{item}")
}

/// Split a global id back into (provider, item).
pub fn split_global_id(id: &str) -> Option<(&str, &str)> {
    id.split_once(':')
}
