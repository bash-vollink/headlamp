# Write a Headlamp extension, step by step

Goal: a command that lists your recent projects and opens one. Two versions are
shown: TypeScript with the SDK, and Python without any SDK. Pick one.

In a hurry? `headlamp ext new ~/Code/my-tool` (or **Create Extension** in Headlamp)
writes a working extension with a test and CI that you edit instead; see
[publishing.md](publishing.md). This guide builds one by hand so you see every part.

## 1. Create the folder and manifest

Anywhere you like, e.g. `~/Code/headlamp-projects/`. Create `headlamp.json`:

```json
{
  "id": "projects",
  "name": "Projects",
  "version": "0.1.0",
  "description": "Open recent projects",
  "icon": "📁",
  "run": { "command": "node", "args": ["index.ts"] },
  "commands": [
    { "id": "open-project", "title": "Open Project", "keywords": ["code", "repo"], "mode": "view" }
  ],
  "capabilities": ["open"]
}
```

- `id`: lowercase letters, digits and dashes. Command ids follow the same rule.
- `icon` shows next to your commands in the main search: an emoji, or an image in your
  folder such as `"icons/projects.svg"`. Any command can set its own `icon` to override
  it. See [manifest.md](manifest.md#icons).
- `run.command` is looked up on your login-shell PATH, or use a relative path such as `./bin/projects`.
- Each effect needs a capability: `open` here. See [manifest.md](manifest.md).
- For Python use `"run": { "command": "python3", "args": ["-u", "main.py"] }`. The `-u`
  disables output buffering so messages aren't delayed.

## 2a. TypeScript (SDK)

```bash
mkdir lib && cp <headlamp repo>/extensions/sdk/typescript/{headlamp,protocol}.ts lib/
```

`index.ts`:

```ts
import { readdirSync } from 'node:fs'
import { join } from 'node:path'
import { run } from './lib/headlamp.ts'

const ROOT = join(process.env.HOME!, 'Code')

run({
  commands: {
    'open-project'(ctx) {
      const dirs = readdirSync(ROOT, { withFileTypes: true }).filter((d) => d.isDirectory())
      ctx.render({
        type: 'list',
        searchBarPlaceholder: 'Search projects…',
        items: dirs.map((d) => ({
          id: d.name,
          title: d.name,
          subtitle: join(ROOT, d.name),
          icon: '📁',
          actions: [
            // First action = Enter.
            { id: 'open', title: 'Open in Finder', onAction: async () => {
                await ctx.open(join(ROOT, d.name))
                ctx.closePanel()
              } },
            { id: 'code', title: 'Open in VS Code', shortcut: { key: 'e', modifiers: ['cmd'] },
              onAction: async () => {
                await ctx.open(join(ROOT, d.name), 'Visual Studio Code')
                ctx.closePanel()
              } },
          ],
        })),
      })
    },
  },
})
```

`onAction` handlers are kept by the SDK and removed from the JSON sent to Headlamp.
When the user picks the action, Headlamp sends `action/run` and the SDK calls the handler.

## 2b. Python (no SDK)

`main.py`:

```python
import json, os, sys

ROOT = os.path.expanduser("~/Code")

def send(msg):
    msg["jsonrpc"] = "2.0"
    sys.stdout.write(json.dumps(msg) + "\n")
    sys.stdout.flush()

next_id = 1
for line in sys.stdin:
    msg = json.loads(line)
    method, rid, params = msg.get("method"), msg.get("id"), msg.get("params") or {}
    if method == "initialize":
        send({"id": rid, "result": {}})
    elif method == "command/run":
        items = [{"id": d, "title": d, "subtitle": os.path.join(ROOT, d), "icon": "📁",
                  "actions": [{"id": "open", "title": "Open in Finder"}]}
                 for d in sorted(os.listdir(ROOT)) if os.path.isdir(os.path.join(ROOT, d))]
        send({"method": "ui/render", "params": {"view": {"type": "list", "items": items}}})
        send({"id": rid, "result": {}})
    elif method == "action/run":
        # Our request to the host; its response comes back later on stdin (no "method").
        send({"id": next_id, "method": "open", "params": {"target": os.path.join(ROOT, params["itemId"])}})
        next_id += 1
        send({"method": "panel/close", "params": {}})
        send({"id": rid, "result": {}})
    elif method == "shutdown":
        break
```

Rules that matter: **one JSON object per line**, **flush after each line**, **never print
anything else to stdout** (use stderr for logs), and **answer every request** (`initialize`,
`command/run`, `action/run`) with a `result` or an `error`.

## 3. Validate and test without the GUI

```bash
headlamp ext validate ~/Code/headlamp-projects
headlamp ext test ~/Code/headlamp-projects
```

(`headlamp` is `Headlamp.app/Contents/MacOS/headlamp`. From the Headlamp repo use
`npm run ext -- validate <dir>`.) `test` starts your extension, runs every command,
validates every message against the schema and prints the transcript. Write a
`test/harness.json` to script actions and assertions; see [testing.md](testing.md).

## 4. Load it in Headlamp

Add the folder to `extension_dev_paths` in
`~/Library/Application Support/dev.headlamp.launcher/config.json`, then restart Headlamp:

```json
{ "extension_dev_paths": ["~/Code/headlamp-projects"] }
```

Dev extensions reload when their files change. If one of their views is open, the
command runs again straight away. Type "Open Project" in Headlamp.

To open it with a global hotkey, search "Headlamp Settings" (or press ⌘,), find
"Open Project" under Global Hotkeys, press Enter and type the shortcut.

When it's done, install a copy with `headlamp ext install ~/Code/headlamp-projects`,
or `--link` to symlink it instead. To share it, push the folder to GitHub: anyone can
then run `headlamp ext install <owner>/<repo>` or use **Settings → Install from Git…**
([publishing.md](publishing.md)).

## 5. Next steps

- Live search, where your code filters: [cookbook.md#live-search](cookbook.md#live-search)
- Forms and preferences: [cookbook.md#forms](cookbook.md#forms)
- Secrets and concealed clipboard: [cookbook.md#secrets-and-the-clipboard](cookbook.md#secrets-and-the-clipboard)
- Every message: [protocol.md](protocol.md)
