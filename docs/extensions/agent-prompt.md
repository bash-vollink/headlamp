# Prompt: ask an agent to build a Headlamp extension

Copy everything in the block below into your coding agent (Claude Code or similar),
and replace the first line with what you want.

````text
Build a Headlamp extension that <WHAT IT SHOULD DO, e.g. "searches my GitHub
notifications and opens them in the browser">.

Headlamp is a macOS launcher. Extensions are folders with a headlamp.json manifest and a
program in any language that speaks JSON-RPC 2.0 over stdin/stdout, one JSON object per
line. Read these before writing code (paths are relative to the Headlamp repo,
~/Code/headlamp):

1. docs/extensions/guide.md         - step by step, with a full example
2. docs/extensions/protocol.md      - every message, with JSON examples
3. docs/extensions/manifest.md      - every headlamp.json field
4. docs/extensions/cookbook.md      - recipes: live search, forms, secrets, clipboard, CLI wrapping
5. docs/extensions/testing.md       - the headless test harness
   docs/extensions/publishing.md    - the template, and installing from git
6. extensions/schema/protocol.schema.json - the source of truth; every message is validated against it
Examples: extensions/examples/hello-ts (TS SDK), extensions/examples/unicode-py
(raw JSON-RPC), and https://github.com/bash-vollink/headlamp-extensions (bitwarden/: a CLI wrapper with mock-based tests; bear/: an app database read-only plus its URL scheme).

Requirements:
- Create the extension in <FOLDER, e.g. ~/Code/<id>> by running
  `headlamp ext new <FOLDER> --name "<Name>"` (add `--lang python` for Python), then
  replace the template's example commands, code, test and icon with the real ones.
  The template is TypeScript with the vendored SDK (`node index.ts`, no build step).
  Raw JSON-RPC in any language is also fine.
- Commit everything it needs to run: installing from git copies the repository and
  never runs `npm install` or any other script.
- Never print anything but protocol messages to stdout. Log to stderr.
- Declare every capability you use (clipboard, paste, open, storage, secrets).
- Give the extension an icon, and commands their own icons where it helps: draw simple
  original SVGs under icons/ (no third-party logos) and set "icon" in headlamp.json.
- A view that updates on a timer must stop it on view/closed (onViewClosed in the SDK).
- Answer command/run within 10 s and action/run within 30 s. Render isLoading first for
  slow data.
- Secrets: store them in preferences of type "password" or via secrets/*. Copy them with
  concealed: true and clearAfterMs. Never log them. Never pass them to other programs
  as command-line arguments (use env vars or stdin).
- Don't use my real accounts or credentials for testing. Mock external services or CLIs
  with fakes under test/.
- Write test/harness.json covering each command, the main actions and error states.
  Use "expect" steps.

Done means:
- `headlamp ext validate <dir>` passes.
- `headlamp ext test <dir>` prints PASS. (`headlamp` is
  /Applications/Headlamp.app/Contents/MacOS/headlamp, or `npm run ext --` in the
  Headlamp repo.)
- A short README.md in the extension says what it does, its preferences, and anything
  I need to install or allow.
- Everything is committed in the extension's git repository (the template created it).
Then tell me how to load it: `headlamp ext install <dir> --link` (reloads as I edit), and
once I push it to GitHub, `headlamp ext install <owner>/<repo>` or Settings → Install
from Git….
````
