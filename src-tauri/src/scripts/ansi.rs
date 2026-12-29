//! Terminal output → styled spans for the UI: the SGR colors Raycast supports
//! (named, 8-bit, 24-bit), underline and strikethrough. Every other escape
//! sequence is dropped.

use serde::Serialize;

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct Span {
    pub text: String,
    /// CSS colors.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fg: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bg: Option<String>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub underline: bool,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub strike: bool,
}

/// Raycast's dark-theme palette: black, red, green, yellow, blue, magenta, cyan, white.
const NAMED: [&str; 8] = [
    "#000000", "#ff6363", "#59d499", "#ffc531", "#56c2ff", "#cf2f98", "#52eee5", "#ffffff",
];

pub fn spans(text: &str) -> Vec<Span> {
    let text = overwrite(text);
    let mut out: Vec<Span> = Vec::new();
    let mut style = Span::default();
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        if c != '\u{1b}' {
            if c.is_control() && c != '\n' && c != '\t' {
                continue;
            }
            match out.last_mut() {
                Some(s) if same_style(s, &style) => s.text.push(c),
                _ => out.push(Span {
                    text: c.to_string(),
                    ..style.clone()
                }),
            }
            continue;
        }
        match chars.next() {
            // CSI: parameters, then one final byte in @..~
            Some('[') => {
                let mut params = String::new();
                for c in chars.by_ref() {
                    if ('@'..='~').contains(&c) {
                        if c == 'm' {
                            sgr(&params, &mut style);
                        }
                        break;
                    }
                    params.push(c);
                }
            }
            // OSC (titles, links): up to BEL or ESC \
            Some(']') => {
                while let Some(c) = chars.next() {
                    if c == '\u{7}' {
                        break;
                    }
                    if c == '\u{1b}' {
                        chars.next_if_eq(&'\\');
                        break;
                    }
                }
            }
            // Charset selection takes one more character.
            Some('(' | ')') => {
                chars.next();
            }
            _ => {}
        }
    }
    out
}

/// Text without any escape sequences.
pub fn plain(text: &str) -> String {
    spans(text).into_iter().map(|s| s.text).collect()
}

/// A lone carriage return rewrites its line (progress bars): keep the last version.
fn overwrite(text: &str) -> String {
    let text = text.replace("\r\n", "\n");
    if !text.contains('\r') {
        return text;
    }
    text.split('\n')
        .map(|l| {
            let l = l.trim_end_matches('\r');
            l.rsplit_once('\r').map_or(l, |(_, last)| last)
        })
        .collect::<Vec<_>>()
        .join("\n")
}

fn same_style(a: &Span, b: &Span) -> bool {
    a.fg == b.fg && a.bg == b.bg && a.underline == b.underline && a.strike == b.strike
}

fn sgr(params: &str, s: &mut Span) {
    let mut p = params.split([';', ':']).map(|n| {
        if n.is_empty() {
            Some(0)
        } else {
            n.parse::<u16>().ok()
        }
    });
    while let Some(code) = p.next() {
        let Some(code) = code else { continue };
        match code {
            0 => *s = Span::default(),
            4 => s.underline = true,
            9 => s.strike = true,
            24 => s.underline = false,
            29 => s.strike = false,
            30..=37 => s.fg = Some(NAMED[code as usize - 30].into()),
            90..=97 => s.fg = Some(bright(code - 90)),
            40..=47 => s.bg = Some(NAMED[code as usize - 40].into()),
            100..=107 => s.bg = Some(bright(code - 100)),
            39 => s.fg = None,
            49 => s.bg = None,
            38 | 48 => {
                let color = match p.next().flatten() {
                    Some(5) => p.next().flatten().and_then(eight_bit),
                    Some(2) => {
                        let mut byte = || p.next().flatten().filter(|n| *n < 256);
                        match (byte(), byte(), byte()) {
                            (Some(r), Some(g), Some(b)) => Some(format!("#{r:02x}{g:02x}{b:02x}")),
                            _ => None,
                        }
                    }
                    _ => None,
                };
                if color.is_some() {
                    if code == 38 {
                        s.fg = color;
                    } else {
                        s.bg = color;
                    }
                }
            }
            _ => {}
        }
    }
}

fn bright(i: u16) -> String {
    // Bright black is the usual "dim" gray; the rest match the normal colors.
    if i == 0 {
        "#8a8a8f".into()
    } else {
        NAMED[i as usize].into()
    }
}

fn eight_bit(n: u16) -> Option<String> {
    Some(match n {
        0..=7 => NAMED[n as usize].into(),
        8..=15 => bright(n - 8),
        16..=231 => {
            let n = n - 16;
            let level = |v: u16| if v == 0 { 0 } else { 55 + v * 40 };
            format!(
                "#{:02x}{:02x}{:02x}",
                level(n / 36),
                level(n / 6 % 6),
                level(n % 6)
            )
        }
        232..=255 => {
            let v = 8 + (n - 232) * 10;
            format!("#{v:02x}{v:02x}{v:02x}")
        }
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn raycast_example() {
        let s = spans("a\u{1b}[31;42mred\u{1b}[0m b");
        assert_eq!(s.len(), 3);
        assert_eq!(s[1].text, "red");
        assert_eq!(s[1].fg.as_deref(), Some("#ff6363"));
        assert_eq!(s[1].bg.as_deref(), Some("#59d499"));
        assert_eq!((s[2].text.as_str(), s[2].fg.as_ref()), (" b", None));
    }

    #[test]
    fn extended_colors_and_attributes() {
        assert_eq!(spans("\u{1b}[38;5;196mx")[0].fg.as_deref(), Some("#ff0000"));
        let s = spans("\u{1b}[48;2;1;2;3;4;9mx");
        assert_eq!(s[0].bg.as_deref(), Some("#010203"));
        assert!(s[0].underline && s[0].strike);
        assert!(!spans("\u{1b}[4ma\u{1b}[24mb")[1].underline);
    }

    #[test]
    fn other_sequences_are_stripped() {
        assert_eq!(
            plain("\u{1b}[2J\u{1b}]0;title\u{7}\u{1b}[1mbold\u{1b}(B ok\u{1b}[?25l"),
            "bold ok"
        );
        assert_eq!(plain("10%\r50%\r100%\ndone\r\n"), "100%\ndone\n");
        assert_eq!(plain("cut\u{1b}["), "cut");
    }
}
