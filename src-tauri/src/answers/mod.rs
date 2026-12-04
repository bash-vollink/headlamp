//! Inline answers in the main search, no command needed: math ("2^10 + 5%"),
//! unit conversions ("10 km to mi") and distances between places ("Houston TX
//! to Baton Rouge LA distance", computed offline). Answers sort above
//! everything else; Enter copies the answer and closes the panel.

pub mod calc;
pub mod distance;
pub mod gazetteer;
pub mod units;

use crate::config::AnswersConfig;
use crate::providers::{Item, Outcome, Provider, ProviderResult};
use distance::{Distance, Lookup};
use parking_lot::RwLock;
use std::sync::Arc;
use tauri::AppHandle;

/// Above any fuzzy match plus frecency.
const ANSWER_SCORE: u32 = 100_000;

pub struct AnswersProvider {
    cfg: RwLock<AnswersConfig>,
    distance: Arc<Distance>,
}

impl AnswersProvider {
    pub fn new(cfg: AnswersConfig) -> Arc<Self> {
        let distance = Distance::new(cfg.geocoder_url.clone(), cfg.routing_url.clone());
        distance.set_online(cfg.online_fallback, cfg.driving);
        Arc::new(Self {
            cfg: RwLock::new(cfg),
            distance,
        })
    }

    /// Apply changed settings (unit, online options) without a restart.
    pub fn update(&self, cfg: AnswersConfig) {
        self.distance.set_online(cfg.online_fallback, cfg.driving);
        *self.cfg.write() = cfg;
    }

    fn row(id: String, title: String, subtitle: String, icon: &str, kind: &'static str) -> Item {
        Item {
            id,
            title,
            subtitle: Some(subtitle),
            keywords: Vec::new(),
            icon: Some(format!("text:{icon}")),
            kind,
        }
    }

    fn distance_row(&self, q: &distance::Question) -> Item {
        let unit = q.unit.unwrap_or(if self.cfg.read().distance_unit == "km" {
            "km"
        } else {
            "mi"
        });
        let fmt = |m: f64| {
            let v = if unit == "km" {
                m / 1000.0
            } else {
                m / 1609.344
            };
            // One decimal below 1,000 ("254.0 mi"), whole numbers above.
            if v >= 1000.0 {
                format!("{} {unit}", calc::pretty(v.round()))
            } else {
                format!("{v:.1} {unit}")
            }
        };
        match self.distance.get(q) {
            Lookup::Pending => Self::row(
                "pending".into(),
                format!("Distance from {} to {}", q.from, q.to),
                "Finding places…".into(),
                "🗺️",
                "Distance",
            ),
            Lookup::Done(Err(e)) => {
                Self::row("pending".into(), e, "Distance".into(), "🗺️", "Distance")
            }
            Lookup::Done(Ok(f)) => {
                let straight = fmt(f.straight_m);
                let route = format!("{} → {}", f.from.name, f.to.name);
                match f.driving {
                    Some((m, secs)) => {
                        let d = fmt(m);
                        Self::row(
                            format!("copy:{d}"),
                            format!("{d} by car · {}", distance::duration_text(secs)),
                            format!("{route} · {straight} straight line"),
                            "🚗",
                            "Distance",
                        )
                    }
                    None => Self::row(
                        format!("copy:{straight}"),
                        straight,
                        format!("{route} · straight line"),
                        "📍",
                        "Distance",
                    ),
                }
            }
        }
    }
}

impl Provider for AnswersProvider {
    fn id(&self) -> &'static str {
        "answer"
    }

    fn start(&self, app: &AppHandle) {
        let cfg = self.cfg.read().clone();
        if cfg.enabled && cfg.distance {
            self.distance.start(app);
        }
    }

    fn query(&self, query: &str) -> Vec<(Item, u32)> {
        let (enabled, distance_on) = {
            let c = self.cfg.read();
            (c.enabled, c.distance)
        };
        if !enabled || query.len() > 200 {
            return Vec::new();
        }
        let q = query.trim();
        if let Some(c) = units::convert(q) {
            let text = format!("{} {}", calc::pretty_n(c.value, 6), c.to);
            let copy = format!("{} {}", calc::plain_n(c.value, 6), c.to);
            let item = Self::row(
                format!("copy:{copy}"),
                text,
                format!("{} {} =", calc::pretty_n(c.from_amount, 12), c.from),
                "📏",
                "Conversion",
            );
            return vec![(item, ANSWER_SCORE)];
        }
        if let Some(v) = calc::eval(q) {
            let item = Self::row(
                format!("copy:{}", calc::plain(v)),
                calc::pretty(v),
                format!("{} =", q.trim_end_matches('=').trim()),
                "🧮",
                "Calculator",
            );
            return vec![(item, ANSWER_SCORE)];
        }
        if distance_on && let Some(dq) = distance::parse(q) {
            return vec![(self.distance_row(&dq), ANSWER_SCORE)];
        }
        Vec::new()
    }

    fn record_frecency(&self, _item_id: &str) -> bool {
        false
    }

    fn activate(&self, _app: &AppHandle, item_id: &str) -> ProviderResult<Outcome> {
        match item_id.strip_prefix("copy:") {
            Some(text) => {
                crate::platform::clipboard::copy(text, false);
                Ok(Outcome::Hide)
            }
            None => Ok(Outcome::KeepOpen),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn first(q: &str) -> Option<Item> {
        let p = AnswersProvider::new(AnswersConfig {
            distance: false,
            ..Default::default()
        });
        p.query(q).into_iter().next().map(|(i, _)| i)
    }

    #[test]
    fn rows() {
        let r = first("6*7").unwrap();
        assert_eq!(
            (r.title.as_str(), r.id.as_str(), r.kind),
            ("42", "copy:42", "Calculator")
        );
        let r = first("10 km to mi").unwrap();
        assert_eq!(r.title, "6.21371 mi");
        assert_eq!(r.id, "copy:6.21371 mi");
        assert!(first("safari").is_none());
        assert!(
            first("Houston TX to Baton Rouge LA distance").is_none(),
            "distance disabled"
        );
    }

    #[test]
    fn offline_distance() {
        let p = AnswersProvider::new(AnswersConfig::default());
        p.distance.load_now();
        let ask = |q: &str| p.query(q).into_iter().next().map(|(i, _)| i).unwrap();
        let t = std::time::Instant::now();
        let r = ask("Houston TX to Baton Rouge LA distance");
        assert!(
            t.elapsed().as_millis() < 20,
            "offline answer must be instant"
        );
        assert_eq!(r.title, "254.0 mi");
        assert_eq!(r.id, "copy:254.0 mi");
        assert_eq!(
            r.subtitle.as_deref(),
            Some("Houston, Texas, US → Baton Rouge, Louisiana, US · straight line")
        );
        assert_eq!(ask("Paris to Berlin km").title, "878.4 km");
        assert_eq!(
            ask("distance from Qwxzzy to Paris").title,
            "Couldn\u{2019}t find \u{201c}Qwxzzy\u{201d}".replace('\u{2019}', "'")
        );
        p.update(AnswersConfig {
            distance_unit: "km".into(),
            ..Default::default()
        });
        assert_eq!(
            ask("Houston TX to Baton Rouge LA distance").title,
            "408.7 km"
        );
    }
}
