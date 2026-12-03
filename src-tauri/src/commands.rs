//! Tauri commands called from the UI (`src/lib/ipc.ts` mirrors these).

use serde::Serialize;
use std::time::Instant;
use tauri::{AppHandle, State};

use crate::metrics::Summary;
use crate::providers::{Outcome, split_global_id};
use crate::search::ResultRow;
use crate::{AppState, panel};

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SearchResponse {
    pub results: Vec<ResultRow>,
    /// Time spent in the Rust search core, microseconds.
    pub core_us: u64,
}

/// `async` so it runs on Tauri's thread pool instead of the main thread.
#[tauri::command]
pub async fn search(state: State<'_, AppState>, query: String) -> Result<SearchResponse, String> {
    let t = Instant::now();
    let results = {
        let frecency = state.frecency.lock();
        state
            .engine
            .search(&state.registry, &frecency, &query, state.config.max_results)
    };
    let core_us = t.elapsed().as_micros() as u64;
    if !query.is_empty() {
        state.metrics.record("search_core_us", core_us as f64);
    }
    Ok(SearchResponse { results, core_us })
}

#[tauri::command]
pub async fn activate(
    app: AppHandle,
    state: State<'_, AppState>,
    id: String,
) -> Result<Outcome, String> {
    let (pid, item) = split_global_id(&id).ok_or("malformed id")?;
    let provider = state
        .registry
        .get(pid)
        .ok_or_else(|| format!("unknown provider {pid}"))?;
    let outcome = provider.activate(&app, item)?;
    if matches!(outcome, Outcome::Hide) {
        panel::hide(&app);
    }
    if provider.record_frecency(item) {
        state.frecency.lock().record(&id);
    }
    Ok(outcome)
}

/// Plain copy from the UI (code blocks in AI answers).
#[tauri::command]
pub fn copy_text(text: String) {
    crate::platform::clipboard::copy(&text, false);
}

#[tauri::command]
pub fn hide(app: AppHandle) {
    panel::hide(&app);
}

#[tauri::command]
pub fn report_metric(state: State<'_, AppState>, name: String, value: f64) {
    state.metrics.record(&name, value);
}

#[tauri::command]
pub fn metrics_summary(state: State<'_, AppState>) -> Vec<Summary> {
    state.metrics.summaries()
}
