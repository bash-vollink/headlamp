# Headlamp

A fast, personal macOS launcher (Raycast replacement), built with Tauri 2: a
Rust core and a React + TypeScript UI. Press **Option+Space**, type, hit Enter.

Status: application search, plus an **extension system**: extensions in any
language, speaking JSON-RPC over stdio, with list/detail/form views. A Bitwarden
extension is included. Clipboard history, window management and AI chat come
later as *providers*; see [AGENTS.md](AGENTS.md).

## Requirements

- macOS 13+ (developed on macOS 26, Apple Silicon)
- Xcode or the Command Line Tools
- Rust 1.92+ (rustup or Homebrew)
- Node 20+ and npm

## Run (development)

```bash
npm install
npm run tauri dev
```

There's no Dock icon. Look for the lamp icon in the menu bar (Open / Rescan
Applications / Open Config Folder / Quit) and press **Option+Space**.

## Build a release app

```bash
scripts/build.sh --install
```

This builds the release app, signs it with your **Developer ID Application**
identity (hardened runtime, secure timestamp), notarizes it with `notarytool`
(keychain profile `bv-notary`), staples the ticket and verifies it with
`codesign` and `spctl`. With `--install` it then quits the running Headlamp,
replaces `/Applications/Headlamp.app` and relaunches it. Add it to Login Items
to start it at login.

| Option | Effect |
| --- | --- |
| `--install` | Install to /Applications and relaunch |
| `--no-notarize` | Sign only (faster; fine for this Mac, rejected by Gatekeeper elsewhere) |
| `--skip-build` | Re-sign/notarize the existing bundle |
| `HEADLAMP_SIGN_IDENTITY=<sha1>` | Pick the identity when you have several |
| `HEADLAMP_NOTARY_PROFILE=<name>` | Use another `notarytool store-credentials` profile |

One-time setup of the notary profile (stored in your login Keychain):

```bash
xcrun notarytool store-credentials bv-notary --apple-id <Apple ID> --team-id <Team ID>
```

It prompts for an app-specific password (account.apple.com → App-Specific Passwords).
An App Store Connect API key works too: `--key AuthKey_X.p8 --key-id X --issuer <id>`.

On rejection the script prints the submission id and the notarization log.
Because the signature is stable, macOS should keep Keychain and Accessibility grants
across rebuilds (after you grant them once for the signed app).

`npm run tauri build` alone still produces an unsigned
`src-tauri/target/release/bundle/macos/Headlamp.app`.

## Use

| Key | Action |
| --- | --- |
| Option+Space | Show / hide |
| type | Fuzzy filter |
| ↑ ↓ or Ctrl+P / Ctrl+N | Move selection |
| Enter (or click) | Launch, then hide |
| Esc | Hide (it also hides when you click elsewhere) |

Results are ranked by fuzzy match score plus a boost for apps you launch often
and recently.

## Configuration

`~/Library/Application Support/dev.headlamp.launcher/config.json` is created on
first run:

```json
{
  "hotkey": "Alt+Space",
  "app_dirs": ["/Applications", "/System/Applications", "/System/Applications/Utilities",
               "~/Applications", "/System/Library/CoreServices/Finder.app"],
  "rescan_interval_secs": 600,
  "max_results": 50,
  "extension_dev_paths": []
}
```

`hotkey` uses the tauri-plugin-global-shortcut syntax (`Alt+Space`,
`CmdOrCtrl+Shift+Space`, ...). Restart Headlamp after editing.

Other files: launch history at `.../dev.headlamp.launcher/frecency.json`;
icon cache at `~/Library/Caches/dev.headlamp.launcher/icons/` (safe to delete).

## Clipboard history

Headlamp records what you copy (text, rich text, links, files and images, with the
app it came from) and keeps it in `~/Library/Application Support/dev.headlamp.launcher/clipboard.sqlite`
(readable only by you). Open it with **Cmd+Shift+V** or the "Clipboard History"
command:

| Key | Action |
| --- | --- |
| type | Search (all words must match; the source app's name counts) |
| Enter | Paste into the app you were in |
| ⌘C | Copy to the clipboard and close |
| ⌘⇧V | Paste as plain text (rich text and files) |
| ⌘P | Pin / unpin (pinned items are never deleted by retention) |
| ⌃⌫ | Delete the entry |
| ⌘⇧P | Pause / resume recording (also in the menu bar and as a command) |
| ⌘⇧⌫ | Clear history (keeps pinned items) |
| ⌘K | All actions |

Pasting needs **Accessibility** permission (System Settings → Privacy & Security →
Accessibility → Headlamp); Headlamp explains and offers "Copy Instead" until it's granted.

Never recorded: copies marked concealed or transient by the app (password managers,
Headlamp's own Bitwarden extension; see nspasteboard.org) and copies made while one of
`clipboard.ignored_apps` is frontmost (Bitwarden, 1Password, Keychain Access and
Passwords by default). Settings in `config.json` (restart after editing):

```json
"clipboard": {
  "enabled": true,
  "hotkey": "Cmd+Shift+V",
  "retention_days": 30,
  "max_entries": 1000,
  "ignored_apps": ["com.bitwarden.desktop", "1Password", "com.apple.keychainaccess"],
  "poll_interval_ms": 300,
  "max_image_mb": 25
}
```

Set `"hotkey": ""` to turn the hotkey off (Cmd+Shift+V is also "Paste and Match Style"
in many apps). Leave out any key to keep its default.

## Window management

Search for a window command ("left half", "maximize", "next display"…) and press
Enter: it moves the focused window of the app you were in. Commands: left / right /
top / bottom half, the four quarters, left / center / right third, left / right two
thirds, maximize, almost maximize (90 %), center, restore previous size, and move to
the next / previous display (keeping the window's relative size and position). Every
layout respects the menu bar and the Dock of the display the window is on.

Needs **Accessibility** permission (the same switch as pasting); without it the
command explains how to allow it.

Global hotkeys are off by default. To add some, map command ids to shortcuts in
`config.json` and restart:

```json
"window_hotkeys": {
  "left-half": "Ctrl+Alt+Left",
  "right-half": "Ctrl+Alt+Right",
  "top-half": "Ctrl+Alt+Up",
  "bottom-half": "Ctrl+Alt+Down",
  "maximize": "Ctrl+Alt+Enter",
  "center": "Ctrl+Alt+C",
  "restore": "Ctrl+Alt+Backspace",
  "next-display": "Ctrl+Alt+Cmd+Right",
  "previous-display": "Ctrl+Alt+Cmd+Left"
}
```

Ids: `left-half right-half top-half bottom-half top-left top-right bottom-left
bottom-right left-third center-third right-third left-two-thirds right-two-thirds
maximize almost-maximize center restore next-display previous-display`.

## AI chat

Works with **any OpenAI-compatible API**: OpenAI, Nano-GPT, OpenRouter, Groq,
Together, a local Ollama / LM Studio / llama.cpp server, and so on. Nothing is tied to
one vendor: Headlamp only uses `GET {base}/models` and `POST {base}/chat/completions`
(streamed with `stream: true`; servers that answer with plain JSON work too).

1. Run **Manage AI Providers** → it opens "Add AI Provider".
2. Fill in a name, the **base URL** (the part before `/chat/completions`, e.g.
   `https://nano-gpt.com/api/v1`, `https://api.openai.com/v1`, `http://localhost:11434/v1`),
   and the **API key** (stored in your Keychain; leave empty for local servers).
3. Press **⌘M** to fetch the model list and pick a default model, then **Save**.
   Optional: system prompt, temperature, extra headers (`Name: value` per line).

Use it:

- Type a question in the main search: the last two rows are **Ask AI: …** (opens a
  chat and sends it) and **Quick Answer: …** (a short answer, not saved unless you
  continue it with ⌘S or a follow-up).
- **AI Chat** starts an empty conversation; **AI Conversations** reopens or deletes
  saved ones (stored in `ai.sqlite` in the app data folder, readable only by you).
- In a chat: Enter sends (Shift+Enter for a new line), **Esc** stops a streaming
  answer (and goes back when idle), ⌘. stops, ⌘⇧C copies the last answer, code blocks
  have a Copy button, ⌘M switches model, ⌘N starts a new chat, ⌘Y lists saved chats.
- Errors say what's wrong: rejected key (401/403), wrong base URL (404 on the
  endpoint), unknown model, or the server unreachable.

Provider settings live in `ai-providers.json` in the config folder (no keys in it);
the default provider is the one marked "default" in Manage AI Providers (⌘D).

To try it without a real key: `python3 scripts/mock-openai.py` and add a provider
with base URL `http://127.0.0.1:8787/v1`.

## Extensions

Extensions live in `~/Library/Application Support/dev.headlamp.launcher/extensions/<id>/`,
or anywhere listed in `extension_dev_paths` in `config.json` (reloaded on change):

```json
{ "extension_dev_paths": ["~/Code/headlamp/extensions/examples/hello-ts", "~/Code/headlamp/extensions/bitwarden"] }
```

Their commands show up in the main search. In extension views, Enter runs the primary
action, ⌘K lists all actions and Esc goes back. Each extension gets a
"Configure <name>" item for its preferences.

- Write one: [docs/extensions/](docs/extensions/README.md) (start with the
  [guide](docs/extensions/guide.md), or hand an agent the [prompt](docs/extensions/agent-prompt.md)).
- Test one without the GUI: `Headlamp.app/Contents/MacOS/headlamp ext test <dir>`.
- Install one: `headlamp ext install <dir> [--link]`.
- Bitwarden: see [extensions/bitwarden/README.md](extensions/bitwarden/README.md)
  (needs `brew install bitwarden-cli` and `bw login`).

## Tests and benchmarks

```bash
cd src-tauri && cargo test     # Rust unit tests
npm run test:ext               # validate + harness-test every extension
npm run typecheck:ext && npm run lint
```

```bash
HEADLAMP_BENCH=30 src-tauri/target/release/bundle/macos/Headlamp.app/Contents/MacOS/headlamp
```

Bench mode shows and hides the panel 30 times through the hotkey code path while
the UI types test queries, then logs p50/p95 latencies and exits.
`HEADLAMP_BENCH_HOLD_MS` sets how long each show lasts. Normal runs log a
summary every 20 samples, and again on Quit.

Release build, M-series Mac, 161 apps, 60 Hz display:

| Metric | p50 | p95 |
| --- | --- | --- |
| Hotkey handler → panel ordered front (native) | 2.6 ms | 12 ms |
| Hotkey handler → UI event received | 0.7 ms | 2.2 ms |
| **Hotkey handler → panel painted** | **32 ms** | **40 ms** |
| Rust search core | 0.08 ms | 0.23 ms |
| Search IPC round trip (UI) | 2 ms | 5 ms |
| **Keystroke → results painted** | **18 ms** | **27 ms** |
| App index at startup | 53 ms | |
| Icon prewarm (background, cold cache) | 236 ms | |

"Painted" means after the next frame the webview renders (rAF plus a posted
task). Both headline numbers are about two 60 Hz frames and one frame: what's
left is display pipeline time, not Rust or IPC.
