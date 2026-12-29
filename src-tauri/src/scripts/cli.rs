//! `headlamp script check <file|folder>…` and `headlamp script run <file> [args…]`:
//! try scripts without the app, with the environment the app gives them.

use super::meta::{self, Mode, Parsed};
use super::run::{self, Exit};
use super::{ansi, describe, failure, last_line, scan};
use std::io::Write;
use std::path::{Path, PathBuf};

const USAGE: &str = "usage: headlamp script check <file|folder>…
       headlamp script run <file> [argument…]";

fn say(s: &str) {
    let _ = writeln!(std::io::stdout(), "{s}");
}

pub fn cli(args: &[String]) -> i32 {
    match args.split_first().map(|(c, rest)| (c.as_str(), rest)) {
        Some(("check", paths)) if !paths.is_empty() => check(paths),
        Some(("run", [file, args @ ..])) => run_one(Path::new(file), args),
        _ => {
            say(USAGE);
            2
        }
    }
}

fn check(paths: &[String]) -> i32 {
    let mut found = scan::Found::default();
    for p in paths.iter().map(PathBuf::from) {
        if p.is_dir() {
            let f = scan::scan(&[p]);
            found.scripts.extend(f.scripts);
            found.problems.extend(f.problems);
            continue;
        }
        match meta::load(&p) {
            Parsed::Ok(s) => found.scripts.push(*s),
            Parsed::Invalid(errors) => found.problems.push(scan::Problem { path: p, errors }),
            Parsed::NotAScript => found.problems.push(scan::Problem {
                path: p,
                errors: vec![
                    "no @raycast metadata for macOS (or a template or unreadable file)".into(),
                ],
            }),
        }
    }
    for s in &found.scripts {
        say(&format!(
            "ok    {}: {} ({}, {:?}, {} argument(s))",
            s.path.display(),
            s.title,
            s.package,
            s.mode,
            s.arguments.len()
        ));
        for w in &s.warnings {
            say(&format!("      note: {w}"));
        }
    }
    for p in &found.problems {
        say(&format!(
            "error {}: {}",
            p.path.display(),
            p.errors.join("; ")
        ));
    }
    say(&format!(
        "{} ok, {} with errors",
        found.scripts.len(),
        found.problems.len()
    ));
    i32::from(!found.problems.is_empty())
}

fn run_one(file: &Path, args: &[String]) -> i32 {
    let file = std::path::absolute(file).unwrap_or_else(|_| file.to_owned());
    let script = match meta::load(&file) {
        Parsed::Ok(s) => s,
        _ => return check(&[file.to_string_lossy().into_owned()]).max(1),
    };
    let started = meta::argv(&script.arguments, args)
        .and_then(|argv| run::start(&script, &argv, script.mode == Mode::FullOutput));
    let r = match started {
        Ok(r) => r,
        Err(e) => {
            say(&format!("error: {e}"));
            return 1;
        }
    };
    let p = r.process.clone();
    let exit = r.wait(None, |_| {});
    let (out, err) = (p.stdout(), p.stderr());
    let _ = std::io::stdout().write_all(out.as_bytes());
    let _ = std::io::stderr().write_all(err.as_bytes());
    let last = last_line(&out);
    let shown = match (&exit, script.mode) {
        (Exit::Ok, Mode::FullOutput) => "the output above, in its own view".into(),
        (Exit::Ok, Mode::Inline) => ansi::plain(out.lines().next().unwrap_or_default()),
        (Exit::Ok, Mode::Silent) => last.unwrap_or_else(|| "(nothing)".into()),
        (Exit::Ok, Mode::Compact) => last.unwrap_or_else(|| "Done".into()),
        (e, _) => format!(
            "{} failed: {}",
            script.title,
            failure(e, last.or_else(|| last_line(&err)))
        ),
    };
    say(&format!("--- {}. Headlamp shows: {shown}", describe(&exit)));
    match exit {
        Exit::Ok => 0,
        Exit::Failed(c) if c > 0 => c,
        _ => 1,
    }
}
