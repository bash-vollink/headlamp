//! Ranking of file hits. Backends return matches in no useful order; this puts
//! the file you most likely meant first: how well the name matches, how
//! recently it was used, and how buried or build-generated its path is.

use super::backend::Hit;
use std::path::Path;

/// Folders whose contents are usually generated: still found, but ranked down.
const GENERATED: &[&str] = &[
    "target",
    "build",
    "dist",
    "out",
    "DerivedData",
    ".build",
    "Pods",
    "__pycache__",
    "venv",
    ".venv",
    "vendor",
    "Caches",
];

const DAY: i64 = 86_400;

/// Lowercased terms of a query, split on whitespace.
pub fn terms(query: &str) -> Vec<String> {
    query
        .split_whitespace()
        .map(|t| t.to_lowercase())
        .filter(|t| !t.is_empty())
        .collect()
}

/// Whether `name` (lowercased) contains every term. Backends may match more
/// loosely (diacritics), so this is only used for files we list ourselves.
pub fn name_matches(name: &str, terms: &[String]) -> bool {
    let n = name.to_lowercase();
    !terms.is_empty() && terms.iter().all(|t| n.contains(t.as_str()))
}

fn word_starts(name: &str) -> Vec<usize> {
    let chars: Vec<char> = name.chars().collect();
    let mut out = Vec::new();
    let mut byte = 0;
    for (i, c) in chars.iter().enumerate() {
        let prev = if i == 0 { None } else { Some(chars[i - 1]) };
        let start = match prev {
            None => true,
            Some(p) => {
                (!p.is_alphanumeric() && c.is_alphanumeric())
                    || (p.is_lowercase() && c.is_uppercase())
                    || (p.is_alphabetic() && c.is_ascii_digit())
            }
        };
        if start {
            out.push(byte);
        }
        byte += c.len_utf8();
    }
    out
}

/// How well `name` matches: 0 (Spotlight-only match) up to 1000 (exact).
pub fn name_score(name: &str, terms: &[String]) -> i64 {
    if terms.is_empty() {
        return 0;
    }
    let lower = name.to_lowercase();
    let stem = match lower.rfind('.') {
        Some(i) if i > 0 => &lower[..i],
        _ => lower.as_str(),
    };
    let joined = terms.join(" ");
    if lower == joined || stem == joined {
        return 1000;
    }
    if lower.starts_with(&joined) {
        return 800;
    }
    // Word starts computed on the original casing (camelCase), mapped to the
    // lowercased string (same byte offsets for the ASCII-heavy common case).
    let starts = if lower.len() == name.len() {
        word_starts(name)
    } else {
        word_starts(&lower)
    };
    let at_word = |t: &str| {
        starts
            .iter()
            .any(|&b| lower.get(b..).is_some_and(|rest| rest.starts_with(t)))
    };
    if terms.iter().all(|t| at_word(t)) {
        return if at_word(&terms[0]) && lower.starts_with(terms[0].as_str()) {
            650
        } else {
            600
        };
    }
    if terms.iter().all(|t| lower.contains(t.as_str())) {
        return 400;
    }
    300
}

fn recency(hit: &Hit, now: i64) -> i64 {
    if let Some(t) = hit.last_used {
        let age = now - t;
        let s = match age {
            a if a < DAY => 200,
            a if a < 7 * DAY => 150,
            a if a < 30 * DAY => 100,
            a if a < 365 * DAY => 40,
            _ => 0,
        };
        if s > 0 {
            return s;
        }
    }
    match hit.modified.map(|t| now - t) {
        Some(a) if a < 7 * DAY => 60,
        Some(a) if a < 30 * DAY => 30,
        _ => 0,
    }
}

/// Total score of one hit. Higher is better.
pub fn score(hit: &Hit, terms: &[String], home: &Path, now: i64) -> i64 {
    let path = Path::new(&hit.path);
    let rel = path.strip_prefix(home).unwrap_or(path);
    let depth = rel.components().count() as i64;
    let mut s = name_score(&hit.name, terms) + recency(hit, now);
    s -= ((depth - 2).max(0) * 8).min(80);
    let parent = rel.parent().unwrap_or(Path::new(""));
    if parent
        .components()
        .any(|c| GENERATED.iter().any(|g| c.as_os_str() == *g))
    {
        s -= 250;
    }
    if hit.is_dir {
        s += 10;
    }
    s
}

/// Sort hits best first and keep `max`. With no terms (recent files), order
/// is purely by last use.
pub fn rank(mut hits: Vec<Hit>, terms: &[String], home: &Path, now: i64, max: usize) -> Vec<Hit> {
    if terms.is_empty() {
        hits.sort_by(|a, b| {
            let ta = a.last_used.or(a.modified).unwrap_or(0);
            let tb = b.last_used.or(b.modified).unwrap_or(0);
            tb.cmp(&ta).then_with(|| a.name.cmp(&b.name))
        });
    } else {
        let mut scored: Vec<(i64, Hit)> = hits
            .into_iter()
            .map(|h| (score(&h, terms, home, now), h))
            .collect();
        scored.sort_by(|(sa, a), (sb, b)| {
            sb.cmp(sa)
                .then_with(|| a.name.len().cmp(&b.name.len()))
                .then_with(|| a.path.cmp(&b.path))
        });
        hits = scored.into_iter().map(|(_, h)| h).collect();
    }
    hits.truncate(max);
    hits
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hit(path: &str) -> Hit {
        Hit {
            name: path.rsplit('/').next().unwrap().to_owned(),
            path: path.to_owned(),
            ..Default::default()
        }
    }

    fn t(q: &str) -> Vec<String> {
        terms(q)
    }

    #[test]
    fn name_match_classes() {
        assert_eq!(name_score("Invoice.pdf", &t("invoice")), 1000);
        assert_eq!(name_score("invoice-2026.pdf", &t("invoice")), 800);
        assert_eq!(name_score("TaxInvoice.pdf", &t("invoice")), 600);
        assert_eq!(name_score("my invoice draft.pdf", &t("draft invoice")), 600);
        assert_eq!(name_score("reinvoiced.txt", &t("invoice")), 400);
        assert_eq!(name_score("Café.txt", &t("cafe")), 300);
    }

    #[test]
    fn exact_beats_recent_partial_and_generated_dirs_sink() {
        let home = Path::new("/Users/me");
        let now = 1_000_000_000;
        let mut recent = hit("/Users/me/Documents/headlamp-notes.md");
        recent.last_used = Some(now - 3600);
        let exact = hit("/Users/me/Code/headlamp");
        let built = hit("/Users/me/Code/headlamp/src-tauri/target/release/headlamp");
        let ranked = rank(
            vec![built.clone(), recent.clone(), exact.clone()],
            &t("headlamp"),
            home,
            now,
            10,
        );
        assert_eq!(ranked[0].path, exact.path);
        assert_eq!(ranked[1].path, recent.path);
        assert_eq!(ranked[2].path, built.path);
    }

    #[test]
    fn recent_mode_orders_by_last_use() {
        let mut a = hit("/Users/me/a.txt");
        a.last_used = Some(10);
        let mut b = hit("/Users/me/b.txt");
        b.last_used = Some(20);
        let ranked = rank(vec![a, b], &[], Path::new("/Users/me"), 30, 1);
        assert_eq!(ranked.len(), 1);
        assert_eq!(ranked[0].name, "b.txt");
    }

    #[test]
    fn unicode_names_do_not_panic() {
        for n in [
            "Ünïcødé Fïlé.txt",
            "日本語のファイル.pdf",
            "ß.md",
            "İstanbul.jpg",
        ] {
            let _ = name_score(n, &t("fi"));
            let _ = name_score(n, &t("ist"));
        }
    }
}
