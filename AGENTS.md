# AGENTS.md: working in Headlamp

A macOS launcher: Tauri 2 (Rust core) and a React + TypeScript UI in a
non-activating NSPanel. Read this before you change anything.

## Commands

```bash
npm install                 # once
npm run tauri dev           # run with hot-reloading UI (Rust rebuilds on save)
npm run tauri build         # release .app → src-tauri/target/release/bundle/macos/
cd src-tauri && cargo test  # Rust unit tests (search ranking, frecency)
npm run build               # type-check + bundle the UI only
HEADLAMP_BENCH=30 <binary>  # latency benchmark, prints p50/p95 then exits
```

Logging uses env_logger: `RUST_LOG=debug npm run tauri dev` prints every metric sample.

## Layout

```
src/                          React UI (one window, label "main")
  App.tsx                     search box, result list, keyboard handling, bench typing
  lib/ipc.ts                  typed wrappers for every command and event (keep in sync with Rust)
  lib/perf.ts                 afterNextPaint(), report(): latency instrumentation
  index.css                   all styles (dark, translucent over native vibrancy)
src-tauri/
  tauri.conf.json             window config (hidden, transparent, hudWindow effect), CSP, bundle
  Info.plist                  LSUIElement=true (agent app, no Dock icon)
  icons/tray/                 menu bar template icon
  src/lib.rs                  entry: builds AppState, registers providers, plugins, commands
  src/panel.rs                NSPanel conversion, show/hide/toggle, positioning, on_main()
  src/hotkey.rs               global shortcut from config → panel::toggle
  src/tray.rs                 menu bar icon and menu
  src/commands.rs             #[tauri::command]s: search, activate, hide, report_metric, metrics_summary
  src/search.rs               SearchEngine: nucleo matching + frecency boost → ResultRow
  src/frecency.rs             launch counts/recency, persisted to frecency.json
  src/config.rs               config.json (hotkey, app_dirs, ...), defaults written on first run
  src/metrics.rs              latency samples → p50/p95 log lines
  src/bench.rs                HEADLAMP_BENCH self-benchmark
  src/providers/mod.rs        Provider trait, Item, Outcome, Registry, global ids
  src/providers/apps/         first provider: scan.rs, icons.rs (icon:// scheme), watch.rs
```

## How a search works

1. A keystroke in `App.tsx` calls `ipc.search(q)` with a sequence number. Stale responses are dropped.
2. `commands::search` (async, off the main thread) locks frecency and calls `SearchEngine::search`.
3. For each provider, `catalog()` items are fuzzy-matched on title and keywords
   (keywords cost `KEYWORD_PENALTY`), and `query()` items arrive pre-scored. Each
   gets `Frecency::boost` added (at most 48). Results sort by score, then shorter
   title, then alphabetically. Title match indices are returned for highlighting.
4. Enter calls `activate(globalId)` → `Provider::activate` → `Outcome::Hide`
   hides the panel → frecency is recorded.

An empty query returns every catalog item, most-used first.

## Adding a provider (clipboard, windows, AI chat, stdio extensions...)

1. Create `src-tauri/src/providers/<name>/mod.rs` and implement `Provider`:
   - `id()`: short and stable, no `:`. It prefixes global ids (`"<id>:<item>"`)
     stored in frecency.json, so never rename it.
   - Static lists: return an `Arc<Vec<Item>>` snapshot from `catalog()`. Refresh it
     behind a `RwLock`, as `AppsProvider::rescan` does.
   - Computed results (calculator, AI prompt row, extension output): implement
     `query()` and return scores on nucleo's scale (a good short prefix match is
     about 70–100).
   - `start()` runs once in setup on the main thread. Spawn threads there; don't block.
   - `activate()` runs off the main thread. Return `Outcome::KeepOpen` to keep the panel up.
2. Add `pub mod <name>;` in `providers/mod.rs` and register it in `lib.rs`
   (`Registry::new(vec![apps.clone(), ...])`).
3. Icons: use any URL the webview can load in `Item::icon`. For generated images,
   add a path under the `icon://` scheme (`providers/apps/icons.rs`) or register a
   new scheme in `lib.rs` and allow it in the CSP in `tauri.conf.json`.

Planned providers that need UI beyond a list (AI chat, clipboard preview) should
add a view switch in `App.tsx` and an `Outcome` variant, rather than putting
their logic in the UI. External extensions are expected to be child processes
speaking JSON over stdio, wrapped by a single `extensions` provider.

The AI chat provider must work with **any OpenAI-compatible API**, not one
vendor (Nano-GPT is only one option). Configure it with a base URL, API key and
model name, and talk to the standard `/v1/chat/completions` endpoint with
streaming. Don't hard-code vendor-specific endpoints or fields.

## Conventions and gotchas

- **Main thread:** every NSPanel/AppKit call must run on the main thread. Use
  `panel::on_main(app, |app| ...)`. `panel::hide` already does this. Sync Tauri
  commands run on the main thread and async ones don't.
- **The window is never closed or reloaded.** It's created hidden and toggled with
  show/hide so showing is instant. The UI resets its state on `panel:hidden`.
- The panel is **non-activating** (`StyleMask::nonactivating_panel`): it takes
  keys without activating the app, and the previous app keeps focus when it
  hides. Losing key status (`window_did_resign_key`) hides it. Its level is
  `Status`, with `full_screen_auxiliary | can_join_all_spaces`, so it shows over
  full-screen apps.
- tauri-nspanel replaces the window delegate, so don't rely on Tauri window
  focus or blur events for the panel. Use the `LauncherPanelEvents` handler in
  `panel.rs`.
- `tauri_panel!` imports AppKit names (`MainThreadMarker`, `NSEvent`, `NSPoint`,
  `NSRect`...) into `panel.rs`. Don't import them again there.
- Activation policy is Accessory (set in setup and via `LSUIElement`), so there's
  no Dock icon or app menu.
- Keep the hot path allocation-light: search runs on every keystroke. Check
  `search_core_us` and `key_to_results_ms` with the bench before and after you change it.
- Config changes need a restart (no live reload yet). New config fields need
  `#[serde(default)]`-compatible defaults in `Config::default()`.
- Logging: `log::info!` for lifecycle, `log::debug!` for per-event noise. No `println!`.
- Rust uses edition 2024 with `cargo fmt` default style. The UI uses strict TS and
  function components, with no state library yet.
- Commits: small and focused, imperative subject lines.
