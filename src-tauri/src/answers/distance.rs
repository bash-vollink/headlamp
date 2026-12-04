//! "Houston TX to Baton Rouge LA distance": find both places in the offline
//! gazetteer (`gazetteer.rs`, ~70k cities) and compute the great-circle
//! distance on-device. No network by default.
//!
//! Optional, both off by default (config `answers.online_fallback` / `driving`):
//! places missing from the gazetteer are looked up with a Photon-compatible
//! geocoder (photon.komoot.io: free, no key), and driving distance comes from an
//! OSRM-compatible router (routing.openstreetmap.de). Those run on one worker
//! thread, debounced and cached, and never block a keystroke: the worker emits
//! `search:refresh` when a result lands.

use parking_lot::Mutex;
use serde_json::Value;
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError, Sender};
use std::sync::{Arc, OnceLock};

use super::gazetteer::Gazetteer;
use std::time::{Duration, Instant};
use tauri::{AppHandle, Emitter};

const DEBOUNCE: Duration = Duration::from_millis(450);
/// A failed lookup is retried after this long (network may be back).
const ERROR_TTL: Duration = Duration::from_secs(20);
const EARTH_RADIUS_M: f64 = 6_371_008.8;

/// A parsed distance question.
#[derive(Debug, Clone, PartialEq)]
pub struct Question {
    pub from: String,
    pub to: String,
    /// Unit the query asked for ("mi"/"km"), if any.
    pub unit: Option<&'static str>,
}

fn strip_prefix_ci<'a>(s: &'a str, prefix: &str) -> Option<&'a str> {
    (s.len() >= prefix.len()
        && s.is_char_boundary(prefix.len())
        && s[..prefix.len()].eq_ignore_ascii_case(prefix))
    .then(|| &s[prefix.len()..])
}

fn strip_suffix_ci<'a>(s: &'a str, suffix: &str) -> Option<&'a str> {
    let at = s.len().checked_sub(suffix.len())?;
    (s.is_char_boundary(at) && s[at..].eq_ignore_ascii_case(suffix)).then(|| &s[..at])
}

/// Split at the last " <word> " (case-insensitive): "A to B" → ("A", "B").
fn split_ci<'a>(s: &'a str, word: &str) -> Option<(&'a str, &'a str)> {
    let lower = s.to_lowercase();
    let pat = format!(" {word} ");
    // Lowercasing can change byte lengths for some scripts; only trust it when it didn't.
    if lower.len() != s.len() {
        return None;
    }
    let at = lower.find(&pat)?;
    let (a, b) = (s[..at].trim(), s[at + pat.len()..].trim());
    (!a.is_empty() && !b.is_empty()).then_some((a, b))
}

/// Recognize a distance question. Forms:
/// "distance [from] A to B", "distance between A and B", "how far [is] [it]
/// [from] A to B", "how far is A from B", "A to B distance|miles|mi|km".
/// A leading "driving" is accepted everywhere.
pub fn parse(query: &str) -> Option<Question> {
    let mut q = query.trim().trim_end_matches('?').trim();
    if let Some(r) = strip_prefix_ci(q, "driving ") {
        q = r.trim();
    }
    let mut unit = None;
    let pair = if let Some(r) = strip_prefix_ci(q, "distance between ") {
        split_ci(r, "and")
    } else if let Some(r) = strip_prefix_ci(q, "distance ") {
        let r = strip_prefix_ci(r, "from ").unwrap_or(r);
        split_ci(r, "to")
    } else if let Some(r) = strip_prefix_ci(q, "how far ") {
        let r = strip_prefix_ci(r, "is it ").unwrap_or(r);
        let r = strip_prefix_ci(r, "is ").unwrap_or(r);
        match strip_prefix_ci(r, "from ") {
            Some(r) => split_ci(r, "to"),
            None => split_ci(r, "to").or_else(|| split_ci(r, "from")),
        }
    } else {
        let suffixes: &[(&str, Option<&'static str>)] = &[
            (" driving distance", None),
            (" distance", None),
            (" in miles", Some("mi")),
            (" miles", Some("mi")),
            (" mi", Some("mi")),
            (" in km", Some("km")),
            (" km", Some("km")),
            (" kilometers", Some("km")),
            (" kilometres", Some("km")),
        ];
        let mut found = None;
        for (suf, u) in suffixes {
            if let Some(r) = strip_suffix_ci(q, suf) {
                unit = *u;
                let r = strip_prefix_ci(r, "from ").unwrap_or(r);
                found = split_ci(r, "to");
                break;
            }
        }
        found
    }?;
    let (a, b) = pair;
    // "10 km to mi" is a unit conversion, not two places.
    if a.chars().next()?.is_ascii_digit() && a.split_whitespace().count() <= 2 {
        return None;
    }
    if b.len() < 2 || a.len() < 2 {
        return None;
    }
    Some(Question {
        from: a.to_owned(),
        to: b.to_owned(),
        unit,
    })
}

#[derive(Debug, Clone)]
pub struct Place {
    pub name: String,
    pub lat: f64,
    pub lon: f64,
}

#[derive(Debug, Clone)]
pub struct Found {
    pub from: Place,
    pub to: Place,
    pub straight_m: f64,
    /// (meters, seconds) by car, if the router answered.
    pub driving: Option<(f64, f64)>,
}

#[derive(Debug, Clone)]
pub enum Lookup {
    Pending,
    Done(Result<Found, String>),
}

pub fn haversine_m(a: (f64, f64), b: (f64, f64)) -> f64 {
    let (lat1, lon1) = (a.0.to_radians(), a.1.to_radians());
    let (lat2, lon2) = (b.0.to_radians(), b.1.to_radians());
    let h = ((lat2 - lat1) / 2.0).sin().powi(2)
        + lat1.cos() * lat2.cos() * ((lon2 - lon1) / 2.0).sin().powi(2);
    2.0 * EARTH_RADIUS_M * h.sqrt().asin()
}

pub struct Distance {
    geocoder: String,
    router: String,
    /// Loaded on a background thread at start (decompressing takes ~50 ms).
    gaz: OnceLock<Gazetteer>,
    online: AtomicBool,
    driving: AtomicBool,
    /// Answers by question key, with when they were stored (errors expire).
    cache: Mutex<HashMap<String, (Instant, Lookup)>>,
    places: Mutex<HashMap<String, Option<Place>>>,
    tx: Mutex<Option<Sender<(String, Question)>>>,
    app: OnceLock<AppHandle>,
}

pub fn key(q: &Question) -> String {
    format!("{}|{}", q.from.to_lowercase(), q.to.to_lowercase())
}

impl Distance {
    pub fn new(geocoder: String, router: String) -> Arc<Self> {
        Arc::new(Self {
            geocoder,
            router,
            gaz: OnceLock::new(),
            online: AtomicBool::new(false),
            driving: AtomicBool::new(false),
            cache: Mutex::new(HashMap::new()),
            places: Mutex::new(HashMap::new()),
            tx: Mutex::new(None),
            app: OnceLock::new(),
        })
    }

    /// Online fallback for unknown places / driving distance (settings change these live).
    pub fn set_online(&self, online: bool, driving: bool) {
        self.online.store(online, Ordering::Relaxed);
        self.driving
            .store(driving && !self.router.trim().is_empty(), Ordering::Relaxed);
        self.cache.lock().clear();
    }

    pub fn start(self: &Arc<Self>, app: &AppHandle) {
        let _ = self.app.set(app.clone());
        {
            let me = self.clone();
            std::thread::spawn(move || {
                let t = Instant::now();
                match Gazetteer::load() {
                    Ok(g) => {
                        log::info!(
                            "answers: {} places loaded in {} ms",
                            g.len(),
                            t.elapsed().as_millis()
                        );
                        let _ = me.gaz.set(g);
                    }
                    Err(e) => log::error!("answers: {e}"),
                }
                if let Some(app) = me.app.get() {
                    let _ = app.emit_to(crate::panel::LABEL, "search:refresh", ());
                }
            });
        }
        let (tx, rx) = mpsc::channel::<(String, Question)>();
        *self.tx.lock() = Some(tx);
        let me = self.clone();
        std::thread::Builder::new()
            .name("answers-distance".into())
            .spawn(move || {
                while let Ok(mut job) = rx.recv() {
                    // Debounce: keep taking newer questions until typing pauses.
                    loop {
                        match rx.recv_timeout(DEBOUNCE) {
                            Ok(newer) => {
                                me.drop_pending(&job.0);
                                job = newer;
                            }
                            Err(RecvTimeoutError::Timeout) => break,
                            Err(RecvTimeoutError::Disconnected) => return,
                        }
                    }
                    let (k, q) = job;
                    let result = me.lookup(&q);
                    if let Err(e) = &result {
                        log::info!("answers: distance lookup failed: {e}");
                    }
                    me.cache
                        .lock()
                        .insert(k, (Instant::now(), Lookup::Done(result)));
                    if let Some(app) = me.app.get() {
                        let _ = app.emit_to(crate::panel::LABEL, "search:refresh", ());
                    }
                }
            })
            .expect("spawn distance worker");
    }

    fn drop_pending(&self, k: &str) {
        let mut c = self.cache.lock();
        if matches!(c.get(k), Some((_, Lookup::Pending))) {
            c.remove(k);
        }
    }

    #[cfg(test)]
    pub fn load_now(&self) {
        let _ = self.gaz.set(Gazetteer::load().unwrap());
    }

    fn offline(&self, text: &str) -> Option<Place> {
        let g = self.gaz.get()?;
        g.find(text).map(|c| Place {
            name: g.label(c),
            lat: c.lat,
            lon: c.lon,
        })
    }

    /// The answer for a question: computed on the spot when both places are in
    /// the gazetteer, else from the cache/worker (online options only).
    pub fn get(&self, q: &Question) -> Lookup {
        if self.gaz.get().is_none() {
            return Lookup::Pending;
        }
        let online = self.online.load(Ordering::Relaxed);
        let driving = self.driving.load(Ordering::Relaxed);
        let (from, to) = (self.offline(&q.from), self.offline(&q.to));
        if !driving {
            match (from, to) {
                (Some(from), Some(to)) => {
                    let straight_m = haversine_m((from.lat, from.lon), (to.lat, to.lon));
                    return Lookup::Done(Ok(Found {
                        from,
                        to,
                        straight_m,
                        driving: None,
                    }));
                }
                (None, _) if !online => return Lookup::Done(Err(not_found(&q.from))),
                (_, None) if !online => return Lookup::Done(Err(not_found(&q.to))),
                _ => {}
            }
        }
        let k = key(q);
        let mut c = self.cache.lock();
        match c.get(&k) {
            Some((at, Lookup::Done(Err(_)))) if at.elapsed() > ERROR_TTL => {}
            Some((_, l)) => return l.clone(),
            None => {}
        }
        let Some(tx) = self.tx.lock().clone() else {
            return Lookup::Done(Err("distance lookups aren't running".into()));
        };
        c.insert(k.clone(), (Instant::now(), Lookup::Pending));
        let _ = tx.send((k, q.clone()));
        Lookup::Pending
    }

    fn lookup(&self, q: &Question) -> Result<Found, String> {
        let from = self.place(&q.from)?.ok_or_else(|| not_found(&q.from))?;
        let to = self.place(&q.to)?.ok_or_else(|| not_found(&q.to))?;
        let straight_m = haversine_m((from.lat, from.lon), (to.lat, to.lon));
        let driving = if !self.driving.load(Ordering::Relaxed) {
            None
        } else {
            match self.route(&from, &to) {
                Ok(d) => d,
                Err(e) => {
                    log::info!("answers: routing failed: {e}");
                    None
                }
            }
        };
        Ok(Found {
            from,
            to,
            straight_m,
            driving,
        })
    }

    fn place(&self, text: &str) -> Result<Option<Place>, String> {
        if let Some(p) = self.offline(text) {
            return Ok(Some(p));
        }
        if !self.online.load(Ordering::Relaxed) {
            return Ok(None);
        }
        let k = text.trim().to_lowercase();
        if let Some(p) = self.places.lock().get(&k) {
            return Ok(p.clone());
        }
        let mut resp = agent()
            .get(&self.geocoder)
            .query("q", text.trim())
            .query("limit", "1")
            .query("lang", "en")
            .call()
            .map_err(net_error)?;
        if !resp.status().is_success() {
            return Err(format!("geocoder answered HTTP {}", resp.status().as_u16()));
        }
        let body: Value = resp
            .body_mut()
            .read_json()
            .map_err(|_| "geocoder sent an unreadable answer".to_string())?;
        let p = parse_photon(&body);
        self.places.lock().insert(k, p.clone());
        Ok(p)
    }

    fn route(&self, a: &Place, b: &Place) -> Result<Option<(f64, f64)>, String> {
        let url = format!(
            "{}/route/v1/driving/{:.6},{:.6};{:.6},{:.6}?overview=false",
            self.router.trim().trim_end_matches('/'),
            a.lon,
            a.lat,
            b.lon,
            b.lat
        );
        let mut resp = agent().get(&url).call().map_err(net_error)?;
        let body: Value = resp
            .body_mut()
            .read_json()
            .map_err(|_| "router sent an unreadable answer".to_string())?;
        if body["code"] != "Ok" {
            // NoRoute (e.g. across an ocean) is a normal answer, not an error.
            return Ok(None);
        }
        let r = &body["routes"][0];
        Ok(r["distance"].as_f64().zip(r["duration"].as_f64()))
    }
}

fn not_found(place: &str) -> String {
    format!("Couldn't find \u{201c}{place}\u{201d}")
}

pub fn parse_photon(body: &Value) -> Option<Place> {
    let f = body["features"].get(0)?;
    let c = f["geometry"]["coordinates"].as_array()?;
    let (lon, lat) = (c.first()?.as_f64()?, c.get(1)?.as_f64()?);
    let p = &f["properties"];
    let mut parts: Vec<&str> = Vec::new();
    for k in ["name", "state", "country"] {
        if let Some(s) = p[k].as_str()
            && !parts.contains(&s)
        {
            parts.push(s);
        }
    }
    // "Houston, Texas" reads better than "Houston, Texas, United States".
    if parts.len() == 3 && p["countrycode"].as_str() == Some("US") {
        parts.pop();
    }
    Some(Place {
        name: if parts.is_empty() {
            "?".into()
        } else {
            parts.join(", ")
        },
        lat,
        lon,
    })
}

fn agent() -> ureq::Agent {
    ureq::Agent::config_builder()
        .http_status_as_error(false)
        .timeout_global(Some(Duration::from_secs(8)))
        .user_agent(concat!("Headlamp-launcher/", env!("CARGO_PKG_VERSION")))
        .build()
        .into()
}

fn net_error(e: ureq::Error) -> String {
    match e {
        ureq::Error::Timeout(_) => "timed out".into(),
        ureq::Error::HostNotFound => "no network (host not found)".into(),
        ureq::Error::ConnectionFailed => "connection failed".into(),
        other => other.to_string(),
    }
}

/// "4 h 58 min"
pub fn duration_text(secs: f64) -> String {
    let mins = (secs / 60.0).round() as u64;
    match (mins / 60, mins % 60) {
        (0, m) => format!("{m} min"),
        (h, 0) => format!("{h} h"),
        (h, m) => format!("{h} h {m} min"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn q(from: &str, to: &str, unit: Option<&'static str>) -> Option<Question> {
        Some(Question {
            from: from.into(),
            to: to.into(),
            unit,
        })
    }

    #[test]
    fn parses_questions() {
        assert_eq!(
            parse("Houston TX to Baton Rouge LA distance"),
            q("Houston TX", "Baton Rouge LA", None)
        );
        assert_eq!(
            parse("distance from Paris to Berlin"),
            q("Paris", "Berlin", None)
        );
        assert_eq!(
            parse("Distance Paris to Berlin"),
            q("Paris", "Berlin", None)
        );
        assert_eq!(
            parse("distance between Austin, TX and Dallas, TX"),
            q("Austin, TX", "Dallas, TX", None)
        );
        assert_eq!(
            parse("how far is it from Austin to Dallas?"),
            q("Austin", "Dallas", None)
        );
        assert_eq!(
            parse("how far is Dallas from Houston"),
            q("Dallas", "Houston", None)
        );
        assert_eq!(
            parse("driving distance Austin to Dallas"),
            q("Austin", "Dallas", None)
        );
        assert_eq!(
            parse("Austin to Dallas miles"),
            q("Austin", "Dallas", Some("mi"))
        );
        assert_eq!(parse("Paris to Lyon km"), q("Paris", "Lyon", Some("km")));
    }

    #[test]
    fn ignores_other_queries() {
        for s in [
            "safari",
            "distance",
            "10 km to mi",
            "Austin to Dallas",
            "distance to",
            "5 mi to km distance",
        ] {
            assert_eq!(parse(s), None, "{s:?}");
        }
    }

    #[test]
    fn great_circle() {
        // Houston → Baton Rouge is about 253 statute miles as the crow flies.
        let m = haversine_m((29.7589382, -95.3676974), (30.4494155, -91.1869659));
        let mi = m / 1609.344;
        assert!((mi - 253.0).abs() < 3.0, "{mi}");
    }

    #[test]
    fn photon_names() {
        let body = json!({"features": [{"geometry": {"coordinates": [-95.36, 29.75]},
            "properties": {"name": "Houston", "state": "Texas", "country": "United States", "countrycode": "US"}}]});
        let p = parse_photon(&body).unwrap();
        assert_eq!(p.name, "Houston, Texas");
        assert_eq!((p.lat, p.lon), (29.75, -95.36));
        assert!(parse_photon(&json!({"features": []})).is_none());
        assert_eq!(duration_text(17905.5), "4 h 58 min");
    }
}

#[cfg(test)]
mod live {
    /// Hits photon.komoot.io and routing.openstreetmap.de; run by hand with
    /// `cargo test live_lookup -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn live_lookup() {
        let cfg = crate::config::AnswersConfig::default();
        let d = super::Distance::new(cfg.geocoder_url, cfg.routing_url);
        d.set_online(true, true);
        let q = super::parse("Houston TX to Baton Rouge LA distance").unwrap();
        let f = d.lookup(&q).expect("lookup");
        println!(
            "{} → {}: straight {:.0} m, driving {:?}",
            f.from.name, f.to.name, f.straight_m, f.driving
        );
        assert!(f.driving.is_some());
    }
}
