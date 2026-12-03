//! Self-benchmark: `HEADLAMP_BENCH=<cycles>` shows/hides the panel N times via
//! the same code path as the hotkey, while the UI types test queries. Prints a
//! latency summary and exits. `HEADLAMP_BENCH_HOLD_MS` sets how long each show lasts. Used to produce the numbers in README.md.

use std::time::{Duration, Instant};
use tauri::{AppHandle, Manager};

use crate::{AppState, panel};

pub fn maybe_start(app: &AppHandle) {
    let Some(cycles) = std::env::var("HEADLAMP_BENCH")
        .ok()
        .and_then(|v| v.parse::<u32>().ok())
    else {
        return;
    };
    let hold_ms = std::env::var("HEADLAMP_BENCH_HOLD_MS")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(900u64);
    let app = app.clone();
    std::thread::spawn(move || {
        // Let the webview finish loading and icons warm up.
        std::thread::sleep(Duration::from_secs(3));
        for _ in 0..cycles {
            let t = Instant::now();
            let at = panel::epoch_ms();
            panel::on_main(&app, move |app| panel::show(app, t, at, true));
            // The UI types its test queries while visible.
            std::thread::sleep(Duration::from_millis(hold_ms));
            panel::hide(&app);
            std::thread::sleep(Duration::from_millis(400));
        }
        std::thread::sleep(Duration::from_millis(300));
        app.state::<AppState>().metrics.log_all();
        app.exit(0);
    });
}
