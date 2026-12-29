//! Script Command metadata: `# @raycast.key value` comments at the top of a
//! script, in Raycast's format (https://github.com/raycast/script-commands).
//! `@headlamp.key` means the same. Pure parsing, no I/O except `load`.

use serde::Serialize;
use serde_json::Value;
use std::path::{Path, PathBuf};
use std::time::Duration;

/// Only this much of a file is searched for metadata.
const HEAD: usize = 16 * 1024;
/// Raycast's minimum refresh interval.
const MIN_REFRESH: Duration = Duration::from_secs(10);
pub const MAX_ARGUMENTS: usize = 3;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Mode {
    /// Output in its own view, live.
    FullOutput,
    /// Last line in a toast, panel stays open.
    Compact,
    /// Panel closes; last line in a floating message.
    Silent,
    /// First line shown in the search row, refreshed on a timer.
    Inline,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum ArgKind {
    Text,
    Password,
    Dropdown,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Choice {
    pub title: String,
    pub value: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Argument {
    #[serde(rename = "type")]
    pub kind: ArgKind,
    pub placeholder: String,
    pub optional: bool,
    #[serde(skip)]
    pub percent_encoded: bool,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub options: Vec<Choice>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Icon {
    /// Emoji or a couple of characters.
    Text(String),
    /// As written: absolute, `~/…`, or relative to the script.
    File(String),
    Remote(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Script {
    pub path: PathBuf,
    pub title: String,
    pub mode: Mode,
    pub package: String,
    pub icon: Option<Icon>,
    pub cwd: Option<String>,
    pub needs_confirmation: bool,
    pub refresh: Option<Duration>,
    pub arguments: Vec<Argument>,
    pub description: Option<String>,
    pub author: Option<String>,
    /// Problems that don't stop the script from loading.
    pub warnings: Vec<String>,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Parsed {
    /// No metadata, a template, or for another platform.
    NotAScript,
    /// Has metadata, but something required is missing or malformed.
    Invalid(Vec<String>),
    Ok(Box<Script>),
}

/// Read and parse a file's header.
pub fn load(path: &Path) -> Parsed {
    use std::io::Read;
    let name = path.file_name().map(|n| n.to_string_lossy().into_owned());
    if name.is_none_or(|n| n.starts_with('.') || n.contains(".template.")) {
        return Parsed::NotAScript;
    }
    let mut head = Vec::new();
    let read = std::fs::File::open(path).and_then(|f| f.take(HEAD as u64).read_to_end(&mut head));
    if read.is_err() || head.contains(&0) {
        return Parsed::NotAScript;
    }
    parse(path, &String::from_utf8_lossy(&head))
}

/// `# @raycast.title Foo` → ("title", "Foo"). Keys are lowercased.
fn directive(line: &str) -> Option<(String, &str)> {
    let l = line.trim_start_matches('\u{feff}').trim_start();
    let l = ["//", "--", "#"].iter().find_map(|c| l.strip_prefix(c))?;
    let l = l.trim_start_matches(['#', '/', '-']).trim_start();
    let l = l
        .strip_prefix("@raycast.")
        .or_else(|| l.strip_prefix("@headlamp."))?;
    let (key, value) = l.split_once(char::is_whitespace).unwrap_or((l, ""));
    Some((key.to_ascii_lowercase(), value.trim()))
}

pub fn parse(path: &Path, head: &str) -> Parsed {
    let fields: Vec<(String, &str)> = head.lines().filter_map(directive).collect();
    if fields.is_empty() {
        return Parsed::NotAScript;
    }
    let get = |k: &str| {
        fields
            .iter()
            .find(|(key, v)| key == k && !v.is_empty())
            .map(|(_, v)| *v)
    };
    if let Some(p) = get("platform")
        && !p.to_ascii_lowercase().contains("macos")
    {
        return Parsed::NotAScript;
    }

    let mut errors = Vec::new();
    let mut warnings = Vec::new();
    match get("schemaversion") {
        Some("1") => {}
        Some(v) => errors.push(format!("schemaVersion {v} isn't supported (use 1)")),
        None => errors.push("schemaVersion is missing (use 1)".into()),
    }
    let title = get("title").unwrap_or_default().to_owned();
    if title.is_empty() {
        errors.push("title is missing".into());
    }
    let mut mode = match get("mode").map(str::to_ascii_lowercase).as_deref() {
        Some("fulloutput") => Mode::FullOutput,
        Some("compact") => Mode::Compact,
        Some("silent") => Mode::Silent,
        Some("inline") => Mode::Inline,
        Some(m) => {
            errors.push(format!(
                "mode {m:?} is unknown (use fullOutput, compact, silent or inline)"
            ));
            Mode::Compact
        }
        None => {
            errors.push("mode is missing (use fullOutput, compact, silent or inline)".into());
            Mode::Compact
        }
    };
    let mut refresh = None;
    if mode == Mode::Inline {
        refresh = get("refreshtime").and_then(duration);
        match refresh {
            // Raycast's rule: inline needs a refresh time, else it's compact.
            None => {
                warnings.push(
                    "inline mode needs a refreshTime like 30s, 5m, 1h or 1d; running as compact"
                        .into(),
                );
                mode = Mode::Compact;
            }
            Some(d) if d < MIN_REFRESH => refresh = Some(MIN_REFRESH),
            _ => {}
        }
    }

    let mut arguments = Vec::new();
    for n in 1..=MAX_ARGUMENTS {
        if let Some(raw) = get(&format!("argument{n}")) {
            match argument(raw) {
                Ok(a) => arguments.push(a),
                Err(e) => errors.push(format!("argument{n}: {e}")),
            }
        }
    }
    if fields.iter().any(|(k, _)| k == "argument4") {
        warnings.push(format!("only {MAX_ARGUMENTS} arguments are supported"));
    }

    // Headlamp is always dark, so iconDark wins.
    let icon = get("icondark").or_else(|| get("icon")).and_then(|raw| {
        let icon = parse_icon(raw);
        if icon.is_none() {
            warnings.push(format!(
                "icon {raw:?} isn't an emoji, an image path or an https URL"
            ));
        }
        icon
    });

    if !errors.is_empty() {
        return Parsed::Invalid(errors);
    }
    let folder = path
        .parent()
        .and_then(Path::file_name)
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    Parsed::Ok(Box::new(Script {
        path: path.to_owned(),
        title,
        mode,
        package: get("packagename").map(str::to_owned).unwrap_or(folder),
        icon,
        cwd: get("currentdirectorypath").map(str::to_owned),
        needs_confirmation: get("needsconfirmation")
            .is_some_and(|v| v.eq_ignore_ascii_case("true")),
        refresh,
        arguments,
        description: get("description").map(str::to_owned),
        author: get("author").map(str::to_owned),
        warnings,
    }))
}

fn duration(s: &str) -> Option<Duration> {
    let s = s.trim();
    let split = s.find(|c: char| !c.is_ascii_digit())?;
    let n: u64 = s[..split].parse().ok().filter(|n| *n > 0)?;
    let unit = match s[split..].trim() {
        "s" => 1,
        "m" => 60,
        "h" => 3600,
        "d" => 86400,
        _ => return None,
    };
    // Cap at a year: keeps timer arithmetic far from overflow.
    Some(Duration::from_secs(n.saturating_mul(unit).min(366 * 86400)))
}

fn parse_icon(raw: &str) -> Option<Icon> {
    if raw.starts_with("https://") {
        return Some(Icon::Remote(raw.to_owned()));
    }
    if raw.contains("://") {
        return None;
    }
    let ext = raw.rsplit_once('.').map(|(_, e)| e.to_ascii_lowercase());
    if raw.contains('/') || ext.is_some_and(|e| IMAGE_EXTS.iter().any(|(x, _)| *x == e)) {
        return Some(Icon::File(raw.to_owned()));
    }
    // Emoji can be many code points (families, flags), words are not icons.
    let word = raw.chars().filter(|c| c.is_ascii_alphanumeric()).count() > 2;
    (raw.chars().count() <= 12 && !word).then(|| Icon::Text(raw.to_owned()))
}

pub const IMAGE_EXTS: &[(&str, &str)] = &[
    ("png", "image/png"),
    ("jpg", "image/jpeg"),
    ("jpeg", "image/jpeg"),
    ("svg", "image/svg+xml"),
    ("gif", "image/gif"),
    ("webp", "image/webp"),
    ("ico", "image/x-icon"),
    ("icns", "image/icns"),
];

/// Some published scripts have `{"type": "text", }`.
fn without_trailing_commas(json: &str) -> String {
    let mut out = String::with_capacity(json.len());
    let (mut in_string, mut escaped) = (false, false);
    for (i, c) in json.char_indices() {
        if in_string {
            in_string = c != '"' || escaped;
            escaped = c == '\\' && !escaped;
        } else if c == '"' {
            in_string = true;
        } else if c == ',' && json[i + 1..].trim_start().starts_with(['}', ']']) {
            continue;
        }
        out.push(c);
    }
    out
}

fn argument(raw: &str) -> Result<Argument, String> {
    let v: Value = serde_json::from_str(raw)
        .or_else(|e| serde_json::from_str(&without_trailing_commas(raw)).map_err(|_| e))
        .map_err(|e| format!("not valid JSON ({e})"))?;
    if !v.is_object() {
        return Err("must be a JSON object".into());
    }
    let flag = |k: &str| match v.get(k) {
        Some(Value::Bool(b)) => *b,
        Some(Value::String(s)) => s.eq_ignore_ascii_case("true"),
        _ => false,
    };
    let kind = match v.get("type").and_then(Value::as_str) {
        // `secure` is Raycast's older spelling of `"type": "password"`.
        Some("text") if flag("secure") => ArgKind::Password,
        Some("text") => ArgKind::Text,
        Some("password") => ArgKind::Password,
        Some("dropdown") => ArgKind::Dropdown,
        Some(t) => {
            return Err(format!(
                "unknown type {t:?} (use text, password or dropdown)"
            ));
        }
        None => return Err("type is missing (use text, password or dropdown)".into()),
    };
    let mut options = Vec::new();
    if kind == ArgKind::Dropdown {
        for o in v
            .get("data")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
        {
            let s = |k: &str| match o.get(k) {
                Some(Value::String(s)) => Some(s.clone()),
                Some(Value::Number(n)) => Some(n.to_string()),
                Some(Value::Bool(b)) => Some(b.to_string()),
                _ => None,
            };
            let value = s("value").ok_or("every data entry needs a value")?;
            options.push(Choice {
                title: s("title").unwrap_or_else(|| value.clone()),
                value,
            });
        }
        if options.is_empty() {
            return Err("a dropdown needs data: [{\"title\": …, \"value\": …}]".into());
        }
    }
    Ok(Argument {
        kind,
        placeholder: v
            .get("placeholder")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned(),
        optional: flag("optional"),
        percent_encoded: flag("percentEncoded"),
        options,
    })
}

/// Check the user's values and turn them into the script's argv. Every declared
/// argument is passed, optional empty ones as "", so `$2` is always the second.
pub fn argv(args: &[Argument], values: &[String]) -> Result<Vec<String>, String> {
    use percent_encoding::{AsciiSet, NON_ALPHANUMERIC, utf8_percent_encode};
    const KEEP: &AsciiSet = &NON_ALPHANUMERIC
        .remove(b'-')
        .remove(b'_')
        .remove(b'.')
        .remove(b'~');
    args.iter()
        .enumerate()
        .map(|(i, a)| {
            let v = values.get(i).map(String::as_str).unwrap_or_default();
            if v.is_empty() && !a.optional {
                let name = if a.placeholder.is_empty() {
                    format!("Argument {}", i + 1)
                } else {
                    a.placeholder.clone()
                };
                return Err(format!("{name} is required"));
            }
            if v.contains('\0') {
                return Err("arguments can't contain NUL characters".into());
            }
            if a.kind == ArgKind::Dropdown
                && !v.is_empty()
                && !a.options.iter().any(|o| o.value == v)
            {
                return Err(format!("{v:?} isn't one of the choices"));
            }
            Ok(if a.percent_encoded {
                utf8_percent_encode(v, KEEP).to_string()
            } else {
                v.to_owned()
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ok(head: &str) -> Script {
        match parse(Path::new("/s/Tools/x.sh"), head) {
            Parsed::Ok(s) => *s,
            other => panic!("{other:?}"),
        }
    }
    fn errs(head: &str) -> Vec<String> {
        match parse(Path::new("/s/Tools/x.sh"), head) {
            Parsed::Invalid(e) => e,
            other => panic!("{other:?}"),
        }
    }
    const BASE: &str = "#!/bin/bash\n# @raycast.schemaVersion 1\n# @raycast.title Hi there\n";

    #[test]
    fn full_header() {
        let s = ok(&format!(
            "{BASE}# @raycast.mode fullOutput\n# @raycast.packageName Web\n# @raycast.icon 🛩\n\
             # @raycast.currentDirectoryPath ~\n# @raycast.needsConfirmation true\n\
             # @raycast.argument1 {{ \"type\": \"text\", \"placeholder\": \"from\", \"percentEncoded\": true }}\n\
             # @raycast.argument2 {{ \"type\": \"text\", \"placeholder\": \"to\", \"optional\": true, \"secure\": true }}\n"
        ));
        assert_eq!((s.title.as_str(), s.mode), ("Hi there", Mode::FullOutput));
        assert_eq!(s.package, "Web");
        assert_eq!(s.icon, Some(Icon::Text("🛩".into())));
        assert_eq!(s.cwd.as_deref(), Some("~"));
        assert!(s.needs_confirmation);
        assert_eq!(s.arguments[1].kind, ArgKind::Password);
        assert_eq!(
            argv(&s.arguments, &["a b&c".into()]).unwrap(),
            ["a%20b%26c", ""]
        );
        assert_eq!(argv(&s.arguments, &[]).unwrap_err(), "from is required");
    }

    #[test]
    fn comment_styles_prefix_and_case() {
        for c in ["//", "#", "--", "// "] {
            let s = ok(&format!(
                "{c}@headlamp.schemaVersion 1\r\n{c} @headlamp.title T\r\n  {c} @raycast.Mode Silent\r\n"
            ));
            assert_eq!((s.title.as_str(), s.mode), ("T", Mode::Silent));
            assert_eq!(s.package, "Tools", "falls back to the folder name");
        }
        let not = parse(Path::new("/x.sh"), "echo @raycast.title no comment");
        assert_eq!(not, Parsed::NotAScript);
    }

    #[test]
    fn required_fields_and_bad_values() {
        assert_eq!(errs("# @raycast.icon 🤖").len(), 3);
        assert!(errs(&format!("{BASE}# @raycast.mode loud"))[0].contains("unknown"));
        let e = errs(&format!(
            "{BASE}# @raycast.mode silent\n# @raycast.argument1 {{type: text}}"
        ));
        assert!(e[0].starts_with("argument1: not valid JSON"));
        let e = errs(&format!(
            "{BASE}# @raycast.mode silent\n# @raycast.argument1 {{\"type\": \"dropdown\", \"placeholder\": \"x\"}}"
        ));
        assert!(e[0].contains("needs data"));
    }

    #[test]
    fn inline_refresh() {
        let at = |t: &str| {
            ok(&format!(
                "{BASE}# @raycast.mode inline\n# @raycast.refreshTime {t}"
            ))
        };
        assert_eq!(at("5m").refresh, Some(Duration::from_secs(300)));
        assert_eq!(at("5s").refresh, Some(MIN_REFRESH));
        assert_eq!(at("1d").refresh, Some(Duration::from_secs(86400)));
        for bad in ["", "0s", "soon", "5", "5é"] {
            let s = at(bad);
            assert_eq!((s.mode, s.warnings.len()), (Mode::Compact, 1), "{bad}");
        }
    }

    #[test]
    fn icons() {
        assert_eq!(parse_icon("🦸‍♀️"), Some(Icon::Text("🦸‍♀️".into())));
        assert_eq!(
            parse_icon("images/a.png"),
            Some(Icon::File("images/a.png".into()))
        );
        assert_eq!(parse_icon("a.PNG"), Some(Icon::File("a.PNG".into())));
        assert!(matches!(
            parse_icon("https://x.y/i.png"),
            Some(Icon::Remote(_))
        ));
        assert_eq!(parse_icon("http://x.y/i.png"), None);
        assert_eq!(parse_icon("terminal"), None);
    }

    #[test]
    fn trailing_commas_are_accepted() {
        let a = argument(r#"{"type":"text","placeholder":"a\",}", }"#).unwrap();
        assert_eq!(a.placeholder, "a\",}");
        assert!(argument(r#"{"type":,}"#).is_err());
    }

    #[test]
    fn dropdown_values_are_checked() {
        let a = argument(
            r#"{"type":"dropdown","placeholder":"p","data":[{"title":"On","value":"1"}]}"#,
        )
        .unwrap();
        let a = [a];
        assert!(argv(&a, &["1".into()]).is_ok());
        assert!(argv(&a, &["2".into()]).is_err());
    }

    #[test]
    fn other_platforms_are_skipped() {
        let p = parse(
            Path::new("/x.ps1"),
            &format!("{BASE}# @raycast.mode silent\n# @raycast.platform windows"),
        );
        assert_eq!(p, Parsed::NotAScript);
    }
}
