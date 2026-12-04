# Cookbook

Short recipes. TypeScript uses the SDK (`lib/headlamp.ts`); Python uses
`headlamp.py`. Each recipe also shows the raw messages, so you can do it in any language.

- [Live search](#live-search)
- [Loading state and async data](#loading-state-and-async-data)
- [Sections, accessories and many actions](#sections-accessories-and-many-actions)
- [Navigation: push a detail view](#navigation-push-a-detail-view)
- [Forms](#forms)
- [Preferences](#preferences)
- [Secrets and the clipboard](#secrets-and-the-clipboard)
- [Paste into the frontmost app](#paste-into-the-frontmost-app)
- [No-view commands](#no-view-commands)
- [Views that update on a timer](#views-that-update-on-a-timer)
- [Icons for your commands](#icons-for-your-commands)
- [Storage](#storage)
- [Wrapping a CLI tool](#wrapping-a-cli-tool)

## Live search

Your code filters instead of Headlamp: set `filtering: "extension"` and handle `query/changed`.

```ts
run({
  commands: {
    search(ctx) {
      ctx.render(listFor(''))
    },
  },
  onQuery(ctx, query) {
    ctx.render(listFor(query))
  },
})

function listFor(q: string) {
  return {
    type: 'list' as const,
    id: 'search',                 // echoed back as viewId
    filtering: 'extension' as const,
    searchBarPlaceholder: 'Type to search…',
    items: lookup(q).map((r) => ({ id: r.id, title: r.title, actions: [{ id: 'open', title: 'Open' }] })),
    emptyView: { title: q ? 'No results' : 'Start typing' },
  }
}
```

Raw:

```json
→ {"jsonrpc":"2.0","method":"query/changed","params":{"query":"foo","viewId":"search"}}
← {"jsonrpc":"2.0","method":"ui/render","params":{"view":{"type":"list","id":"search","filtering":"extension","items":[…]}}}
```

For slow backends (network, CLI), keep the latest query in a variable and drop results
for older queries. Render `isLoading: true` while you wait. See
[`unicode-py`](../../extensions/examples/unicode-py/main.py) for raw Python.

## Loading state and async data

Answer `command/run` quickly and render again when the data arrives:

```ts
async search(ctx) {
  ctx.render({ type: 'list', id: 'items', isLoading: true, items: [] })
  const items = await fetchItems()          // views can be sent at any time
  ctx.render({ type: 'list', id: 'items', items })
}
```

`command/run` has a 10 s limit. If loading may take longer, don't `await` it in the
handler: start it, return, and render when it's done.

## Sections, accessories and many actions

```ts
items: [
  { id: 'a', title: 'Alpha', section: 'Favorites', icon: '⭐',
    accessories: [{ tag: 'work' }, { text: '2d ago', tooltip: 'Last used' }],
    actions: [
      { id: 'open', title: 'Open' },                                                    // Enter
      { id: 'copy', title: 'Copy Link', shortcut: { key: 'c', modifiers: ['cmd', 'shift'] } },
      { id: 'delete', title: 'Delete', style: 'destructive', shortcut: { key: 'backspace', modifiers: ['ctrl'] } },
    ] },
]
```

All actions are listed in ⌘K, and the first runs on Enter.

## Navigation: push a detail view

```ts
{ id: 'details', title: 'Show Details', shortcut: { key: 'd', modifiers: ['cmd'] },
  onAction: () => ctx.push({
    type: 'detail', id: 'details', title: item.title,
    markdown: `# ${item.title}\n\n${item.body}`,
    metadata: [{ label: 'Created', value: item.created }],
    actions: [{ id: 'copy', title: 'Copy Body', onAction: () => ctx.copy(item.body) }],
  }) }
```

Esc pops it, and Headlamp sends `view/popped`. The list below keeps its search text and
selection.

## Forms

```ts
{ id: 'new', title: 'New Note', onAction: () => ctx.push({
    type: 'form', id: 'new-note', title: 'New Note',
    fields: [
      { id: 'title', type: 'text', title: 'Title', required: true },
      { id: 'body', type: 'textarea', title: 'Body' },
      { id: 'pinned', type: 'checkbox', title: 'Pinned', value: false },
    ],
    actions: [{ id: 'save', title: 'Save', onAction: async ({ formValues }) => {
      const title = String(formValues?.title ?? '').trim()
      await save(title, String(formValues?.body ?? ''), formValues?.pinned === true)
      ctx.pop()
      ctx.toast('Saved', { style: 'success' })
    } }],
  }) }
```

The first action submits with Enter or ⌘↵. To report a validation error, re-render the
form with `error: "Title already exists"` and the user's input as each field's `value`
(re-rendering resets the fields).

Python:

```python
@ext.on_action
def action(ctx, ev):
    if ev["actionId"] == "save":
        values = ev.get("formValues", {})
        ...
        ctx.pop()
        ctx.toast("Saved", style="success")
```

## Preferences

Declare them in `headlamp.json`. Values arrive in `initialize` (SDK: `ctx.preferences`):

```json
"preferences": [
  { "id": "apiKey", "title": "API key", "type": "password", "required": true },
  { "id": "region", "title": "Region", "type": "dropdown", "default": "eu",
    "options": [{ "value": "eu", "title": "Europe" }, { "value": "us", "title": "US" }] }
]
```

`type: "password"` (or `secret: true`) values live in the Keychain, not on disk. Required
values are asked for (in the panel) before your first command runs. Users change them
on your extension's page in the **Settings window** (Settings → Extensions → <name>, also
opened by "Configure <name>" in the main search); saving restarts your extension. The
Settings window never receives secret values, only whether one is saved, and offers a
Clear button for them. `title` and `description` are shown there, so write the
description for a user (where the value comes from, what happens when it's empty).

## Secrets and the clipboard

Declare `"capabilities": ["clipboard", "secrets"]`.

```ts
// Keychain (service dev.headlamp.launcher.ext.<id>)
await ctx.secrets.set('token', token)
const token = await ctx.secrets.get('token')      // null if missing
await ctx.secrets.delete('token')

// Copy a secret: hidden from clipboard managers, cleared after 30 s unless the user copied something else
await ctx.copy(password, { concealed: true, clearAfterMs: 30_000 })
ctx.toast('Password copied', { style: 'success', message: 'Clears in 30 s' })
```

```json
← {"jsonrpc":"2.0","id":5,"method":"clipboard/copy","params":{"text":"…","concealed":true,"clearAfterMs":30000}}
```

Rules for secrets:

- Always use `concealed: true`, and usually `clearAfterMs`. Make the delay a preference.
- Never write secrets to stderr: it's saved to a log file. Never put them in item titles,
  subtitles, `keywords` or storage.
- Pass secrets to child processes via environment variables or stdin, **never as
  command-line arguments** (other processes can read those with `ps`).
- Keep long-lived tokens in memory or in `secrets/*`, not in `storage/*` or files.
- The harness redacts concealed copies, secret preferences and password form fields in its
  transcript.

## Paste into the frontmost app

Declare `"paste"`. Headlamp hides the panel, copies the text, and sends ⌘V to the
previous app:

```ts
try {
  await ctx.paste(password, { concealed: true, clearAfterMs: 30_000 })
} catch (e) {
  // HeadlampError code -32003: no Accessibility permission. The text was still copied.
  ctx.toast('Copied instead of pasting', { style: 'info', message: 'Allow Headlamp in System Settings → Privacy & Security → Accessibility' })
}
```

## No-view commands

`"mode": "no-view"` commands run without opening a view. Give feedback with a toast, and
hide the panel if that makes sense:

```ts
async 'random-greeting'(ctx) {
  await ctx.copy(pick(GREETINGS))
  ctx.closePanel()
}
```

While a no-view command runs, Headlamp shows "Running <title>…". It shows a failure toast
if you answer with an error.

## Views that update on a timer

A clock, a countdown or one-time codes: re-render on a timer while the view is open, and
stop when `view/closed` arrives (panel hidden, Esc on the root, another command opened).
Re-rendering keeps the user's search text and selection. Compute values when an action
runs, not from what was last shown. Full example: the Bitwarden Authenticator
([`bitwarden/index.ts`](https://github.com/bash-vollink/headlamp-extensions/blob/main/bitwarden/index.ts)).

```ts
let timer: ReturnType<typeof setTimeout> | null = null
function tick(ctx: Context) {
  render(ctx)
  timer = setTimeout(() => tick(ctx), 1000 - (Date.now() % 1000)) // on the second
}
run({
  commands: { clock: (ctx) => tick(ctx) },
  onViewClosed: () => {
    if (timer) clearTimeout(timer)
    timer = null
  },
})
```

Test it with `{"close": true}` then `{"expectNone": {"method": "ui/render"}}` (see
[testing.md](testing.md)).

## Icons for your commands

Put images in your folder and point the manifest at them: the top-level `icon` is the
default for every command; a command's own `icon` overrides it.

```json
"icon": "icons/weather.svg",
"commands": [
  { "id": "forecast", "title": "Forecast", "mode": "view" },
  { "id": "radar", "title": "Radar", "icon": "icons/radar.svg", "mode": "view" },
  { "id": "refresh", "title": "Refresh Weather", "icon": "🔄", "mode": "no-view" }
]
```

Details (formats, sizes): [manifest.md](manifest.md#icons).

## Storage

Declare `"storage"`. A per-extension JSON store, for history, favorites and caches
(not secrets):

```ts
const recent = (await ctx.storage.get<string[]>('recent')) ?? []
await ctx.storage.set('recent', [id, ...recent.filter((r) => r !== id)].slice(0, 20))
```

For large caches, write files in `ctx.supportPath` (also `HEADLAMP_SUPPORT_PATH`).

## Working with a Mac app: its database and URL scheme

Many apps keep their data in SQLite and take commands through a URL scheme
(often x-callback-url). The [Bear extension](https://github.com/bash-vollink/headlamp-extensions/tree/main/bear)
does both:

- **Read** the database read-only with macOS's own `sqlite3` (nothing to install):
  `execFile('/usr/bin/sqlite3', ['-readonly', '-json', dbPath, sql])`. Quote values by
  doubling `'`, escape `%` and `_` in LIKE patterns, and look up anything that changes
  between app versions (Core Data join tables like `Z_5TAGS`) instead of hard-coding it.
  macOS asks the user once before Headlamp reads another app's container.
- **Write** only through the app's URL scheme, so the app stays the only writer and
  its sync keeps working. For actions that should happen silently (add text, archive),
  open the URL in the background so the app doesn't come forward:

```ts
await ctx.open(`bear://x-callback-url/add-text?id=${id}&text=${encodeURIComponent(text)}&mode=append`, undefined, { background: true })
```

- **Test** against a small made-up database: commit `test/fixture.sql` and the
  `.sqlite` built from it, and point a `dbPath` preference at it in `test/*.json`.

## Wrapping a CLI tool

The pattern used by the [Bitwarden extension](https://github.com/bash-vollink/headlamp-extensions/blob/main/bitwarden/bw.ts):

```ts
import { spawn } from 'node:child_process'

function runTool(args: string[], env: Record<string, string> = {}, input?: string) {
  return new Promise<{ code: number; stdout: string; stderr: string }>((resolve) => {
    const p = spawn(toolPath, args, { env: { ...process.env, ...env } })
    let stdout = '', stderr = ''
    p.stdout.on('data', (d) => (stdout += d))
    p.stderr.on('data', (d) => (stderr += d))
    p.on('error', () => resolve({ code: 127, stdout, stderr: 'not found' }))
    p.on('close', (code) => resolve({ code: code ?? 1, stdout, stderr }))
    if (input !== undefined) p.stdin.end(input)
    else p.stdin.end()
  })
}
```

- Make the tool's path a preference (default: the bare name, found on the login-shell PATH).
- If the tool is missing, render a detail view that explains how to install it, rather
  than failing.
- Log only the subcommand and the exit code, never the arguments or the output.
- Test with a fake tool: a small script in `test/` that mimics the real one's output.
  Point the path preference at it from `test/harness.json`.
