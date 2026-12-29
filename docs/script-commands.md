# Script Commands

A script command is one executable file, in any language, with a few comments at the top.
Headlamp reads the comments and shows the script in the search. The format is
[Raycast's](https://github.com/raycast/script-commands), so scripts written for Raycast
work here, and the other way round.

Use a script when the job is "run this, maybe with some text, and show what it says".
For lists, forms or anything interactive, write an [extension](extensions/README.md).

```bash
#!/bin/bash

# @raycast.schemaVersion 1
# @raycast.title Search Flights
# @raycast.mode silent
# @raycast.icon 🛩
# @raycast.packageName Web Searches
# @raycast.argument1 { "type": "text", "placeholder": "from", "percentEncoded": true }
# @raycast.argument2 { "type": "text", "placeholder": "to", "percentEncoded": true }

open "https://www.google.com/search?q=flights%20from%20$1%20to%20$2"
```

## Add scripts

Settings → **Script Commands** → **Add Folder…**. Every script in the folder and its
subfolders (six levels) becomes a command. Saving a file is enough to load or update it.
The page also lists scripts that didn't load and why, records a global hotkey for each
script, and creates new ones from a template (**Create Script Command** in the search opens it).

In `config.json`: `"scripts": { "folders": ["~/scripts"] }`.

[`examples/scripts`](../examples/scripts) has one of each kind to copy from.

Not loaded: names starting with a dot or containing `.template.`, documentation files
(`.md`, `.txt`, `.html`, `.json`), `node_modules`, and scripts whose `platform` isn't macOS.

## Header

One `@raycast.key value` per line, in a `#`, `//` or `--` comment within the first 16 KB.
`@headlamp.key` means the same, but only Headlamp reads it.

| Key | Required | Meaning |
| --- | --- | --- |
| `schemaVersion` | yes | Always `1` |
| `title` | yes | Name in the search |
| `mode` | yes | `fullOutput`, `compact`, `silent` or `inline` (below) |
| `packageName` | | Shown next to the title. Default: the folder's name |
| `icon` | | An emoji, an image path (absolute, `~/…`, or relative to the script), or an `https://` URL. PNG, JPEG, SVG, GIF, WebP, ICO |
| `iconDark` | | Used instead of `icon`, because Headlamp is always dark |
| `argument1` … `argument3` | | Inputs, as JSON (below) |
| `needsConfirmation` | | `true` asks before running |
| `refreshTime` | for `inline` | `30s`, `5m`, `12h`, `1d`. At least 10 seconds |
| `currentDirectoryPath` | | Working directory. Default: the script's folder. `~`, absolute, or relative to the script |
| `description`, `author`, `authorURL` | | Documentation. The description shows in Settings and the confirmation |

## Output modes

| Mode | What you see |
| --- | --- |
| `fullOutput` | Everything it prints (stdout and stderr), live, in its own view. ⌘. stops it, ⌘R runs it again, ⌘C copies the output, ⌘E edits the script. Closing the view doesn't stop the script; run the command again to get back to it |
| `compact` | The last line, at the bottom of the panel (or in a floating message if you closed it) |
| `silent` | The panel closes first. The last line, if there is one, floats near the bottom of the screen |
| `inline` | The first line, in the search row in place of the package name. It refreshes every `refreshTime`; Enter refreshes now |

Exit with a code other than 0 to report a failure: the last line printed (stdout, else
stderr) is the error message.

`inline` without a valid `refreshTime` runs as `compact`. Only the first 10 inline scripts
(by folder, then path) refresh on their own, and one that takes over 60 seconds is stopped.

Colors work in `fullOutput` and `inline`: the 8 named ones, 8-bit and 24-bit, foreground
and background, plus underline and strikethrough. Other escape codes are removed.

## Arguments

```text
# @raycast.argument1 { "type": "text", "placeholder": "query", "percentEncoded": true }
# @raycast.argument2 { "type": "password", "placeholder": "token", "optional": true }
# @raycast.argument3 { "type": "dropdown", "placeholder": "size", "data": [{ "title": "Small", "value": "s" }] }
```

Inputs appear next to the search field when the script is selected. Tab moves between
them; Enter runs the script, or goes to the first required input that's empty. From a
global hotkey you get a form instead.

The script gets them as `$1`, `$2`, `$3`. Every declared argument is passed, an empty
optional one as `""`. `percentEncoded` encodes the value for use in a URL. `"secure": true`
is the old spelling of `"type": "password"`.

## How scripts run

- An executable file runs through its `#!` line. One that isn't executable, or has no `#!`
  line, runs with the interpreter the line names, or the usual one for its extension.
- `PATH` is the one from your login shell. `LANG` is your macOS language, or `C.UTF-8`.
  Aliases and functions from your shell profile aren't there; use `#!/bin/zsh -l` if you need them.
- There's no input: stdin is empty.
- macOS permission prompts (Automation, Accessibility, files) name Headlamp. The first
  AppleScript that controls an app asks once per app.
- Arguments and output are never logged. Lines like `scripts: 6 loaded` are.
- Remote icons are downloaded once and cached.

## Check a script without the app

```bash
/Applications/Headlamp.app/Contents/MacOS/headlamp script check ~/scripts
/Applications/Headlamp.app/Contents/MacOS/headlamp script run ~/scripts/flights.sh Paris Rome
```

`check` takes files or folders, prints a line per script with any problem, and exits 1 if
something didn't load. `run` uses the same environment as the app, prints the output and
what Headlamp would show, and exits with the script's code. It doesn't ask for confirmation.

## For AI agents

Write one file in one of the user's script folders (`scripts.folders` in
`~/Library/Application Support/dev.headlamp.launcher/config.json`), `chmod +x` it, and run
`script check` on it, then `script run` if running it is harmless. Pick `silent` for
actions, `compact` for a one-line result, `fullOutput` for more, `inline` for a status
worth seeing all the time. Set `needsConfirmation` for anything destructive. Quote `"$1"`.
Print one clear last line, and on failure print the reason and exit 1.

## Differences from Raycast

- Scripts can't be used as fallback commands, and there are no aliases.
- Compiled `.scpt` files and Windows scripts aren't loaded; use `.applescript`.
- Not executable? Headlamp runs it anyway.
- stderr shows in the output view, and `fullOutput` scripts keep running when it closes.
