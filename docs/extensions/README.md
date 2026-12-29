# Headlamp extensions

An extension is a folder with a `headlamp.json` manifest and a program, in any
language, that talks to Headlamp with **JSON-RPC 2.0, one JSON object per line, over
stdin/stdout**. Headlamp starts it on first use, keeps it running while it's used,
and stops it after it's been idle. A crash, hang or bad message shows an error in
the panel; it can't take the launcher down.

If one script that prints its result is enough, write a [Script Command](../script-commands.md)
instead: a single file with a comment header.

Start here, in this order:

| Doc | Read it when |
| --- | --- |
| [guide.md](guide.md) | You're writing your first extension (step by step, 10 minutes) |
| [publishing.md](publishing.md) | You want to start from the template (`headlamp ext new`), share it on GitHub, or install, update and remove extensions from git |
| [manifest.md](manifest.md) | You need every `headlamp.json` field |
| [protocol.md](protocol.md) | You need every message, with JSON examples (reference) |
| [cookbook.md](cookbook.md) | You want a recipe: live search, forms, secrets, clipboard, navigation |
| [testing.md](testing.md) | You want to run or script tests without the GUI (`headlamp ext test`) |
| [troubleshooting.md](troubleshooting.md) | Something doesn't work: logs, common errors |
| [agent-prompt.md](agent-prompt.md) | You want to ask an AI agent to build one for you |

## Source of truth

[`extensions/schema/protocol.schema.json`](../../extensions/schema/protocol.schema.json)
defines the manifest, every view and every method. Headlamp validates **every message
your extension sends** against it, and `headlamp ext test` does the same. Its
`x-methods` table lists each method's direction, kind (request or notification),
params, result and required capability. When the docs and the schema disagree, the schema wins.

## SDKs (optional)

Raw JSON-RPC needs nothing but a JSON library. To save some typing:

- TypeScript/JavaScript: [`extensions/sdk/typescript/`](../../extensions/sdk/typescript/).
  Copy `headlamp.ts` and `protocol.ts` into your extension's `lib/`, then run with
  `node index.ts` (Node 22.18+, no build step).
- Python: [`extensions/sdk/python/headlamp.py`](../../extensions/sdk/python/headlamp.py).
  Copy it next to your `main.py`. Standard library only.

## Examples in this repo

| Folder | Shows |
| --- | --- |
| [`extensions/examples/hello-ts`](../../extensions/examples/hello-ts) | TypeScript SDK: list with sections, detail, form, storage, a no-view command |
| [`extensions/examples/unicode-py`](../../extensions/examples/unicode-py) | Plain Python, raw JSON-RPC, no SDK: live search (`filtering: "extension"`) over Unicode character names |
| [`extensions/examples/hello-py-helper`](../../extensions/examples/hello-py-helper) | Python helper: storage, Keychain secrets, push/pop, errors |
| [headlamp-extensions/bitwarden](https://github.com/bash-vollink/headlamp-extensions/tree/main/bitwarden) (own repo) | A real extension: wraps a CLI, unlock form, concealed copies, paste, mock-based tests |
| [headlamp-extensions/bear](https://github.com/bash-vollink/headlamp-extensions/tree/main/bear) | Reads an app's SQLite database read-only, writes through its x-callback-url API (background opens), live search with `#tag` filters, fixture-based tests |

Each has a `test/harness.json` you can copy.

## Where things live on disk

| What | Where |
| --- | --- |
| Installed extensions | `~/Library/Application Support/dev.headlamp.launcher/extensions/<id>/` |
| Dev extensions (loaded in place, reloaded on change) | `extension_dev_paths` in `~/Library/Application Support/dev.headlamp.launcher/config.json` |
| Logs (your stderr) | `~/Library/Logs/Headlamp/extensions/<id>.log` |
| Preferences | `.../dev.headlamp.launcher/extension-preferences.json`; secret ones in the Keychain |
| Storage (`storage/*`) | `.../dev.headlamp.launcher/extension-data/<id>/storage.json` |
| Your writable folder (`supportPath`) | `.../dev.headlamp.launcher/extension-data/<id>/` |
| Secrets (`secrets/*`) | Keychain, service `dev.headlamp.launcher.ext.<id>` |
