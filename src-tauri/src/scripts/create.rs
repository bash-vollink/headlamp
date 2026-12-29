//! "Create Script Command": a small working script with its header filled in.

use super::meta::{self, Mode, Parsed};
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

/// (id, extension, shebang, comment prefix, body using the optional argument)
const LANGS: &[(&str, &str, &str, &str, &str)] = &[
    (
        "bash",
        "sh",
        "#!/bin/bash",
        "#",
        "echo \"Hello ${1:-world}\"",
    ),
    (
        "zsh",
        "zsh",
        "#!/bin/zsh",
        "#",
        "echo \"Hello ${1:-world}\"",
    ),
    (
        "python",
        "py",
        "#!/usr/bin/env python3",
        "#",
        "import sys\n\nname = sys.argv[1] if len(sys.argv) > 1 and sys.argv[1] else \"world\"\nprint(f\"Hello {name}\")",
    ),
    (
        "node",
        "js",
        "#!/usr/bin/env node",
        "//",
        "const name = process.argv[2] || 'world'\nconsole.log(`Hello ${name}`)",
    ),
    (
        "applescript",
        "applescript",
        "#!/usr/bin/osascript",
        "#",
        "on run argv\n  set who to \"world\"\n  if (count of argv) > 0 and item 1 of argv is not \"\" then set who to item 1 of argv\n  return \"Hello \" & who\nend run",
    ),
    (
        "swift",
        "swift",
        "#!/usr/bin/swift",
        "//",
        "let args = CommandLine.arguments\nlet name = args.count > 1 && !args[1].isEmpty ? args[1] : \"world\"\nprint(\"Hello \\(name)\")",
    ),
    (
        "ruby",
        "rb",
        "#!/usr/bin/env ruby",
        "#",
        "name = ARGV[0].to_s.empty? ? \"world\" : ARGV[0]\nputs \"Hello #{name}\"",
    ),
];

pub struct Options<'a> {
    pub title: &'a str,
    pub lang: &'a str,
    pub mode: &'a str,
    pub icon: &'a str,
    pub argument: bool,
}

/// Write the script into `dir` (created if missing) and return its path.
pub fn create(dir: &Path, o: &Options) -> Result<PathBuf, String> {
    let (_, ext, shebang, c, body) = LANGS
        .iter()
        .find(|l| l.0 == o.lang)
        .ok_or_else(|| format!("unknown language {}", o.lang))?;
    // One line each: a line break would end the comment.
    let line = |s: &str| s.split_whitespace().collect::<Vec<_>>().join(" ");
    let title = line(o.title);
    let slug = crate::extensions::scaffold::slug(&title);
    let slug = if slug.is_empty() { "script" } else { &slug };
    let path = dir.join(format!("{slug}.{ext}"));

    let mut text = format!(
        "{shebang}\n\n{c} Required parameters:\n{c} @raycast.schemaVersion 1\n{c} @raycast.title {title}\n{c} @raycast.mode {}\n",
        line(o.mode)
    );
    if o.mode == "inline" {
        text += &format!("{c} @raycast.refreshTime 5m\n");
    }
    text += &format!("\n{c} Optional parameters:\n");
    if !o.icon.trim().is_empty() {
        text += &format!("{c} @raycast.icon {}\n", line(o.icon));
    }
    if o.argument {
        text += &format!(
            "{c} @raycast.argument1 {{ \"type\": \"text\", \"placeholder\": \"Name\", \"optional\": true }}\n"
        );
    }
    text += &format!("\n{body}\n");

    match meta::parse(&path, &text) {
        Parsed::Ok(s) if s.mode != Mode::Compact || o.mode == "compact" => {}
        Parsed::Invalid(e) => return Err(e.join("; ")),
        _ => return Err("couldn't make a valid header".into()),
    }
    std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    use std::io::Write;
    let mut f = std::fs::File::create_new(&path).map_err(|e| match e.kind() {
        std::io::ErrorKind::AlreadyExists => format!("{} already exists", path.display()),
        _ => format!("{}: {e}", path.display()),
    })?;
    f.write_all(text.as_bytes())
        .and_then(|_| f.set_permissions(PermissionsExt::from_mode(0o755)))
        .map_err(|e| e.to_string())?;
    Ok(path)
}

#[cfg(test)]
mod tests {
    use super::super::run;
    use super::*;

    #[test]
    fn every_template_loads_and_the_system_ones_run() {
        let dir = std::env::temp_dir().join(format!("headlamp-create-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        for l in LANGS {
            let o = Options {
                title: &format!("Say Hi {}", l.0),
                lang: l.0,
                mode: "inline",
                icon: "👋",
                argument: true,
            };
            let path = create(&dir, &o).unwrap();
            assert!(create(&dir, &o).unwrap_err().contains("already exists"));
            let Parsed::Ok(s) = meta::load(&path) else {
                panic!("{}", l.0)
            };
            assert_eq!((s.mode, s.arguments.len()), (Mode::Inline, 1));
            if matches!(l.0, "bash" | "zsh" | "applescript") {
                for (arg, want) in [("", "Hello world\n"), ("Bo", "Hello Bo\n")] {
                    let r = run::start(&s, &[arg.into()], false).unwrap();
                    let p = r.process.clone();
                    assert_eq!(r.wait(None, |_| {}), run::Exit::Ok);
                    assert_eq!(p.stdout(), want, "{}", l.0);
                }
            }
        }
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
