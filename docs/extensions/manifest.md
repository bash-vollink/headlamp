# Manifest reference: `headlamp.json`

Every extension folder has a `headlamp.json` at its root. It's validated against
`$defs/Manifest` in [`protocol.schema.json`](../../extensions/schema/protocol.schema.json)
plus a few extra checks (listed at the end). Run `headlamp ext validate <dir>` to check it.

Full example:

```json
{
  "$schema": "../../extensions/schema/protocol.schema.json",
  "id": "bitwarden",
  "name": "Bitwarden",
  "version": "0.1.0",
  "description": "Search your vault and copy passwords, usernames and TOTP codes",
  "author": "you",
  "icon": "icons/extension.svg",
  "run": { "command": "node", "args": ["index.ts"], "env": { "NODE_NO_WARNINGS": "1" } },
  "commands": [
    { "id": "search", "title": "Search Vault", "icon": "icons/search.svg", "keywords": ["password", "bw"], "mode": "view" },
    { "id": "lock", "title": "Lock Vault", "icon": "🔒", "mode": "no-view" }
  ],
  "preferences": [
    { "id": "bwPath", "title": "Path to bw", "type": "text", "default": "bw" },
    { "id": "clearClipboardSeconds", "title": "Clear clipboard after (seconds)", "type": "number", "default": 30 },
    { "id": "rememberSession", "title": "Keep session key in Keychain", "type": "checkbox", "default": false }
  ],
  "capabilities": ["clipboard", "paste", "open", "secrets"],
  "idleTimeoutSeconds": 900
}
```

## Top-level fields

| Field | Required | Type | Notes |
| --- | --- | --- | --- |
| `$schema` | no | string | Optional, for editor autocompletion. Ignored by Headlamp. |
| `id` | yes | string | `^[a-z0-9][a-z0-9-]{0,63}$`. Unique, and the folder name when installed. It prefixes stored ids (frecency, preferences, Keychain), so **don't rename it**. |
| `name` | yes | string | 1–64 chars. Shown under each command in search results. |
| `version` | yes | string | Semver, e.g. `1.2.0` or `1.2.0-beta.1`. |
| `description` | no | string | ≤ 300 chars. |
| `author` | no | string | |
| `icon` | no | string | Shown next to every command of this extension in the main search, in the Settings window and in load-error rows. An emoji or short text (`"🔑"`), or an image path relative to the folder. Commands with their own `icon` use that instead. See [Icons](#icons). |
| `run` | yes | object | How to start the process. See below. |
| `commands` | yes | array | At least one. See below. |
| `preferences` | no | array | User settings, shown on the extension's page in the Settings window. See below. |
| `capabilities` | no | array | Effects the extension may request. See below. |
| `idleTimeoutSeconds` | no | integer | 5–86400, default 300. The process is stopped after this long with no traffic while none of its views is open. Keep it short unless startup is slow or you hold state worth keeping (e.g. an unlocked session). |

## `run`

| Field | Required | Notes |
| --- | --- | --- |
| `command` | yes | A name looked up on the user's **login-shell PATH** (`node`, `python3`, `deno`, `bun`), so Homebrew and nvm installs work. Or a path relative to the folder: `./bin/my-ext`. Absolute paths also work. |
| `args` | no | Array of strings. |
| `env` | no | Extra environment variables (string → string). |

The process starts with its working directory set to the extension folder and these
environment variables:

| Variable | Value |
| --- | --- |
| `HEADLAMP_EXTENSION_ID` | The manifest id |
| `HEADLAMP_PROTOCOL_VERSION` | `1` |
| `HEADLAMP_SUPPORT_PATH` | A folder you may write to (also sent in `initialize`) |
| `PATH` | The user's login-shell PATH |

It runs in its own process group: when Headlamp stops it, child processes go too.

## `commands[]`

Each command appears in Headlamp's main search as `title`, with the extension's
name as subtitle. Users can bind any command to a global hotkey in Settings (stored in
`config.json` under `command_hotkeys` as `"ext:<extension id>/<command id>"`), so don't
add your own hotkey handling, and keep command ids stable: renaming one drops the
user's hotkey and launch history for it.

| Field | Required | Notes |
| --- | --- | --- |
| `id` | yes | Same pattern as the extension id. Sent in `command/run`. |
| `title` | yes | 1–80 chars. Fuzzy-matched in the main search. |
| `subtitle` | no | Shown instead of the extension name. |
| `description` | no | |
| `keywords` | no | Extra words matched by the main search (weighted a bit below the title). |
| `icon` | no | This command's icon in the main search, overriding the top-level `icon`. Same format. |
| `mode` | yes | `"view"`: Enter opens a view; the extension must send `ui/render` (or `ui/push`) while handling `command/run`. `"no-view"`: runs in the background and the panel stays on the main search; use `ui/toast` for feedback and `panel/close` to hide. |

## Icons

Each command row in the main search shows an icon: the command's own `icon` if it has
one, else the extension's top-level `icon`, else a generic one. So give the extension
one icon for its identity and override it where a command deserves its own:

```json
"icon": "icons/bitwarden.svg",
"commands": [
  { "id": "search", "title": "Search Vault", "icon": "icons/search.svg", "mode": "view" },
  { "id": "authenticator", "title": "Authenticator", "icon": "icons/authenticator.svg", "mode": "view" },
  { "id": "sync", "title": "Sync Vault", "mode": "no-view" }
]
```

Here Sync Vault shows `bitwarden.svg`.

- **Formats:** an emoji or up to a few characters of text (`"🔑"`, `"AB"`), or a file
  ending in `.png`, `.svg`, `.jpg`, `.jpeg`, `.gif` or `.webp`, relative to the
  extension folder (`"icons/search.svg"`). Validation fails if the file is missing or
  the path leaves the folder.
- **Size:** rows draw icons at 24×24 points (16 in the Settings sidebar, 40 on the
  extension's settings page). Use SVG, or PNG at 64×64 or larger. A filled, rounded
  square background reads well on the dark translucent panel.
- **Served safely:** files are served as `icon://localhost/ext/<id>/<path>`, only from
  inside your folder. Changes show up when the folder's files change (dev extensions
  reload automatically).
- The same format works for `icon` in list items, actions, accessories and empty views
  (see [protocol.md](protocol.md#icons)).
- Don't copy other companies' logos; draw your own.

## `preferences[]`

Preference values are sent in `initialize` as `preferences` (id → value). Users edit
them in the Settings window (Settings → Extensions → <name>; the "Configure <name>"
item in the main search opens that page). If a `required` preference has no value and
no default, Headlamp shows a form in the panel before running any command. Changing
preferences restarts the extension.

| Field | Required | Notes |
| --- | --- | --- |
| `id` | yes | `^[A-Za-z][A-Za-z0-9_]{0,63}$` (camelCase is fine). |
| `title` | yes | Field label. |
| `description` | no | Help text under the field. |
| `type` | yes | `text`, `password`, `number`, `checkbox` or `dropdown`. |
| `required` | no | Default `false`. |
| `secret` | no | Store in the macOS Keychain instead of the preferences file. Implied by `type: "password"`. |
| `default` | no | String, number or boolean. Missing optional values use it. |
| `placeholder` | no | |
| `options` | for dropdown | `[{ "value": "a", "title": "Option A" }]`. |

Values arrive typed: `number` as a JSON number, `checkbox` as a boolean, others as strings.

## `capabilities[]`

Requests to the host that need a capability fail with error `-32000` if it isn't listed,
and the UI shows "capability not declared".

| Capability | Allows |
| --- | --- |
| `clipboard` | `clipboard/copy` |
| `paste` | `clipboard/paste` (copy, then Cmd+V into the frontmost app; needs Accessibility permission) |
| `open` | `open` (URLs and files) |
| `storage` | `storage/get`, `storage/set`, `storage/delete` |
| `secrets` | `secrets/get`, `secrets/set`, `secrets/delete` (macOS Keychain) |

Views, toasts and `panel/close` need no capability.

## Extra checks (beyond the schema)

`headlamp ext validate` and the loader also reject:

- duplicate command ids or preference ids;
- a `dropdown` preference without `options`;
- an icon path that doesn't exist, or that escapes the folder (`..` or absolute);
- a relative `run.command` (containing `/`) that doesn't exist.

`validate` also warns when `run.command` isn't found on the login-shell PATH.

## Installed vs dev extensions

- **Installed**: `~/Library/Application Support/dev.headlamp.launcher/extensions/<id>/`,
  copied or symlinked by `headlamp ext install <dir> [--link]`, or copied from a git
  repository by `headlamp ext install <owner/repo>` or Settings → Install from Git…
  (which also writes `.headlamp-source.json` there; see [publishing.md](publishing.md)).
- **Dev**: any folder listed in `extension_dev_paths` in `config.json` (`~` is expanded).
  It's loaded in place and reloaded when its files change (`node_modules/` and `.git/`
  are ignored). A dev extension with the same id overrides an installed one (the installed copy is
  listed as a duplicate and ignored).

Folders whose manifest fails to load show up in the main search as an error item
with the reason.
