//! `headlamp ext new <dir>` and Settings → Create Extension: write a small,
//! working extension that the user edits and pushes to git. The result passes
//! `headlamp ext validate` and `ext test` as generated (see the tests below and
//! scripts/test-extensions.sh), and installs with `headlamp ext install
//! <owner>/<repo>` once pushed.
//!
//! TypeScript extensions vendor the SDK (lib/headlamp.ts, lib/protocol.ts) and
//! Python ones the helper (headlamp.py), copied from extensions/sdk at build
//! time, so a scaffold always matches the protocol of the Headlamp that made it.

use std::path::{Path, PathBuf};
use std::process::Command;

const SDK_TS: &str = include_str!("../../../extensions/sdk/typescript/headlamp.ts");
const PROTOCOL_TS: &str = include_str!("../../../extensions/sdk/typescript/protocol.ts");
const SDK_PY: &str = include_str!("../../../extensions/sdk/python/headlamp.py");

const SCHEMA_URL: &str = "https://raw.githubusercontent.com/bash-vollink/headlamp/main/extensions/schema/protocol.schema.json#/$defs/Manifest";
const DOCS_URL: &str = "https://github.com/bash-vollink/headlamp/tree/main/docs/extensions";
const RELEASES_URL: &str = "https://github.com/bash-vollink/headlamp/releases/latest";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Lang {
    TypeScript,
    Python,
}

impl Lang {
    pub fn parse(s: &str) -> Option<Lang> {
        match s.to_ascii_lowercase().as_str() {
            "ts" | "typescript" | "node" => Some(Lang::TypeScript),
            "py" | "python" => Some(Lang::Python),
            _ => None,
        }
    }
}

pub struct Options {
    pub name: String,
    pub id: String,
    pub description: String,
    pub lang: Lang,
    /// `git init` and commit the files (skipped inside another repository).
    pub git: bool,
}

/// "My Cool Tool!" → "my-cool-tool". Empty if nothing usable is left.
pub fn slug(name: &str) -> String {
    let mut out = String::new();
    for c in name.chars().flat_map(char::to_lowercase) {
        if c.is_ascii_alphanumeric() {
            out.push(c);
        } else if !out.is_empty() && !out.ends_with('-') {
            out.push('-');
        }
    }
    let out = out.trim_end_matches('-');
    out.chars()
        .take(64)
        .collect::<String>()
        .trim_end_matches('-')
        .to_owned()
}

/// "my-tool" → "My Tool".
fn title_from_id(id: &str) -> String {
    id.split('-')
        .filter(|w| !w.is_empty())
        .map(|w| {
            let mut c = w.chars();
            c.next()
                .map(|f| f.to_uppercase().chain(c).collect::<String>())
                .unwrap_or_default()
        })
        .collect::<Vec<_>>()
        .join(" ")
}

pub fn valid_id(id: &str) -> bool {
    let b = id.as_bytes();
    !b.is_empty()
        && b.len() <= 64
        && b[0].is_ascii_alphanumeric()
        && b.iter()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || *c == b'-')
}

/// The files of a new extension: (relative path, contents).
pub fn files(o: &Options) -> Vec<(&'static str, String)> {
    let fill = |t: &str| {
        t.replace("{{ID}}", &o.id)
            .replace("{{NAME}}", &o.name)
            .replace("{{DESCRIPTION}}", &o.description)
            .replace("{{SCHEMA}}", SCHEMA_URL)
            .replace("{{DOCS}}", DOCS_URL)
            .replace("{{RELEASES}}", RELEASES_URL)
    };
    let manifest = serde_json::to_string_pretty(&serde_json::json!({
        "$schema": SCHEMA_URL,
        "id": o.id,
        "name": o.name,
        "version": "0.1.0",
        "description": o.description,
        "icon": "icons/icon.svg",
        "run": match o.lang {
            Lang::TypeScript => serde_json::json!({"command": "node", "args": ["index.ts"]}),
            Lang::Python => serde_json::json!({"command": "python3", "args": ["-u", "main.py"]}),
        },
        "commands": [
            {"id": "browse", "title": format!("Browse {}", o.name), "subtitle": "A list with actions", "keywords": ["example"], "mode": "view"},
            {"id": "copy-time", "title": "Copy Current Time", "subtitle": o.name, "mode": "no-view"}
        ],
        "preferences": [
            {"id": "greeting", "title": "Greeting", "type": "text", "default": "Hello", "description": "Shown in the list."}
        ],
        "capabilities": ["clipboard", "storage"]
    }))
    .expect("manifest json")
        + "\n";
    let mut out = vec![
        ("headlamp.json", manifest),
        ("README.md", fill(README)),
        ("AGENTS.md", fill(AGENTS)),
        ("test/harness.json", fill(HARNESS)),
        ("icons/icon.svg", ICON.to_owned()),
        (".gitignore", GITIGNORE.to_owned()),
        (".github/workflows/test.yml", fill(WORKFLOW)),
    ];
    match o.lang {
        Lang::TypeScript => {
            out.push(("index.ts", fill(INDEX_TS)));
            out.push(("lib/headlamp.ts", SDK_TS.to_owned()));
            out.push(("lib/protocol.ts", PROTOCOL_TS.to_owned()));
        }
        Lang::Python => {
            out.push(("main.py", fill(MAIN_PY)));
            out.push(("headlamp.py", SDK_PY.to_owned()));
        }
    }
    out
}

/// Write a new extension into `dir` (which must not exist or be empty).
/// Returns a note about git (committed, skipped, or why it failed).
pub fn create(dir: &Path, o: &Options) -> Result<String, String> {
    if !valid_id(&o.id) {
        return Err(format!(
            "“{}” isn't a valid id: use lowercase letters, digits and dashes",
            o.id
        ));
    }
    if o.name.trim().is_empty() {
        return Err("the name is empty".into());
    }
    if dir.exists() {
        let empty = std::fs::read_dir(dir)
            .map_err(|e| format!("{}: {e}", dir.display()))?
            .next()
            .is_none();
        if !empty {
            return Err(format!("{} already exists and isn't empty", dir.display()));
        }
    }
    for (rel, text) in files(o) {
        let p = dir.join(rel);
        if let Some(parent) = p.parent() {
            std::fs::create_dir_all(parent).map_err(|e| format!("{}: {e}", parent.display()))?;
        }
        std::fs::write(&p, text).map_err(|e| format!("{}: {e}", p.display()))?;
    }
    Ok(if o.git { git_init(dir) } else { String::new() })
}

fn git(dir: &Path, args: &[&str]) -> Result<String, String> {
    let out = Command::new("git")
        .args(args)
        .current_dir(dir)
        .env("PATH", crate::platform::shellenv::login_path())
        .env("GIT_TERMINAL_PROMPT", "0")
        .output()
        .map_err(|e| format!("git: {e}"))?;
    if out.status.success() {
        Ok(String::from_utf8_lossy(&out.stdout).trim().to_owned())
    } else {
        Err(String::from_utf8_lossy(&out.stderr).trim().to_owned())
    }
}

fn git_init(dir: &Path) -> String {
    if git(dir, &["rev-parse", "--show-toplevel"]).is_ok() {
        return "inside an existing git repository, so no new one was created".into();
    }
    let res = git(dir, &["init", "--quiet", "--initial-branch=main"])
        .and_then(|_| git(dir, &["add", "-A"]))
        .and_then(|_| {
            git(
                dir,
                &[
                    "commit",
                    "--quiet",
                    "-m",
                    "Create extension from the Headlamp template",
                ],
            )
        });
    match res {
        Ok(_) => "git repository created with a first commit".into(),
        Err(e) => format!("git: {e}"),
    }
}

/// `headlamp ext new <dir> [--name …] [--id …] [--lang ts|python] [--description …] [--no-git]`
pub fn cli(args: &[String]) -> i32 {
    let flag = |n: &str| {
        args.iter()
            .position(|a| a == n)
            .and_then(|i| args.get(i + 1))
            .cloned()
    };
    let mut skip = false;
    let mut dir = None;
    for a in args {
        if skip {
            skip = false;
        } else if matches!(a.as_str(), "--name" | "--id" | "--lang" | "--description") {
            skip = true;
        } else if !a.starts_with("--") && dir.is_none() {
            dir = Some(PathBuf::from(a));
        }
    }
    let Some(dir) = dir else {
        eprintln!(
            "usage: headlamp ext new <dir> [--name \"My Tool\"] [--id my-tool] [--lang ts|python] [--description …] [--no-git]"
        );
        return 2;
    };
    let lang = match flag("--lang").as_deref().map(Lang::parse) {
        None => Lang::TypeScript,
        Some(Some(l)) => l,
        Some(None) => {
            eprintln!("✗ --lang must be ts or python");
            return 2;
        }
    };
    let base = dir
        .file_name()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default();
    let id = flag("--id").unwrap_or_else(|| slug(&flag("--name").unwrap_or_else(|| base.clone())));
    let name = flag("--name").unwrap_or_else(|| title_from_id(&id));
    let o = Options {
        description: flag("--description")
            .unwrap_or_else(|| format!("{name}: a Headlamp extension.")),
        name,
        id,
        lang,
        git: !args.iter().any(|a| a == "--no-git"),
    };
    match create(&dir, &o) {
        Ok(note) => {
            println!("✓ created {} ({}) in {}", o.name, o.id, dir.display());
            if !note.is_empty() {
                println!("  {note}");
            }
            println!(
                "next:\n  headlamp ext test {d}          # run the generated test\n  headlamp ext install {d} --link # load it in Headlamp while you edit\n  push it to GitHub, then anyone can: headlamp ext install <owner>/<repo>",
                d = dir.display()
            );
            0
        }
        Err(e) => {
            eprintln!("✗ {e}");
            1
        }
    }
}

const INDEX_TS: &str = r##"// {{NAME}}: a Headlamp extension. Headlamp runs it as `node index.ts`
// (Node 22.18+ runs TypeScript directly; no build step).
//
// Docs: {{DOCS}}
// Test: headlamp ext test .   (see test/harness.json)
import { run, type Context, type SdkListItem } from './lib/headlamp.ts'

const FRUIT = [
  { id: 'apple', title: 'Apple', emoji: '🍎', color: 'red' },
  { id: 'banana', title: 'Banana', emoji: '🍌', color: 'yellow' },
  { id: 'cherry', title: 'Cherry', emoji: '🍒', color: 'red' },
  { id: 'grape', title: 'Grape', emoji: '🍇', color: 'purple' },
]

function items(ctx: Context): SdkListItem[] {
  const greeting = String(ctx.preferences.greeting ?? 'Hello')
  return FRUIT.map((f) => ({
    id: f.id,
    title: `${f.emoji} ${f.title}`,
    subtitle: `${greeting}, ${f.title.toLowerCase()}!`,
    keywords: [f.color],
    accessories: [{ tag: f.color }],
    actions: [
      {
        id: 'copy',
        title: 'Copy Name',
        onAction: async () => {
          await ctx.copy(f.title)
          ctx.toast(`Copied ${f.title}`, { style: 'success' })
        },
      },
      {
        id: 'details',
        title: 'Show Details',
        shortcut: { key: 'd', modifiers: ['cmd'] },
        onAction: () =>
          ctx.push({
            type: 'detail',
            title: f.title,
            markdown: `# ${f.emoji} ${f.title}\n\nEdit **index.ts** to make this extension yours.`,
            metadata: [{ label: 'Color', value: f.color }],
          }),
      },
    ],
  }))
}

run({
  commands: {
    browse(ctx) {
      ctx.render({ type: 'list', searchBarPlaceholder: 'Search fruit…', items: items(ctx) })
    },
    async 'copy-time'(ctx) {
      const now = new Date().toLocaleTimeString()
      await ctx.copy(now)
      ctx.toast(`Copied ${now}`, { style: 'success' })
      ctx.closePanel()
    },
  },
})
"##;

const MAIN_PY: &str = r##""""{{NAME}}: a Headlamp extension. Headlamp runs it as `python3 -u main.py`.

Docs: {{DOCS}}
Test: headlamp ext test .   (see test/harness.json)
Never print() to stdout: it carries the protocol. Use ctx.log() (stderr).
"""

import time

from headlamp import Extension

FRUIT = [
    {"id": "apple", "title": "Apple", "emoji": "🍎", "color": "red"},
    {"id": "banana", "title": "Banana", "emoji": "🍌", "color": "yellow"},
    {"id": "cherry", "title": "Cherry", "emoji": "🍒", "color": "red"},
    {"id": "grape", "title": "Grape", "emoji": "🍇", "color": "purple"},
]

ext = Extension()


def items(ctx):
    greeting = str(ctx.preferences.get("greeting") or "Hello")
    return [
        {
            "id": f["id"],
            "title": f"{f['emoji']} {f['title']}",
            "subtitle": f"{greeting}, {f['title'].lower()}!",
            "keywords": [f["color"]],
            "accessories": [{"tag": f["color"]}],
            "actions": [
                {"id": "copy", "title": "Copy Name"},
                {"id": "details", "title": "Show Details", "shortcut": {"key": "d", "modifiers": ["cmd"]}},
            ],
        }
        for f in FRUIT
    ]


@ext.command("browse")
def browse(ctx, args):
    ctx.render({"type": "list", "searchBarPlaceholder": "Search fruit…", "items": items(ctx)})


@ext.command("copy-time")
def copy_time(ctx, args):
    now = time.strftime("%H:%M:%S")
    ctx.copy(now)
    ctx.toast(f"Copied {now}", style="success")
    ctx.close_panel()


@ext.on_action
def action(ctx, ev):
    fruit = next((f for f in FRUIT if f["id"] == ev.get("itemId")), None)
    if fruit is None:
        return
    if ev["actionId"] == "copy":
        ctx.copy(fruit["title"])
        ctx.toast(f"Copied {fruit['title']}", style="success")
    elif ev["actionId"] == "details":
        ctx.push({
            "type": "detail",
            "title": fruit["title"],
            "markdown": f"# {fruit['emoji']} {fruit['title']}\n\nEdit **main.py** to make this extension yours.",
            "metadata": [{"label": "Color", "value": fruit["color"]}],
        })


ext.run()
"##;

const HARNESS: &str = r##"{
  "preferences": { "greeting": "Hi" },
  "steps": [
    { "comment": "the list renders and uses the preference" },
    { "run": "browse" },
    { "expect": { "method": "ui/render", "path": "/view/items/0/id", "equals": "apple" } },
    { "expect": { "method": "ui/render", "path": "/view/items/0/subtitle", "equals": "Hi, apple!" } },

    { "comment": "copy goes to the (recorded) clipboard" },
    { "action": "copy", "item": "banana" },
    { "expect": { "method": "clipboard/copy", "path": "/text", "equals": "Banana" } },
    { "expect": { "method": "ui/toast", "path": "/style", "equals": "success" } },

    { "comment": "details push a detail view" },
    { "action": "details", "item": "grape" },
    { "expect": { "method": "ui/push", "path": "/view/type", "equals": "detail" } },
    { "pop": true },

    { "comment": "the no-view command copies and closes the panel" },
    { "run": "copy-time" },
    { "expect": { "method": "clipboard/copy" } },
    { "expect": { "method": "panel/close" } }
  ]
}
"##;

const README: &str = r##"# {{NAME}}

{{DESCRIPTION}}

A [Headlamp](https://github.com/bash-vollink/headlamp) extension.

## Install

From Headlamp: **Settings → Extensions → Install from Git…**, then paste this
repository's URL. Or from a terminal:

```bash
/Applications/Headlamp.app/Contents/MacOS/headlamp ext install <owner>/<repo>
```

Update it later with `headlamp ext update {{ID}}` or the **Update** button on
its Settings page.

## Develop

```bash
headlamp ext test .              # run test/harness.json (no GUI, nothing touches your clipboard)
headlamp ext install . --link    # load this folder in Headlamp; it reloads when you save
```

`headlamp` is `/Applications/Headlamp.app/Contents/MacOS/headlamp`. Edit
`headlamp.json` (commands, preferences, capabilities) and the code, keep the
test passing, then commit and push: the repository is what people install.

Documentation: {{DOCS}}
"##;

const AGENTS: &str = r##"# AGENTS.md: {{NAME}}

This is a Headlamp extension: a child process that speaks JSON-RPC 2.0 over
stdio with the Headlamp launcher. Read the extension docs before changing it:

- Guide: {{DOCS}}/guide.md
- Protocol: {{DOCS}}/protocol.md
- Manifest: {{DOCS}}/manifest.md
- Cookbook: {{DOCS}}/cookbook.md
- Testing: {{DOCS}}/testing.md
- Agent prompt: {{DOCS}}/agent-prompt.md

Rules:

- `headlamp.json` declares commands, preferences and capabilities; every
  message is schema-checked and needs the matching capability.
- Never write to stdout yourself (it carries the protocol); log to stderr.
- Never log secrets, passwords or clipboard contents.
- Keep `test/harness.json` covering every command and action, and make
  `headlamp ext validate .` and `headlamp ext test .` pass before you commit.
  (`headlamp` is `/Applications/Headlamp.app/Contents/MacOS/headlamp`.)
- The SDK in `lib/` (or `headlamp.py`) is vendored; don't edit it.
"##;

const GITIGNORE: &str = "node_modules/\n__pycache__/\n.DS_Store\n";

const ICON: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 64 64"><rect x="4" y="4" width="56" height="56" rx="14" fill="#5b7cfa"/><path d="M20 22h24M20 32h24M20 42h14" stroke="#fff" stroke-width="5" stroke-linecap="round"/></svg>
"##;

const WORKFLOW: &str = r##"# Validates and tests the extension with the latest Headlamp release.
name: test
on:
  push:
  pull_request:
jobs:
  test:
    runs-on: macos-15
    steps:
      - uses: actions/checkout@v4
      - uses: actions/setup-node@v4
        with:
          node-version: 24
      - name: Download Headlamp
        run: |
          curl -fsSL -o Headlamp.zip {{RELEASES}}/download/Headlamp.zip
          ditto -x -k Headlamp.zip "$RUNNER_TEMP"
      - name: Validate and test
        run: |
          HL="$RUNNER_TEMP/Headlamp.app/Contents/MacOS/headlamp"
          "$HL" ext validate .
          "$HL" ext test .
"##;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slugs() {
        assert_eq!(slug("My Cool Tool!"), "my-cool-tool");
        assert_eq!(slug("  --GitHub PRs  "), "github-prs");
        assert_eq!(slug("日本"), "");
        assert_eq!(title_from_id("my-tool"), "My Tool");
        assert!(valid_id("a-1") && !valid_id("-a") && !valid_id("A") && !valid_id(""));
    }

    #[test]
    fn scaffolds_valid_extensions() {
        for lang in [Lang::TypeScript, Lang::Python] {
            let dir = std::env::temp_dir()
                .join(format!("headlamp-scaffold-{}-{lang:?}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            let o = Options {
                name: "Test Tool".into(),
                id: "test-tool".into(),
                description: "A test.".into(),
                lang,
                git: false,
            };
            create(&dir, &o).unwrap();
            let ext = super::super::manifest::load(&dir, false).expect("valid manifest");
            assert_eq!(ext.id(), "test-tool");
            assert!(create(&dir, &o).is_err(), "refuses a non-empty folder");
            serde_json::from_str::<serde_json::Value>(
                &std::fs::read_to_string(dir.join("test/harness.json")).unwrap(),
            )
            .unwrap();
            let _ = std::fs::remove_dir_all(&dir);
        }
    }
}
