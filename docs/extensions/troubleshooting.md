# Troubleshooting and logs

## Where to look

| What | Where |
| --- | --- |
| Your extension's stderr | `~/Library/Logs/Headlamp/extensions/<id>.log`. Rotated at 2 MB (one `.log.1` kept). Each start is marked with a `--- <time> started (pid N) ---` line. |
| Open it from the UI | When an extension shows an error, its error view's primary action (Enter) is "Open Log" |
| Headlamp's own log | Run the binary from a terminal: `RUST_LOG=headlamp=debug /Applications/Headlamp.app/Contents/MacOS/headlamp` |
| Every message, without the GUI | `headlamp ext test <dir> --verbose` (see [testing.md](testing.md)) |

```bash
tail -f ~/Library/Logs/Headlamp/extensions/<id>.log
```

**First step for any problem:** run `headlamp ext validate <dir>` and then `headlamp ext test <dir>`.
They show the exact message and field that's wrong.

## What the errors mean

These are the messages the test harness prints for
[`extensions/test-fixtures/misbehaving`](../../extensions/test-fixtures/misbehaving). The
panel shows the same text in a toast or error view.

| You see | Cause | Fix |
| --- | --- | --- |
| `invalid message: ui/render: at /view/items/0: "title" is a required property; … ('titel' was unexpected)` | A message didn't match the schema. The path points at the field. The message is dropped. | Fix the field. Unknown properties are rejected, so check spelling. |
| `capability: clipboard/copy needs the "clipboard" capability in headlamp.json` | You called a method whose capability isn't declared. You got error `-32000`. | Add it to `capabilities`. |
| `invalid message: invalid JSON: expected ident at line 1 column 2` | Something other than JSON was written to stdout: a stray `print`, `console.log`, or a library's banner. | Log to stderr. The TS SDK redirects `console.log` to stderr; in Python use `print(..., file=sys.stderr)`. |
| `command/run timed out after 10.0s (code -32001)` | You didn't answer the request in time (5 s initialize, 10 s command, 30 s action). Headlamp sent `cancel`. | Answer first and render later; see [cookbook.md](cookbook.md#loading-state-and-async-data). Also check that you flush stdout. |
| `extension exited with status 3 before answering command/run` / `<name> stopped unexpectedly` | The process crashed. The error shows the last stderr lines. | Read the log. The next command starts a fresh process. |
| `initialize timed out after 5.0s` | The process never answered `initialize`: it may be buffering stdout, reading stdin wrong, or slow to start. | Python: run with `-u`. Make sure you read line by line and answer `initialize`. |
| A load error item in the main search: `<dir>: …` | `headlamp.json` is invalid, or a dev path has no manifest. | Run `headlamp ext validate <dir>`. |
| `duplicate extension id "x"; ignored` | Two folders use the same id. Dev paths win over installed ones. | Remove one, or change the id. |
| `couldn't start <program>: No such file or directory` | `run.command` wasn't found. | Use an absolute path, or check that it's on your login-shell PATH (`$SHELL -l -c 'command -v node'`). |

## Common problems

**Nothing happens when I run the command.** For `mode: "view"`, you must send `ui/render`
(or `ui/push`). Make sure you write a newline after each message and flush.

**My messages arrive late, or all at once.** stdout is buffered. Python: `python3 -u`
or `sys.stdout.flush()`. Node: `process.stdout.write` is fine. Others: flush after each line.

**My form lost what the user typed.** Re-rendering a form resets its fields to the
`value`s you send. Copy `formValues` back into the fields when you re-render with an error.
List search text survives re-renders; push and pop keep each level's text and selection.

**Live search shows stale results.** `query/changed` can arrive faster than you answer.
Remember the latest query and drop results for older ones.

**The command works in the harness but not in Headlamp.** Headlamp starts processes with your
**login-shell** PATH, found once at startup. If you just installed a tool, restart Headlamp.
The harness uses the same lookup, so also check the `env` and `preferences` in your script.

**My changes don't show up.** Dev extensions (`extension_dev_paths`) reload when files
change. Installed copies don't: reinstall with `headlamp ext install <dir> --force`, or
install with `--link`. Ones installed from git update with `headlamp ext update <id>` or
the Update button in Settings, and only see what's pushed. Changes to `config.json` itself need a Headlamp restart.

**Paste only copies.** `clipboard/paste` needs Accessibility permission: System Settings →
Privacy & Security → Accessibility → enable Headlamp. Without it you get error `-32003`,
and the text is still on the clipboard.

**macOS keeps asking for Keychain access.** Keychain permissions are tied to the app's code
signature. Unsigned or locally rebuilt copies of Headlamp count as new apps, so macOS asks
again. Choose "Always Allow".

**The extension stops while I'm using it.** It's stopped after `idleTimeoutSeconds`
(default 300) with no traffic **and** no view open. Raise it in the manifest if startup is
expensive or you keep state (an unlocked session) in memory.

**I need to see what Headlamp sent.** `headlamp ext test <dir> --verbose`, or log the
incoming lines to stderr in your extension. Never log secrets.
