# Testing without the GUI

`headlamp ext` runs your extension the way Headlamp does, without a window. It's the
fastest way to develop, and the way agents should check their work.

```bash
headlamp ext validate <dir>...                       # check headlamp.json
headlamp ext test <dir> [--script <file>] [--verbose] # run it and check every message
headlamp ext install <dir> [--link] [--force]          # install into the extensions folder
headlamp ext new <dir> [--name …] [--lang ts|python]   # start from the template (publishing.md)
headlamp ext install <owner/repo | URL>[#ref] [--only ids | --all]   # install from git
headlamp ext update <id> | --all;  ext uninstall <id>;  ext list
```

`headlamp` is the binary inside the app: `/Applications/Headlamp.app/Contents/MacOS/headlamp`.
From the Headlamp repo: `npm run ext -- test <dir>`. `npm run test:ext` runs every extension in the repo.

## `validate`

Checks the manifest against the schema plus the extra rules in
[manifest.md](manifest.md#extra-checks-beyond-the-schema). It warns if `run.command` isn't
on your login-shell PATH. Exit code 0 means all valid.

```
✓ hello-ts 1.0.0 (extensions/examples/hello-ts): 2 command(s), 1 preference(s), capabilities: [clipboard, storage]
```

## `test`

Starts the extension, sends `initialize`, runs a script, and prints a timestamped transcript:
`→` is what Headlamp sent and `←` is what the extension sent. **Every message from the
extension is validated against the schema**, and capabilities are checked.
Invalid messages, undeclared capabilities, timeouts, crashes and failed expectations are
printed as `✗` lines and make the run fail (exit code 1).

Without `--script`, it uses `<dir>/test/harness.json` if that exists. Otherwise it runs
every command once and sends a query to each view command.

The test host behaves like Headlamp, with a few differences:

- `clipboard/copy`, `clipboard/paste` and `open` are recorded, not performed. Your
  clipboard isn't touched.
- `storage/*` and `secrets/*` use in-memory maps, seeded from the script.
- Preferences come from the script, with manifest defaults for the rest.
- `supportPath` is a temporary folder.
- Concealed clipboard text, secret preferences, `secrets/*` values (both directions) and
  password form fields are replaced with placeholders such as `<concealed: 12 chars>`,
  `<secret>` and `<password>`.

Example output:

```
headlamp ext test: hello-ts 1.0.0 (extensions/examples/hello-ts)
script: extensions/examples/hello-ts/test/harness.json
[     0ms] # list renders with sections and actions
[    31ms] → initialize {"extensionId":"hello-ts",…}
[    80ms] ← result (id 1) {}
[    81ms] → command/run {"command":"greetings"}
[    84ms] ← ui/render {"view":{"type":"list",…}}
[    85ms] ✓ expect ui/render /view/items/0/id == "en"
…
PASS: 23 steps, 19 messages from the extension, all valid
```

`--verbose` prints full messages; otherwise anything over 400 characters is shortened.

## Script format (`test/harness.json`)

```json
{
  "preferences": { "name": "Ada", "bwPath": "./test/mock-bw/bw" },
  "storage": { "recent": ["en"] },
  "secrets": { "token": "fake-token" },
  "env": { "MOCK_MODE": "locked" },
  "steps": [
    { "comment": "open the list" },
    { "run": "greetings" },
    { "expect": { "method": "ui/render", "path": "/view/items/0/title", "equals": "Hello" } },
    { "query": "bon" },
    { "expect": { "method": "ui/render", "contains": "Bonjour" } },
    { "action": "copy", "item": "fr" },
    { "expect": { "method": "clipboard/copy", "path": "/text", "equals": "Bonjour" } },
    { "action": "submit", "form": { "who": "Grace" } },
    { "action": "explode", "expectError": true },
    { "pop": true },
    { "send": "{\"jsonrpc\":\"2.0\",\"method\":\"shutdown\",\"params\":{}}" },
    { "sleep": 200 }
  ]
}
```

Top-level keys (all optional): `preferences`, `storage`, `secrets` (initial values) and
`env` (environment variables for the extension process; handy for switching a mock).

Steps:

| Step | Does |
| --- | --- |
| `{"run": "<command>", "arguments": {…}?}` | Sends `command/run` and waits for the response |
| `{"query": "<text>"}` | Sends `query/changed` |
| `{"action": "<actionId>", "item": "<itemId>"?, "form": {…}?}` | Sends `action/run` (with `formValues` from `form`) and waits |
| `{"pop": true}` | Sends `view/popped`, as if the user pressed Esc |
| `{"close": true}` | Sends `view/closed`, as if the panel was hidden |
| `{"send": "<raw line>" or {…}}` | Writes a raw line to the extension's stdin |
| `{"sleep": <ms>}` | Waits |
| `{"expect": {…}}` | Waits for a matching message (see below) |
| `{"expectNone": {"method": "ui/render", "timeoutMs": 1000}}` | Fails if that method arrives within `timeoutMs` (e.g. a timer still running after `close`) |
| `{"comment": "<text>"}` | Prints a heading; can be added to any step |

Add `"expectError": true` to `run` or `action` steps that should fail.

### `expect`

```json
{ "expect": { "method": "ui/render", "path": "/view/items/0/id", "equals": "en", "contains": "Hello", "timeoutMs": 5000 } }
```

- `method`: the extension → host method to wait for. Default `ui/render`.
- `path`: a [JSON Pointer](https://datatracker.ietf.org/doc/html/rfc6901) into the
  message's `params`, compared with `equals` (any JSON value). Without `equals`, the path
  only has to exist.
- `contains`: a substring of the params serialized as JSON.
- `timeoutMs`: default 5000.

An `expect` looks at all messages the extension sent **since the last step that wasn't an
`expect` or a lone `comment`**, so several expects in a row can check the same message.

## Testing an extension that wraps a tool

Put a fake tool in `test/` and point the path preference at it. The Bitwarden extension's
[`test/mock-bw/bw`](https://github.com/bash-vollink/headlamp-extensions/blob/main/bitwarden/test/mock-bw/bw) mimics `bw status`,
`unlock`, `list items`, `get totp` and so on. It also fails loudly if the master password
ever shows up in its arguments. Separate scripts cover separate states:

```bash
headlamp ext test .                                    # test/harness.json
headlamp ext test . --script test/not-installed.json
headlamp ext test . --script test/not-logged-in.json
```

## Continuous integration

The template's `.github/workflows/test.yml` (from `headlamp ext new`) downloads the
latest Headlamp release on a macOS runner and runs `ext validate` and `ext test`. Copy
it into an existing extension repository, adding one `ext test --script` line per extra
script. [headlamp-extensions](https://github.com/bash-vollink/headlamp-extensions) holds several extensions and its
`scripts/test.sh` runs every `test/*.json` script and unit test of each.

## Checking failure handling

[`extensions/test-fixtures/misbehaving`](../../extensions/test-fixtures/misbehaving) sends a
bad view, uses an undeclared capability, prints garbage, hangs and crashes. `headlamp ext
test` on it fails with one `✗` per problem; see [troubleshooting.md](troubleshooting.md)
for the exact messages.
