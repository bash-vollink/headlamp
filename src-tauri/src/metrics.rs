//! Latency samples reported by Rust and the UI, summarized as p50/p95/max.
//! Summaries are logged every `LOG_EVERY` samples per metric and on demand.
//!
//! Metric names in use:
//! - `show_native_ms`    hotkey handler → NSPanel ordered front (Rust)
//! - `hotkey_to_paint_ms` hotkey handler → first frame painted with panel visible (UI)
//! - `hotkey_to_js_ms`   hotkey handler → `panel:shown` handler running in the UI
//! - `search_core_us`    time inside `SearchEngine::search` (Rust, microseconds)
//! - `search_ipc_ms`     UI-side round trip of the `search` command (UI)
//! - `key_to_results_ms` input event → updated results painted (UI)

use parking_lot::Mutex;
use serde::Serialize;
use std::collections::BTreeMap;

const LOG_EVERY: usize = 20;

#[derive(Default)]
pub struct Metrics {
    samples: Mutex<BTreeMap<String, Vec<f64>>>,
}

#[derive(Debug, Clone, Serialize)]
pub struct Summary {
    pub name: String,
    pub count: usize,
    pub p50: f64,
    pub p95: f64,
    pub max: f64,
}

impl Metrics {
    pub fn record(&self, name: &str, value: f64) {
        let mut s = self.samples.lock();
        let v = s.entry(name.to_owned()).or_default();
        v.push(value);
        log::debug!("metric {name} = {value:.2}");
        if v.len().is_multiple_of(LOG_EVERY) {
            log::info!("{}", fmt(&summarize(name, v)));
        }
    }

    pub fn summaries(&self) -> Vec<Summary> {
        self.samples
            .lock()
            .iter()
            .map(|(k, v)| summarize(k, v))
            .collect()
    }

    pub fn log_all(&self) {
        for s in self.summaries() {
            log::info!("{}", fmt(&s));
        }
    }
}

fn summarize(name: &str, v: &[f64]) -> Summary {
    let mut sorted = v.to_vec();
    sorted.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    let pct = |p: f64| sorted[((sorted.len() as f64 - 1.0) * p).round() as usize];
    Summary {
        name: name.to_owned(),
        count: sorted.len(),
        p50: pct(0.5),
        p95: pct(0.95),
        max: *sorted.last().unwrap_or(&0.0),
    }
}

fn fmt(s: &Summary) -> String {
    format!(
        "latency {:<20} n={:<4} p50={:>8.2} p95={:>8.2} max={:>8.2}",
        s.name, s.count, s.p50, s.p95, s.max
    )
}
