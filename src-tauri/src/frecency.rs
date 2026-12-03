//! Launch history used to boost ranking. Stored as JSON in the app data dir
//! (`frecency.json`), keyed by global item id (`"apps:/Applications/Safari.app"`).

use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

/// Upper bound on the boost added to a fuzzy score. nucleo scores a good
/// 3-letter prefix match around 70–90, so this nudges ties and near-ties toward
/// frequently used items without letting a poor match beat a strong one.
const MAX_BOOST: f64 = 48.0;
/// Recency half-life: the time-dependent half of the boost halves every week.
const HALF_LIFE_DAYS: f64 = 7.0;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Entry {
    pub count: u32,
    /// Unix seconds.
    pub last_used: u64,
}

pub struct Frecency {
    /// `None` keeps history in memory only (tests).
    path: Option<PathBuf>,
    entries: HashMap<String, Entry>,
}

impl Frecency {
    pub fn load(path: PathBuf) -> Self {
        let entries = std::fs::read_to_string(&path)
            .ok()
            .and_then(|t| serde_json::from_str(&t).ok())
            .unwrap_or_default();
        Self {
            path: Some(path),
            entries,
        }
    }

    pub fn in_memory() -> Self {
        Self {
            path: None,
            entries: HashMap::new(),
        }
    }

    pub fn record(&mut self, id: &str) {
        let e = self.entries.entry(id.to_owned()).or_default();
        e.count = e.count.saturating_add(1);
        e.last_used = now();
        self.save();
    }

    /// Ranking boost for `id`, in nucleo score units (0..=MAX_BOOST).
    pub fn boost(&self, id: &str, now: u64) -> u32 {
        let Some(e) = self.entries.get(id) else {
            return 0;
        };
        let freq = 12.0 * (1.0 + e.count as f64).ln();
        let age_days = now.saturating_sub(e.last_used) as f64 / 86_400.0;
        let recency = 0.5 + 0.5 * 0.5f64.powf(age_days / HALF_LIFE_DAYS);
        (freq * recency).min(MAX_BOOST).round() as u32
    }

    fn save(&self) {
        let Some(path) = &self.path else { return };
        let Ok(text) = serde_json::to_string(&self.entries) else {
            return;
        };
        if let Some(dir) = path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        // Write-then-rename so a crash never leaves a truncated file.
        let tmp = path.with_extension("json.tmp");
        if std::fs::write(&tmp, text).is_ok() {
            let _ = std::fs::rename(&tmp, path);
        }
    }
}

pub fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn boost_grows_with_use_and_is_capped() {
        let mut f = Frecency::in_memory();
        let t = now();
        assert_eq!(f.boost("a", t), 0);
        f.entries.insert(
            "a".into(),
            Entry {
                count: 1,
                last_used: t,
            },
        );
        let one = f.boost("a", t);
        f.entries.insert(
            "a".into(),
            Entry {
                count: 10,
                last_used: t,
            },
        );
        let ten = f.boost("a", t);
        f.entries.insert(
            "a".into(),
            Entry {
                count: 10_000,
                last_used: t,
            },
        );
        assert!(one > 0 && ten > one);
        assert_eq!(f.boost("a", t), MAX_BOOST as u32);
        // A month without use roughly halves the boost.
        f.entries.insert(
            "a".into(),
            Entry {
                count: 10,
                last_used: t,
            },
        );
        let later = f.boost("a", t + 30 * 86_400);
        assert!(later < ten && later * 2 >= ten - 2);
    }
}
