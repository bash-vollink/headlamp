//! The search core: fuzzy-matches provider catalogs with nucleo, merges dynamic
//! provider results, applies the frecency boost and returns ranked rows.

use crate::frecency::{self, Frecency};
use crate::providers::{Item, Registry, global_id};
use nucleo_matcher::pattern::{CaseMatching, Normalization, Pattern};
use nucleo_matcher::{Config, Matcher, Utf32Str};
use parking_lot::Mutex;
use serde::Serialize;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ResultRow {
    /// Global id: `"<provider>:<item id>"`. Send back to `activate`.
    pub id: String,
    pub title: String,
    pub subtitle: Option<String>,
    pub icon: Option<String>,
    pub kind: &'static str,
    /// Char indices into `title` that matched the query (for highlighting).
    pub highlights: Vec<u32>,
    pub score: u32,
    /// Global hotkey bound to this item (filled in by `commands::search`).
    pub hotkey: Option<String>,
    /// Script Commands: inputs and inline output (filled in by `commands::search`).
    #[serde(flatten)]
    pub extra: Option<crate::scripts::RowExtra>,
}

pub struct SearchEngine {
    matcher: Mutex<Matcher>,
}

/// `Item::kind` of rows that always go at the bottom of the results.
pub const FALLBACK: &str = "Fallback";

/// Keyword matches rank slightly below an equally good title match.
const KEYWORD_PENALTY: u32 = 8;

struct Candidate {
    id: String,
    item: Item,
    score: u32,
    title_matched: bool,
}

impl SearchEngine {
    pub fn new() -> Self {
        Self {
            matcher: Mutex::new(Matcher::new(Config::DEFAULT)),
        }
    }

    pub fn search(
        &self,
        registry: &Registry,
        frecency: &Frecency,
        query: &str,
        limit: usize,
    ) -> Vec<ResultRow> {
        let query = query.trim();
        let now = frecency::now();
        let mut matcher = self.matcher.lock();
        let mut cands: Vec<Candidate> = Vec::new();

        if query.is_empty() {
            // Empty state: most-used items first, then alphabetical.
            for p in registry.iter() {
                let Some(cat) = p.catalog() else { continue };
                for item in cat.iter() {
                    let id = global_id(p.id(), &item.id);
                    let score = frecency.boost(&id, now);
                    cands.push(Candidate {
                        id,
                        item: item.clone(),
                        score,
                        title_matched: false,
                    });
                }
            }
            sort(&mut cands);
            cands.truncate(limit);
            return cands.into_iter().map(|c| row(c, Vec::new())).collect();
        }

        let pattern = Pattern::parse(query, CaseMatching::Ignore, Normalization::Smart);
        let mut buf = Vec::new();
        let mut fallbacks: Vec<Candidate> = Vec::new();
        for p in registry.iter() {
            if let Some(cat) = p.catalog() {
                for item in cat.iter() {
                    let title_score =
                        pattern.score(Utf32Str::new(&item.title, &mut buf), &mut matcher);
                    let kw_score = item
                        .keywords
                        .iter()
                        .filter_map(|k| pattern.score(Utf32Str::new(k, &mut buf), &mut matcher))
                        .max()
                        .map(|s| s.saturating_sub(KEYWORD_PENALTY));
                    let (best, title_matched) = match (title_score, kw_score) {
                        (Some(t), Some(k)) if k > t => (k, false),
                        (Some(t), _) => (t, true),
                        (None, Some(k)) => (k, false),
                        (None, None) => continue,
                    };
                    let id = global_id(p.id(), &item.id);
                    let score = best + frecency.boost(&id, now);
                    cands.push(Candidate {
                        id,
                        item: item.clone(),
                        score,
                        title_matched,
                    });
                }
            }
            for (item, s) in p.query(query) {
                let id = global_id(p.id(), &item.id);
                if item.kind == FALLBACK {
                    fallbacks.push(Candidate {
                        id,
                        item,
                        score: 0,
                        title_matched: false,
                    });
                    continue;
                }
                let score = s + frecency.boost(&id, now);
                cands.push(Candidate {
                    id,
                    item,
                    score,
                    title_matched: false,
                });
            }
        }

        sort(&mut cands);
        cands.truncate(limit.saturating_sub(fallbacks.len()).max(1));
        // Fallback rows ("Ask AI: …") always come last, in provider order.
        cands.extend(fallbacks);
        let mut indices = Vec::new();
        cands
            .into_iter()
            .map(|c| {
                indices.clear();
                if c.title_matched {
                    pattern.indices(
                        Utf32Str::new(&c.item.title, &mut buf),
                        &mut matcher,
                        &mut indices,
                    );
                    indices.sort_unstable();
                    indices.dedup();
                }
                row(c, indices.clone())
            })
            .collect()
    }
}

fn sort(cands: &mut [Candidate]) {
    cands.sort_by(|a, b| {
        b.score
            .cmp(&a.score)
            .then_with(|| a.item.title.len().cmp(&b.item.title.len()))
            .then_with(|| {
                a.item
                    .title
                    .to_lowercase()
                    .cmp(&b.item.title.to_lowercase())
            })
    });
}

fn row(c: Candidate, highlights: Vec<u32>) -> ResultRow {
    ResultRow {
        id: c.id,
        title: c.item.title,
        subtitle: c.item.subtitle,
        icon: c.item.icon,
        kind: c.item.kind,
        highlights,
        score: c.score,
        hotkey: None,
        extra: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::providers::{Outcome, Provider, ProviderResult};
    use std::sync::Arc;

    struct Fixed(Arc<Vec<Item>>);
    impl Provider for Fixed {
        fn id(&self) -> &'static str {
            "t"
        }
        fn catalog(&self) -> Option<Arc<Vec<Item>>> {
            Some(self.0.clone())
        }
        fn activate(&self, _: &tauri::AppHandle, _: &str) -> ProviderResult<Outcome> {
            Ok(Outcome::Hide)
        }
    }

    fn item(title: &str, kw: &[&str]) -> Item {
        Item {
            id: title.into(),
            title: title.into(),
            subtitle: None,
            keywords: kw.iter().map(|s| s.to_string()).collect(),
            icon: None,
            kind: "Application",
        }
    }

    fn setup() -> (Registry, Frecency) {
        let items = vec![
            item("Safari", &[]),
            item("System Settings", &["System Preferences"]),
            item("Slack", &[]),
            item("Visual Studio Code", &["Code"]),
            item("Terminal", &[]),
            item("TextEdit", &[]),
        ];
        let reg = Registry::new(vec![Arc::new(Fixed(Arc::new(items)))]);
        let fr = Frecency::in_memory();
        (reg, fr)
    }

    struct Fallback;
    impl Provider for Fallback {
        fn id(&self) -> &'static str {
            "f"
        }
        fn query(&self, q: &str) -> Vec<(Item, u32)> {
            let mut it = item(&format!("Ask AI: {q}"), &[]);
            it.kind = FALLBACK;
            // A high score must not lift a fallback above real matches.
            vec![(it, 999)]
        }
        fn activate(&self, _: &tauri::AppHandle, _: &str) -> ProviderResult<Outcome> {
            Ok(Outcome::KeepOpen)
        }
    }

    #[test]
    fn fallbacks_go_last_and_survive_the_limit() {
        let items: Vec<Item> = (0..20).map(|i| item(&format!("Sample {i}"), &[])).collect();
        let reg = Registry::new(vec![
            Arc::new(Fallback) as Arc<dyn Provider>,
            Arc::new(Fixed(Arc::new(items))),
        ]);
        let fr = Frecency::in_memory();
        let r = SearchEngine::new().search(&reg, &fr, "sam", 5);
        assert_eq!(r.len(), 5);
        assert_eq!(r[4].title, "Ask AI: sam");
        assert!(r[..4].iter().all(|x| x.title.starts_with("Sample")));
        // No query: no fallback.
        assert!(
            SearchEngine::new()
                .search(&reg, &fr, "", 5)
                .iter()
                .all(|x| x.kind != FALLBACK)
        );
    }

    #[test]
    fn prefix_beats_scattered() {
        let (reg, fr) = setup();
        let r = SearchEngine::new().search(&reg, &fr, "saf", 10);
        assert_eq!(r[0].title, "Safari");
        assert_eq!(r[0].highlights, vec![0, 1, 2]);
    }

    #[test]
    fn initials_and_keywords_match() {
        let (reg, fr) = setup();
        let e = SearchEngine::new();
        assert_eq!(
            e.search(&reg, &fr, "vsc", 10)[0].title,
            "Visual Studio Code"
        );
        assert_eq!(
            e.search(&reg, &fr, "prefer", 10)[0].title,
            "System Settings"
        );
    }

    #[test]
    fn frecency_breaks_ties() {
        let (reg, mut fr) = setup();
        let e = SearchEngine::new();
        let first = e.search(&reg, &fr, "te", 10)[0].title.clone();
        let other = if first == "Terminal" {
            "TextEdit"
        } else {
            "Terminal"
        };
        for _ in 0..5 {
            fr.record(&global_id("t", other));
        }
        assert_eq!(e.search(&reg, &fr, "te", 10)[0].title, other);
    }
}
