# Protocol reference

Headlamp and an extension talk **JSON-RPC 2.0** over the extension's stdin and stdout.
Every message is one JSON object on one line, ending in `\n`. Protocol version: **1**.
The machine-readable source of truth is
[`protocol.schema.json`](../../extensions/schema/protocol.schema.json). Its `x-methods`
table lists every method below.

- `→` host to extension (your stdin), `←` extension to host (your stdout).
- **Requests** have an `id` and need exactly one response (`result` or `error`) with the same `id`.
- **Notifications** have no `id` and get no response.
- Both sides send requests, and each side picks its own ids. A message with `method` is a
  request or notification, and one with `result` or `error` is a response. Ids can be
  integers or strings.
- **stdout carries only protocol messages.** Write logs to stderr; Headlamp saves them in
  `~/Library/Logs/Headlamp/extensions/<id>.log`.
- Flush after every line (Python: `python3 -u` or `flush=True`).
- Headlamp validates **every** message you send against the schema. An invalid message is
  dropped and the UI shows "<name> sent an invalid message" with the exact field.
- A line can be at most 16 MB.

## Lifecycle

```
user runs a command ──▶ spawn process (lazy, once)
                         → initialize            (request, 5 s timeout)
                         ← result {}
                         → command/run           (request, 10 s timeout)
                         ← ui/render / ui/push   (notifications, any time)
                         ← result {}
user types (filtering: extension) → query/changed (notification)
user picks an action    → action/run             (request, 30 s timeout)
user presses Esc        → view/popped            (notification)
panel hides / Esc on root / other command opens → view/closed (notification)
idle for idleTimeoutSeconds, no view open → shutdown (notification), then SIGKILL to the process group after 500 ms
```

- The process starts on first use and is reused for later commands.
- It's stopped after `idleTimeoutSeconds` (default 300) without traffic while none of its
  views is open, when its files change (dev extensions), when its preferences change,
  and when Headlamp quits.
- If it crashes, pending requests fail, the UI shows "<name> stopped unexpectedly" with the
  last stderr lines, and the next command starts a fresh process.
- On a timeout, Headlamp sends `cancel` for that request and shows the error. You may still
  answer later; the late answer is ignored.
- Views can be sent at any time while one of your commands is open, not only while handling
  a request. That's how async loading works: render `isLoading: true`, answer the request,
  render again when the data arrives.

## Errors

Error responses use the standard shape:

```json
{"jsonrpc":"2.0","id":7,"error":{"code":-32004,"message":"Wrong password"}}
```

| Code | Meaning |
| --- | --- |
| -32700 | Parse error: the line was not valid JSON |
| -32600 | Invalid request: not a JSON-RPC 2.0 object |
| -32601 | Method not found |
| -32602 | Invalid params: params failed schema validation |
| -32603 | Internal error |
| -32000 | Capability not declared in the manifest |
| -32001 | Timed out |
| -32002 | Cancelled |
| -32003 | Not available (e.g. paste without Accessibility permission) |
| -32004 | Extension error: use this for your own failures |

If you answer `command/run` or `action/run` with an error, Headlamp shows its `message`
in a failure toast. Prefer rendering a helpful view (or a toast plus `result`) for expected
problems; reserve errors for real failures.

---

## Host → extension

### `initialize` (request)

Sent once, first, before anything else.

```json
→ {"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":1,"hostVersion":"0.1.0","extensionId":"hello","preferences":{"name":"Ada","apiKey":"…"},"supportPath":"/Users/me/Library/Application Support/dev.headlamp.launcher/extension-data/hello"}}
← {"jsonrpc":"2.0","id":1,"result":{}}
```

| Param | Type | Notes |
| --- | --- | --- |
| `protocolVersion` | integer | `1` |
| `hostVersion` | string | Headlamp's version |
| `extensionId` | string | Your manifest id |
| `preferences` | object | Preference id → value, defaults applied, secret ones included |
| `supportPath` | string | A folder you may write to. It exists. |

Result: `{}`, or optionally `{"name": "...", "version": "..."}`.

### `command/run` (request)

The user ran one of your commands.

```json
→ {"jsonrpc":"2.0","id":2,"method":"command/run","params":{"command":"greetings"}}
← {"jsonrpc":"2.0","method":"ui/render","params":{"view":{"type":"list","items":[{"id":"en","title":"Hello"}]}}}
← {"jsonrpc":"2.0","id":2,"result":{}}
```

| Param | Type | Notes |
| --- | --- | --- |
| `command` | string | Command id from the manifest |
| `arguments` | object | Optional; reserved for future use |

For `mode: "view"` commands, send `ui/render` before answering. If the data is slow, render
a list with `isLoading: true` first. For `mode: "no-view"` commands, do the work, maybe send
`ui/toast` or `panel/close`, then answer. Answer quickly (10 s limit). For longer work,
answer at once and finish in the background.

### `action/run` (request)

The user picked an action: Enter for the first action, its shortcut, or the ⌘K menu.

```json
→ {"jsonrpc":"2.0","id":3,"method":"action/run","params":{"actionId":"copy","itemId":"en","viewId":"greetings"}}
← {"jsonrpc":"2.0","id":10,"method":"clipboard/copy","params":{"text":"Hello"}}
→ {"jsonrpc":"2.0","id":10,"result":{}}
← {"jsonrpc":"2.0","method":"ui/toast","params":{"style":"success","title":"Copied"}}
← {"jsonrpc":"2.0","id":3,"result":{}}
```

| Param | Type | Notes |
| --- | --- | --- |
| `actionId` | string | The action's `id` |
| `itemId` | string | Set when the action belongs to a list item |
| `viewId` | string | The view's `id`, if you gave it one |
| `formValues` | object | For forms: field id → string (or boolean for checkboxes) |

Actions apply to the **top view** of the stack. Time limit: 30 s.

### `query/changed` (notification)

Only for list views with `"filtering": "extension"`. Sent as the user types, including
when the text is cleared. It isn't debounced much, so ignore stale results; the SDKs do.

```json
→ {"jsonrpc":"2.0","method":"query/changed","params":{"query":"2^10","viewId":"calc"}}
```

Reply by sending `ui/render` with the new items. Re-rendering keeps the search text and
selection; typing moves the selection back to the first item.

### `view/popped` (notification)

The user pressed Esc and Headlamp popped your top view (it already did, so don't send
`ui/pop`). Sent for pushed views; Esc on the root view closes the command instead.

```json
→ {"jsonrpc":"2.0","method":"view/popped","params":{"viewId":"details"}}
```

### `view/closed` (notification)

Every view of your open command is gone: the panel was hidden, the user pressed Esc on
the root view, or another command (yours or not) took the panel. Sent only if your
process is running. Stop timers that re-render (views sent now are ignored), and drop
data you kept only for the view. SDKs: `onViewClosed` (TS), `@ext.on_view_closed`
(Python).

```json
→ {"jsonrpc":"2.0","method":"view/closed","params":{}}
```

### `cancel` (notification)

A request you're handling timed out or is no longer needed. Stop the work if you can.

```json
→ {"jsonrpc":"2.0","method":"cancel","params":{"id":3}}
```

### `shutdown` (notification)

Exit now. The process group is killed 500 ms later.

```json
→ {"jsonrpc":"2.0","method":"shutdown","params":{}}
```

---

## Extension → host: views

Headlamp keeps a **stack** of views per open command. `ui/render` replaces the top view
(or creates the first one), `ui/push` adds one on top, `ui/pop` removes the top one.
Esc pops; Esc on the root view goes back to the main search.

### `ui/render` / `ui/push` (notifications)

```json
← {"jsonrpc":"2.0","method":"ui/render","params":{"view":{ … }}}
← {"jsonrpc":"2.0","method":"ui/push","params":{"view":{ … }}}
```

`view` is one of the three view types below. Every view may have `id` (echoed back as
`viewId`), `title` and `isLoading`.

#### List view

```json
{
  "type": "list",
  "id": "greetings",
  "title": "Greetings",
  "searchBarPlaceholder": "Search greetings…",
  "filtering": "host",
  "isLoading": false,
  "items": [
    {
      "id": "en",
      "title": "Hello",
      "subtitle": "English",
      "icon": "🇬🇧",
      "keywords": ["hi"],
      "section": "Europe",
      "accessories": [{ "tag": "formal" }, { "text": "5 letters", "tooltip": "length" }],
      "actions": [
        { "id": "copy", "title": "Copy" },
        { "id": "details", "title": "Show Details", "shortcut": { "key": "d", "modifiers": ["cmd"] } },
        { "id": "delete", "title": "Delete", "style": "destructive", "shortcut": { "key": "backspace", "modifiers": ["ctrl"] } }
      ]
    }
  ],
  "emptyView": { "title": "No greetings", "description": "Add one with ⌘N", "icon": "👋" },
  "actions": [{ "id": "new", "title": "New Greeting", "shortcut": { "key": "n", "modifiers": ["cmd"] } }]
}
```

| Field | Notes |
| --- | --- |
| `items[]` | Required. `id` (unique, sent back as `itemId`) and `title` are required. |
| `filtering` | `"host"` (default): Headlamp fuzzy-filters by title, subtitle and keywords. `"extension"`: Headlamp sends `query/changed` and shows your items as they are. |
| `searchText` | Sets the search bar text when the view is first shown. |
| `section` | Items with the same `section` are grouped under that heading, in order of first appearance. |
| `accessories[]` | Right-aligned: `text`, `tag` (a pill), `icon`, `tooltip`. |
| `emptyView` | Shown when there are no items, or none match. |
| `isShowingDetail` | Show a preview pane beside the list with the selected item's `detail`. |
| `detail` (item) | `{ "markdown": "…", "metadata": [{ "label": "…", "value": "…" }] }`, shown in the preview pane. |
| `actions[]` (view level) | Shown after the item's actions in ⌘K, and used when the list is empty. |

#### Detail view

```json
{
  "type": "detail",
  "id": "details",
  "title": "Konnichiwa",
  "markdown": "# こんにちは\n\nUsed during the **day**.",
  "metadata": [{ "label": "Language", "value": "Japanese" }],
  "actions": [{ "id": "copy", "title": "Copy" }]
}
```

`markdown` is CommonMark (GFM tables and lists work). Raw HTML is shown as text.
Remote images aren't loaded; `data:` image URIs work. `metadata` is shown as a label/value list under the text.

#### Form view

```json
{
  "type": "form",
  "id": "unlock",
  "title": "Unlock Vault",
  "description": "Enter your master password.",
  "error": "Wrong password",
  "fields": [
    { "id": "password", "type": "password", "title": "Master password", "required": true },
    { "id": "who", "type": "text", "title": "Name", "placeholder": "Ada", "value": "Ada", "info": "Help text" },
    { "id": "notes", "type": "textarea", "title": "Notes" },
    { "id": "lang", "type": "dropdown", "title": "Language", "value": "en",
      "options": [{ "value": "en", "title": "English" }, { "value": "fr", "title": "French" }] },
    { "id": "excited", "type": "checkbox", "title": "Excited", "value": true }
  ],
  "actions": [{ "id": "submit", "title": "Unlock" }]
}
```

- `actions` is required with at least one entry. **The first action submits** (Enter in a
  single-line field, or ⌘↵ anywhere). Its `action/run` carries `formValues`:
  `{"password":"…","who":"Ada","notes":"","lang":"en","excited":true}`.
- `required` fields are checked by Headlamp before submitting.
- Show validation problems by re-rendering the form with `error` set. Re-rendering resets
  the fields to the `value`s you send, so copy back what the user typed (from `formValues`).
- Password field values are never written to Headlamp's logs or harness transcripts.

#### Actions and shortcuts

```json
{ "id": "open", "title": "Open in Browser", "icon": "🌐", "shortcut": { "key": "o", "modifiers": ["cmd"] }, "style": "default" }
```

- The **first** action of the selected item (or of the view) runs on **Enter**. **⌘K**
  opens a menu with all of them.
- `shortcut.key`: a single character (`"c"`, `"1"`, `"/"`), or one of `enter`, `backspace`,
  `delete`, `tab`, `space`, `up`, `down`, `left`, `right` (`arrowup` etc. also work).
  `modifiers`: any of `cmd`, `ctrl`, `opt`, `shift`.
- Avoid ⌘K, ⌘, (Settings), Esc, plain arrows and plain Enter: Headlamp uses them.
  (⌘K, ⌘, and ⌃N/⌃P are the defaults; users can change them in Settings.)
- `style: "destructive"` shows the action in red.
- **Users can remap your shortcuts.** Settings → Keyboard Shortcuts lists every action
  Headlamp has seen, keyed by `"<extension id>#<action id>"`, and lets the user set,
  remove or reset its shortcut. The host rewrites `shortcut` in the views it shows
  (your extension still receives the same `action/run` with the same `actionId`), so:
  keep action ids **stable** across renders and releases, reuse the same id for the
  same action in different views, and treat your `shortcut` as a default.

#### Icons

Anywhere an `icon` appears: an emoji or a short text (`"🔑"`, `"AB"`), or a path to a
`.png`/`.svg`/`.jpg`/`.jpeg`/`.gif`/`.webp` relative to your extension folder
(`"icons/key.png"`). Command icons in the main search come from the manifest (see
[manifest.md](manifest.md#icons)).

### `ui/pop` (notification)

Pop the top view, e.g. after a form succeeds. On the root view it does nothing: use
`panel/close` to finish.

```json
← {"jsonrpc":"2.0","method":"ui/pop","params":{}}
```

### `ui/toast` (notification)

```json
← {"jsonrpc":"2.0","method":"ui/toast","params":{"style":"success","title":"Copied","message":"Clears in 30 s"}}
```

`style`: `success`, `failure` or `info` (default). Toasts show in the footer and work for
no-view commands too.

### `panel/close` (notification)

Hide the Headlamp panel. The previous app keeps focus. Your view stack is discarded.

```json
← {"jsonrpc":"2.0","method":"panel/close","params":{}}
```

---

## Extension → host: effects (requests)

Each needs a capability in the manifest. Without it, the response is error `-32000`.
All return `{}` unless noted.

### `clipboard/copy`: capability `clipboard`

```json
← {"jsonrpc":"2.0","id":11,"method":"clipboard/copy","params":{"text":"hunter2","concealed":true,"clearAfterMs":30000}}
→ {"jsonrpc":"2.0","id":11,"result":{}}
```

| Param | Notes |
| --- | --- |
| `text` | Required. |
| `concealed` | Also marks the item `org.nspasteboard.ConcealedType`, so clipboard managers (Headlamp's included) skip it. Use it for every secret. |
| `clearAfterMs` | Clear the clipboard after this long, **unless something else was copied meanwhile**. `0` or absent: never. |

### `clipboard/paste`: capability `paste`

Same params as `clipboard/copy`. Headlamp hides the panel, copies the text, then sends
⌘V to the app that was frontmost. Needs Accessibility permission for Headlamp. Without it,
Headlamp asks macOS to prompt the user and returns error `-32003` (the text is still copied).

### `open`: capability `open`

```json
← {"jsonrpc":"2.0","id":12,"method":"open","params":{"target":"https://example.com"}}
← {"jsonrpc":"2.0","id":13,"method":"open","params":{"target":"/Users/me/Code/app","application":"Visual Studio Code"}}
```

`target`: a URL with any scheme, or an absolute file path. `application`: optional app name
or path. `background: true` opens without bringing the app forward (`open -g`): use it for
x-callback-url actions that should work silently, such as adding text to a note
(`ctx.open(url, undefined, { background: true })` in the TS SDK, `ctx.open(url, background=True)`
in Python). The panel stays open; send `panel/close` if you want it hidden.

### `storage/get`, `storage/set`, `storage/delete`: capability `storage`

A per-extension JSON key-value store, saved to disk. Keys are 1–256 chars; values are any JSON.

```json
← {"jsonrpc":"2.0","id":14,"method":"storage/set","params":{"key":"recent","value":["en","fr"]}}
→ {"jsonrpc":"2.0","id":14,"result":{}}
← {"jsonrpc":"2.0","id":15,"method":"storage/get","params":{"key":"recent"}}
→ {"jsonrpc":"2.0","id":15,"result":{"value":["en","fr"]}}
← {"jsonrpc":"2.0","id":16,"method":"storage/delete","params":{"key":"recent"}}
```

A missing key returns `{"value": null}`. Don't store secrets here: the file is plain text.

### `secrets/get`, `secrets/set`, `secrets/delete`: capability `secrets`

String values in the macOS Keychain, service `dev.headlamp.launcher.ext.<id>`, account = key.

```json
← {"jsonrpc":"2.0","id":17,"method":"secrets/set","params":{"key":"token","value":"s3cr3t"}}
← {"jsonrpc":"2.0","id":18,"method":"secrets/get","params":{"key":"token"}}
→ {"jsonrpc":"2.0","id":18,"result":{"value":"s3cr3t"}}
```

A missing key returns `{"value": null}`. macOS may ask the user to allow access the first
time, and again after Headlamp is rebuilt (unsigned builds).

---

## Timeouts and limits

| What | Limit |
| --- | --- |
| `initialize` response | 5 s |
| `command/run` response | 10 s |
| `action/run` response | 30 s |
| Host's responses to your requests | normally immediate; paste waits about 150 ms |
| Idle shutdown | `idleTimeoutSeconds`, default 300 s, while no view is open |
| Line length | 16 MB |
| Stop | `shutdown`, then SIGKILL to the process group after 500 ms |

## Minimal raw extension (Python, no SDK)

See [`extensions/examples/unicode-py/main.py`](../../extensions/examples/unicode-py/main.py)
for a complete live-search extension in about 100 lines, and [guide.md](guide.md#2b-python-no-sdk).
