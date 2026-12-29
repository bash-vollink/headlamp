# Headlamp

A fast, personal macOS launcher (Raycast replacement), built with Tauri 2: a
Rust core and a React + TypeScript UI. Press **Option+Space**, type, hit Enter.

Status: application search, plus an **extension system**: extensions in any
language, speaking JSON-RPC over stdio, with list/detail/form views and their own icons, installable
from git repositories. [bash-vollink/headlamp-extensions](https://github.com/bash-vollink/headlamp-extensions) has Bear, Antinote and
Bitwarden (vault search and a live authenticator) extensions. Clipboard history, window management, file search and AI chat are
built-in *providers*; see [AGENTS.md](AGENTS.md).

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

### Versions and build numbers

The version (semver, `CFBundleShortVersionString`) is in `package.json`,
`src-tauri/Cargo.toml` and `src-tauri/tauri.conf.json`; a test checks they agree.
Change it with:

```bash
scripts/version.sh            # show version and build number
scripts/version.sh patch      # or minor, major, or an exact X.Y.Z
```

The build number (`CFBundleVersion`) is the git commit count, set by
`scripts/build.sh`, so every committed build has a higher one. The app shows both
(plus the commit, with `-dirty` for uncommitted changes) at the bottom of the
Settings sidebar, in the menu bar menu, and with `headlamp --version`. Builds made
without build.sh say "dev build".

### Releases and updates

Installed copies check GitHub Releases (`bash-vollink/headlamp`, the
`latest.json` asset) a minute after launch and every 6 hours, and ask
**Install and Restart** or **Later** when a newer version is out. "Later" waits until
the next launch; the menu bar menu then shows **Install Update …**. **Check for
Updates** is in the search, the menu bar menu and the Settings sidebar. Dev builds only
check when asked. `"check_for_updates": false` in config.json turns background checks off.

Updates are verified with the update signing key (public half in
`tauri.conf.json` → `plugins.updater`, with `requireSignedVersion` so an old release
can't be passed off as new) on top of Apple's Developer ID signature and notarization.
The private key is `~/.tauri/headlamp-updater.key`; its password is in the Keychain
(`headlamp-updater-key-password`). **Back both up** (e.g. in your password manager): without
them, installed copies can't take updates and need one manual reinstall.

To publish a release, bump the version and push a tag; `.github/workflows/release.yml`
tests, builds, signs, notarizes, signs the update and creates the release:

```bash
scripts/version.sh minor
git commit -am "Release $(node -p 'require("./package.json").version')"
git tag -a "v$(node -p 'require("./package.json").version')" -m Release && git push --follow-tags
```

`scripts/build.sh --release` makes the same update files locally
(`src-tauri/target/release/bundle/updater/`).

One-time repository secrets for the workflow (run in the repo; `gh secret set` reads
the value from stdin or prompts, so nothing lands in your shell history):

```bash
# Developer ID certificate: Keychain Access → My Certificates → "Developer ID Application: …"
# → Export… → Headlamp.p12 with a password. Delete the .p12 afterwards.
base64 -i Headlamp.p12 | gh secret set MACOS_CERTIFICATE_P12
gh secret set MACOS_CERTIFICATE_PASSWORD
# Notarization: App Store Connect → Users and Access → Integrations → Team Keys → +
# (Developer access) → download AuthKey_<ID>.p8 (only once!).
base64 -i AuthKey_XXXXXXXXXX.p8 | gh secret set NOTARY_API_KEY_P8
gh secret set NOTARY_API_KEY_ID
gh secret set NOTARY_API_ISSUER
# Update signing key
gh secret set TAURI_SIGNING_PRIVATE_KEY < ~/.tauri/headlamp-updater.key
security find-generic-password -a "$USER" -s headlamp-updater-key-password -w | gh secret set TAURI_SIGNING_PRIVATE_KEY_PASSWORD
```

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
  "app_dirs": [],
  "rescan_interval_secs": 600,
  "max_results": 50,
  "extension_dev_paths": []
}
```

Apps are always found in the standard places: `/Applications` (and its sub-folders),
`/System/Applications` (+ `Utilities`), `/System/Library/CoreServices/Applications`
(Keychain Access, Directory Utility, Archive Utility…), Finder, `~/Applications` and
Xcode's bundled tools (Simulator, Instruments). `app_dirs` adds more folders (or single
`.app` paths); older config files that list some standard folders keep working.

`hotkey` uses the tauri-plugin-global-shortcut syntax (`Alt+Space`,
`CmdOrCtrl+Shift+Space`, ...). Hotkeys and shortcuts are easier to change in
Settings (below); other fields need a restart after editing.

## Settings: hotkeys and keyboard shortcuts

Open **Headlamp Settings** from the search, with **⌘,** in the panel, or from the menu
bar icon. It's a normal window with a sidebar: General, Global Hotkeys, Keyboard Shortcuts,
Hyper Key, Answers, and a page per extension (its preferences, a hotkey for each of its commands,
its permissions). Changes are saved to `config.json` (extension preferences to
`extension-preferences.json`, secrets to the Keychain) and apply immediately. ⌘W closes
it, ⌃Tab moves between pages.

- **General**: *Start at login* opens Headlamp when you log in. macOS keeps this setting
  (it's also in System Settings → General → Login Items), so it isn't in `config.json`.
  Only a copy in an Applications folder can use it. From a terminal:
  `/Applications/Headlamp.app/Contents/MacOS/headlamp login-item [status|on|off]`.
- **Global Hotkeys**: the launcher hotkey and a hotkey for *any* command or app in the
  search (extension commands, Clipboard History, window commands, AI chat, Settings…).
  Select a row, press Enter (or click it), then type the shortcut (Esc cancels, ⌫
  removes it; ⌃⌫ removes without recording). Global hotkeys are paused while you record, so you can
  press the current launcher hotkey. A shortcut that's taken by another command, or
  that macOS/another app won't give up, is refused with a message. Rows in the search
  show their hotkey.
- **Keyboard Shortcuts**: the launcher's own keys (Actions menu ⌘K,
  Settings ⌘,, next/previous item ⌃N/⌃P, retry ⌘R) and every action shortcut of
  extensions and built-in features (they appear after you've seen them once). ⌘⌫
  resets a row to its default. Arrows, Enter and Esc are fixed.

- **Hyper Key**: turns one key (Caps Lock by default, or Right ⌘/⌥/⌃/⇧) into
  ⌃⌥⇧⌘ (or ⌃⌥⌘ with *Include Shift* off). Record hotkeys while holding it; they show as
  ✦ (e.g. ✦T) and don't clash with app shortcuts. A quick press alone toggles Caps Lock,
  sends Escape, or does nothing. Needs Accessibility permission (the page offers the
  prompt). Headlamp maps the key to F18 with `hidutil` (keeping your other key
  mappings) and turns F18 into the modifiers with an event tap; the mapping is removed
  when you turn it off or quit Headlamp, and cleaned up on the next start after a crash.
  Config: `hyper` = `{"enabled", "key", "include_shift", "alone"}`.

In `config.json`: `hotkey`, `clipboard.hotkey`, `window_hotkeys` (window commands),
`command_hotkeys` (global id → shortcut, e.g. `"ext:bitwarden/search": "Cmd+Alt+B"`),
`keymap` (in-app key name → `{"key": "k", "modifiers": ["cmd"]}`) and `action_shortcuts`
(`"<extension id or builtin:Feature>#<action id>"` → shortcut, or `null` for none).

## Inline answers

Type a calculation, a conversion or a distance question straight into the search; the
answer is the first row and Enter copies it.

- **Math**: `2^10 + 5%`, `(3+4)*2`, `20% of 150`, `sqrt 2`, `7 mod 3`, `5!`, `2pi`,
  `log(1000)`, `1,234 × 3`. Functions: sqrt cbrt sin cos tan asin acos atan sinh cosh
  tanh ln log log2 exp abs round floor ceil deg rad; constants pi, e, tau.
- **Units**: `10 km to mi`, `5 ft in cm`, `72f to c`, `3 cups in ml`, `1 GiB to MB`,
  `60 mph to kph`, `2 hours in minutes`, `1 acre to sq ft`, `1 atm to psi` (length,
  mass, volume, temperature, time, speed, area, data, energy, pressure). The amount can
  be an expression: `(2+3) GB to MB`.
- **Distance**: `Houston TX to Baton Rouge LA distance`, `distance from Paris to Berlin`,
  `distance between Austin, TX and Dallas, TX`, `how far is Dallas from Houston`,
  `Austin to Dallas km`. The straight-line (great-circle) distance is computed on your
  Mac from a built-in list of about 70,000 places (every city or town over 5,000 people,
  from [GeoNames](https://www.geonames.org/), CC BY 4.0), so it works offline and sends
  nothing. Places can be qualified with a state or country, by name or code
  (`Paris TX`, `London, Ontario`, `Cologne Germany`); otherwise the most populous match
  wins and the answer says which one it used. Choose miles or kilometers in
  Settings → Answers (or add `km`/`miles` to the question).

  Two online options, both off by default (Settings → Answers): look up places that
  aren't in the list with [Photon](https://photon.komoot.io) (sends the place name), and
  show the driving distance and time from the FOSSGIS OSRM server
  (routing.openstreetmap.de; sends the two coordinates). Both are free and need no key.

```json
"answers": {
  "enabled": true,
  "distance": true,
  "distance_unit": "mi",
  "online_fallback": false,
  "driving": false,
  "geocoder_url": "https://photon.komoot.io/api/",
  "routing_url": "https://routing.openstreetmap.de/routed-car"
}
```

The city list is `src-tauri/data/cities.tsv.gz`; see `src-tauri/data/README.md` to
rebuild it from a newer GeoNames dump.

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

## File search

The **Search Files** command finds files and folders by name with Spotlight (so it
is as fresh as the Spotlight index, with nothing extra to index). With an empty
search box it lists files you opened recently. Typing in the main search also offers
**Search Files for “…”** at the end of the results. Results are ranked by how well
the name matches (exact name, then name start, then word starts, then anywhere),
how recently you opened the file, and how deep or build-generated its folder is
(`target/`, `build/`, `dist/`… sink). The selected file shows a Quick Look thumbnail
and its kind, size, location and dates.

| Key | Action |
| --- | --- |
| Enter | Open (folders open in Finder) |
| ⌘Enter | Show in Finder |
| ⌘O | Open With… (default app first) |
| ⌘Y | Quick Look |
| ⌘⇧C | Copy path |
| ⌘⇧F | Copy the file itself (paste into Finder, Mail, chats…) |
| ⌘⇧N | Copy name |
| ⌃⌫ | Move to Trash |
| ⌘K | All actions |

Settings → File Search sets the folders searched (your home folder by default),
what to skip (`~/Library`, `node_modules` and `.Trash` by default; a path skips
everything inside it, a bare name skips anything with exactly that name), hidden
files, the fallback row and a global hotkey. Stored as `file_search` in `config.json`.

## Window management

Search for a window command ("left half", "maximize", "next display"…) and press
Enter: it moves the focused window of the app you were in. Commands: left / right /
top / bottom half, the four quarters, left / center / right third, left / right two
thirds, maximize, almost maximize (90 %), center, restore previous size, and move to
the next / previous display (keeping the window's relative size and position). Every
layout respects the menu bar and the Dock of the display the window is on.

Needs **Accessibility** permission (the same switch as pasting); without it the
command explains how to allow it.

Global hotkeys are off by default. Add them in Settings → Global Hotkeys, or map
command ids to shortcuts in `config.json`:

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

## Script Commands

Any script becomes a command with a few comments at the top, in the same format as
[Raycast's Script Commands](https://github.com/raycast/script-commands): title, icon,
package name, up to three arguments, and how to show the output. Raycast scripts work
as they are.

```bash
#!/bin/bash
# @raycast.schemaVersion 1
# @raycast.title My IP Address
# @raycast.mode compact
# @raycast.icon 📡
curl -fsS https://api.ipify.org
```

Add a folder in **Settings → Script Commands** (try `examples/scripts` in this repository),
or run **Create Script Command**. Everything else is in
[docs/script-commands.md](docs/script-commands.md).

## Extensions

Extensions live in `~/Library/Application Support/dev.headlamp.launcher/extensions/<id>/`,
or anywhere listed in `extension_dev_paths` in `config.json` (reloaded on change):

```json
{ "extension_dev_paths": ["~/Code/headlamp/extensions/examples/hello-ts"] }
```

Their commands show up in the main search. In extension views, Enter runs the primary
action, ⌘K lists all actions and Esc goes back. Each extension gets a
"Configure <name>" item for its preferences.

- Write one: [docs/extensions/](docs/extensions/README.md) (start with the
  [guide](docs/extensions/guide.md), or hand an agent the [prompt](docs/extensions/agent-prompt.md)).
- Test one without the GUI: `Headlamp.app/Contents/MacOS/headlamp ext test <dir>`.
- Install one from git: **Settings → Extensions → Install from Git…**, or
  `headlamp ext install <owner/repo | git URL>[#ref]` (a repository with several
  extensions lists them; pick with `--only <id>` or `--all`). Update with the
  Update button or `headlamp ext update <id> | --all`; remove with `headlamp ext uninstall <id>`.
- Install a local folder: `headlamp ext install <dir> [--link]`.
- Start a new one: **Settings → Extensions → Create Extension…**, or
  `headlamp ext new <dir> [--name "My Tool"] [--lang ts|python]`. It's a working,
  tested extension with CI; push it to GitHub and it's installable.
- Bear, Antinote and Bitwarden: `headlamp ext install bash-vollink/headlamp-extensions --only bear,antinote,bitwarden`
  (see [the repository](https://github.com/bash-vollink/headlamp-extensions) for what each needs).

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
