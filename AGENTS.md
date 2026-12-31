# AGENTS.md: working in Headlamp

A macOS launcher: Tauri 2 (Rust core) and a React + TypeScript UI in a
non-activating NSPanel. Read this before you change anything.

## Commands

```bash
npm install                 # once
npm run tauri dev           # run with hot-reloading UI (Rust rebuilds on save)
npm run tauri build         # unsigned release .app → src-tauri/target/release/bundle/macos/
scripts/build.sh --install  # build + sign + notarize + install to /Applications + relaunch
cd src-tauri && cargo test  # Rust unit tests (search ranking, frecency)
npm run build               # type-check + bundle the UI only
HEADLAMP_BENCH=30 <binary>  # latency benchmark, prints p50/p95 then exits
npm run test:ext            # validate + harness-test every extension in the repo
npm run ext -- test <dir>   # headless extension harness (= `headlamp ext test <dir>`)
npm run ext -- new <dir>    # scaffold an extension; `ext install owner/repo` installs from git
npm run typecheck:ext       # type-check the TS SDK and examples
npm run lint                # oxlint for the UI
```

**Whenever there are new user-testable changes, run `scripts/build.sh --install`**
so the user can test the signed, notarized build from /Applications. It needs the
Developer ID identity and the `bv-notary` notarytool profile (override with
`HEADLAMP_NOTARY_PROFILE`; created by the user with `xcrun notarytool
store-credentials bv-notary …`) in the user's keychain; never print or copy those credentials. Check the install with
`pgrep -fl Headlamp`, `codesign --verify --deep --strict` and `spctl -a -vv`, not
with synthetic keypresses. The app quits cleanly on SIGTERM (stops extensions).
Entitlements live in `src-tauri/Entitlements.plist` (only apple-events, for Script Commands).
Rebuild before running `target/debug/headlamp <subcommand>`: a binary that doesn't know the
subcommand starts a second GUI.

**Releases:** pushing a `vX.Y.Z` tag runs `.github/workflows/release.yml` (see README →
Releases and updates). Never print or copy the update signing key
(`~/.tauri/headlamp-updater.key`, password in the Keychain) or any repository secret.

**Versions:** before a build the user will test, bump with `scripts/version.sh minor`
(features) or `patch` (fixes) and commit it with the change. The build number is the
git commit count (set by build.sh), so commit before building.

`HEADLAMP_HOTKEY="Ctrl+Alt+Shift+Space"` overrides the configured hotkey, so a dev
build can run next to an installed Headlamp without both grabbing Option+Space.

**Extensions:** everything about writing, testing and debugging extensions is in
[docs/extensions/](docs/extensions/README.md): [guide](docs/extensions/guide.md),
[protocol](docs/extensions/protocol.md), [manifest](docs/extensions/manifest.md),
[cookbook](docs/extensions/cookbook.md), [testing](docs/extensions/testing.md),
[troubleshooting](docs/extensions/troubleshooting.md) and an
[agent prompt](docs/extensions/agent-prompt.md). Read the guide before writing one.

Logging uses env_logger: `RUST_LOG=debug npm run tauri dev` prints every metric sample.

## Layout

```
src/                          React UI (one window, label "main")
  App.tsx                     search box, result list, keyboard handling, bench typing
  lib/ipc.ts                  typed wrappers for every command and event (keep in sync with Rust)
  lib/perf.ts                 afterNextPaint(), report(): latency instrumentation
  lib/keys.ts, markdown.ts    shortcut matching/formatting; markdown with raw HTML escaped
  lib/listState.ts            per-view search text and selection, kept across push/pop
  components/ExtensionView.tsx list/detail/form/error views for extension sessions
  components/ScriptsPage.tsx  Settings → Script Commands; Spans.tsx: colored script output
  components/ActionsMenu.tsx  the ⌘K menu; Footer.tsx: toast + primary action hint
  components/SettingsWindow.tsx the Settings window (second webview, `index.html?window=settings`, see main.tsx):
                              sidebar, hotkey/shortcut lists with key recorder, Answers, extension preference pages
  lib/keymap.ts               the launcher's in-app keys (⌘K, ⌘,, ⌃N/⌃P, ⌘R) from config; use key('name'), never hard-code
  index.css                   all styles (dark, translucent over native vibrancy)
src-tauri/
  tauri.conf.json             window config (hidden, transparent, hudWindow effect), CSP, bundle
  Info.plist                  LSUIElement=true (agent app, no Dock icon)
  icons/tray/                 menu bar template icon
  src/lib.rs                  entry: builds AppState, registers providers, plugins, commands
  src/panel.rs                NSPanel conversion, show/hide/toggle, positioning, on_main()
  src/hyper.rs                Hyper Key: key → F18 mapping (IOKit, merged into each device's own list), HID event
                              tap adding ⌃⌥⇧⌘ while F18 is held, Caps Lock toggle via IOKit
  src/updates.rs              update checks (tauri-plugin-updater, GitHub Releases latest.json), Install/Later prompt
  src/version.rs              version (CARGO_PKG_VERSION) + build number/commit from build.sh env
  src/hotkey.rs               global hotkeys from config (launcher, clipboard, win:*, any command); apply() re-registers live
  src/settings.rs             "Headlamp Settings" item, the Settings window (open_page, Edit menu while focused),
                              Install from Git / Create Extension pages (settings_ext_* commands; extensions::
                              set_dev_paths and reload_now apply changes without a restart),
                              settings_* commands (save config.json, apply live)
  src/answers/                inline answers ("answer" provider): calc.rs (expression parser), units.rs
                              (conversions), gazetteer.rs (offline city list, data/cities.tsv.gz from GeoNames),
                              distance.rs (offline great-circle; opt-in Photon/OSRM on a debounced worker)
  src/tray.rs                 menu bar icon and menu
  src/commands.rs             #[tauri::command]s: search, activate, hide, report_metric, metrics_summary
  src/search.rs               SearchEngine: nucleo matching + frecency boost → ResultRow
  src/frecency.rs             launch counts/recency, persisted to frecency.json
  src/config.rs               config.json (hotkey, app_dirs, ...), defaults written on first run
  src/metrics.rs              latency samples → p50/p95 log lines
  src/bench.rs                HEADLAMP_BENCH self-benchmark
  src/providers/mod.rs        Provider trait, Item, Outcome, Registry, global ids
  src/providers/apps/         first provider: scan.rs, icons.rs (icon:// scheme), watch.rs
  src/main.rs                 `headlamp ext …` goes to the harness CLI, `headlamp script …` to the script CLI, `headlamp login-item …` to start at login; anything else starts the GUI
  src/extensions/             extension system (see docs/extensions/)
    schema.rs                 embeds extensions/schema/protocol.schema.json; validate(def, value)
    rpc.rs                    JSON-RPC 2.0 parsing/building, error codes
    manifest.rs, discovery.rs headlamp.json loading + extra checks; installed + dev paths, watcher
    process.rs                one child process: stdio framing, timeouts, cancel, stderr → log, kill
    runtime.rs                lazy start, per-extension start lock, idle reaper, run_command/action
    host.rs                   `trait Host`: what an extension can ask of the host (UI, clipboard, ...)
    gui.rs                    GuiHost: sessions/view stacks → `ext:session` events, prefs, storage, ext_* commands
    provider.rs               ExtensionsProvider: extension commands in the main search
    harness.rs                `headlamp ext validate|test|install|update|uninstall|list|new`: HarnessHost records + redacts
    install.rs                installs from git: parse owner/repo|URL[#ref], shallow clone (no hooks/prompts),
                              find manifests (depth 3), staged copy, .headlamp-source.json, update/uninstall
    scaffold.rs               `ext new` / Create Extension template (TS or Python, test, CI, AGENTS.md); SDK via include_str!
  src/clipboard/              clipboard history provider ("clip"): mod.rs (watcher, catalog, HistoryView),
                              capture.rs (pasteboard read/write, skip rules), store.rs (SQLite, retention, search)
  src/windows/                window management provider ("win"): mod.rs (commands, restore, explainer view),
                              geometry.rs (pure placement math, AX coordinates, tests), ax.rs (AXUIElement FFI)
  src/files/                  file search provider ("files"): mod.rs (Search Files view, tiered gather(),
                              fallback row), backend.rs (platform-neutral Request/Hit/Backend, scopes, exclusions),
                              spotlight.rs (macOS MDQuery backend, async on the worker's run loop, cancellable),
                              rank.rs (ordering), os.rs (open/reveal/Quick Look/trash/open with), preview.rs
                              (icon://localhost/file/{icon,thumb}/…: Finder icons, qlmanage thumbnails)
  src/ai/                     AI chat provider ("ai"): mod.rs (catalog, Ask AI / Quick Answer fallbacks,
                              ChatView, ConversationsView, ProvidersView), client.rs (OpenAI-compatible HTTP +
                              SSE, error mapping, in-process mock server for tests), profiles.rs
                              (ai-providers.json; keys in Keychain service dev.headlamp.launcher.ai), store.rs
  src/scripts/                Script Commands provider ("script"): meta.rs (Raycast header format), scan.rs (folders),
                              run.rs (processes), ansi.rs (colors), icons.rs, create.rs (templates), cli.rs
                              (`headlamp script check|run`), mod.rs (launching by mode, inline refresh, views)
  src/platform/               hud.rs (floating message while the panel is closed), clipboard.rs (concealed, expiring), keychain.rs, paste.rs (AX + Cmd+V), login_item.rs (start at login via SMAppService; macOS holds the state, not config.json), shellenv.rs (login PATH), signals.rs (SIGTERM → clean exit)
extensions/
  schema/protocol.schema.json SOURCE OF TRUTH for the manifest, views and every method
  sdk/typescript/             protocol.ts (types) + headlamp.ts (SDK); sdk/python/headlamp.py
  examples/                   hello-ts, unicode-py (raw), hello-py-helper; each has test/harness.json
  test-fixtures/misbehaving/  a deliberately broken extension for failure handling
docs/script-commands.md       Script Commands: header, modes, arguments (keep in step with src/scripts/meta.rs)
examples/scripts/             one script per mode; a cargo test checks they load without warnings
docs/extensions/              agent-oriented extension docs
scripts/                      build.sh (sign/notarize/install; build number = git commit count),
                              (--release: signed update files), version.sh (bump the version in package.json/Cargo.toml/tauri.conf.json), test-extensions.sh, sync-sdk.sh,
                              mock-openai.py (local OpenAI-compatible server for trying AI chat)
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
their logic in the UI. External extensions are child processes speaking JSON-RPC
over stdio, all wrapped by the `ext` provider (`src/extensions/`).

## Built-in features with views (native sessions)

Built-in features (clipboard history, window management, AI chat) reuse the
extension view stack instead of adding UI code: implement
`extensions::gui::NativeHandler` (`query`, `action`, `popped`, `ended`) and call
`GuiHost::start_native(source, title, handler, first_view)`. Views are the same
JSON as `ui/render` (list/detail/form, actions, shortcuts, ⌘K), so keep them valid
against `protocol.schema.json` (`clipboard::tests` validates its list items).
Handler calls arrive on worker threads; the returned `NativeUi` renders, pushes,
pops, toasts and closes the panel. Activate from `Provider::activate` and return
`Outcome::KeepOpen`. Images can be served under the `icon://localhost/<feature>/…`
scheme (see `clipboard_image` in `lib.rs`).

AI rules: talk only to `{base}/models` and `{base}/chat/completions` with standard
fields (no vendor-specific endpoints or parameters); keys stay in the Keychain and
never appear in logs, files or test output; log only host, model, sizes and error
kinds, never prompts or answers. Test against `client::mock` (in-process) or
`scripts/mock-openai.py`, never a real API key. The chat uses a host-only `"chat"`
view type (`ChatView` in `src/lib/ipc.ts`, `ChatBody` in `ExtensionView.tsx`); it is
not part of the extension protocol. Rows with `Item::kind == "Fallback"` always sort
last (`search.rs`), and providers can opt items out of frecency
(`Provider::record_frecency`).

Window rules: keep placement math in `windows/geometry.rs` (pure, AX space: origin
top-left of the primary display, y down) and test new layouts there; AppKit
screen queries must run on the main thread (`windows::screens` handles it).

File search rules: keep backends behind `files::backend::Backend` (a Linux port adds a
backend and the `os.rs` branches, nothing else); filtering, tiers and ranking stay
platform-neutral and tested in `rank.rs`/`backend.rs`. Spotlight can't query
`kMDItemPath`, so exclusions are post-filters, and a scope that directly contains an
excluded folder is split into its children so Spotlight never gathers ~/Library.
`cargo test files::tests::live -- --ignored --nocapture` runs real searches.

Script rules: never log arguments or output. The header format is Raycast's; don't add keys
or change what one means, so scripts stay portable. The `"output"` view is host-only, like
`"chat"`. macOS holds Headlamp responsible for what scripts do, hence the apple-events
entitlement and `NSAppleEventsUsageDescription`.

Clipboard rules: never log or print clipboard content (only kinds, sizes, counts);
tests use a private `NSPasteboard::pasteboardWithUniqueName()`, never the general
pasteboard.

## Changing the extension protocol

1. Edit `extensions/schema/protocol.schema.json` first (add the `$defs` and an
   `x-methods` entry with direction, kind, params, result and capability). Rust
   validates against it at runtime, so a schema change is a behavior change.
2. Update `extensions/sdk/typescript/protocol.ts` by hand to match, then the SDKs
   (`headlamp.ts`, `headlamp.py`), then `npm run ext:sync-sdk` to copy the TS SDK
   into examples that vendor it (hello-ts). External extensions (e.g.
   bash-vollink/headlamp-extensions) vendor their own copy; update them too.
3. Handle it in `process.rs` (incoming dispatch), `host.rs` (trait), `gui.rs` and
   `harness.rs` (both hosts), and the UI (`ipc.ts`, `ExtensionView.tsx`) if visible.
4. Document it in `docs/extensions/protocol.md`, then run `npm run typecheck:ext`
   and `npm run test:ext`. Bump `x-protocolVersion` only for breaking changes.

The AI chat provider must work with **any OpenAI-compatible API**, not one
vendor (Nano-GPT is only one option). Configure it with a base URL, API key and
model name, and talk to the standard `/v1/chat/completions` endpoint with
streaming. Don't hard-code vendor-specific endpoints or fields.

## Conventions and gotchas

- **Main thread:** every NSPanel/AppKit call must run on the main thread. Use
  `panel::on_main(app, |app| ...)`. `panel::hide` already does this. Sync Tauri
  commands run on the main thread and async ones don't.
- **The Settings window** (label `settings`) is the exception: a normal, activating
  window created on demand by `settings::open_page` and destroyed on close. Events for
  it go through `emit_to("settings", …)` or `emit` (both windows); the panel's events
  use `emit_to(panel::LABEL, …)`. Its capabilities are in `capabilities/default.json` and `capabilities/settings.json`
  (window dragging: the title bar is an overlay, so `data-tauri-drag-region` strips need
  `core:window:allow-start-dragging`).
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
- `AppState::config` is a `RwLock<Config>`; settings commands change it, save it
  (`Config::save`) and apply hotkeys/keymap/action overrides live. Other fields still
  need a restart. New config fields need `#[serde(default)]`-compatible defaults in
  `Config::default()`.
- Keyboard: in-app keys go through `lib/keymap.ts` (user-editable). Action shortcuts
  in views can be remapped by the user: `GuiHost::emit_session` rewrites them from
  `config.action_shortcuts` (`"<source>#<action id>"`) and records seen actions in
  `seen-actions.json`. Keep action ids stable.
- Inline answers must never block a keystroke: anything slow (network) runs on a
  worker and emits `search:refresh` when done (see `answers/distance.rs`).
- Logging: `log::info!` for lifecycle, `log::debug!` for per-event noise. No `println!`.
- Rust uses edition 2024 with `cargo fmt` default style. The UI uses strict TS and
  function components, with no state library yet.
- Extension safety: every message from an extension is schema-validated and
  capability-checked before it has any effect; never bypass that. Extensions never
  block the main thread (all their I/O is on worker threads) and are killed by
  process group. Secrets (concealed copies, secret prefs, password fields,
  `secrets/*`) must never reach logs or harness transcripts.
- Don't trigger copy actions in GUI tests on a machine someone is using: they
  overwrite the real clipboard. Use the harness, which records instead.
- Commits: small and focused, imperative subject lines.
