//! Offline gazetteer: ~70k places (GeoNames cities5000, CC BY 4.0) embedded in
//! the binary as `data/cities.tsv.gz`. Resolves "Houston TX", "Paris, France",
//! "Baton Rouge Louisiana", "St Louis", "Koln" without the network.
//!
//! File format (see scripts/build-gazetteer.py), tab separated, cities sorted by
//! population (largest first):
//!   `#country CC Name` / `#admin1 CC.code Name` / `name alts(|) CC admin1 lat lon pop`

use std::collections::HashMap;
use std::io::Read;

static DATA: &[u8] = include_bytes!("../../data/cities.tsv.gz");

#[derive(Debug, Clone)]
pub struct City {
    pub name: String,
    pub country: String,
    pub admin1: String,
    pub lat: f64,
    pub lon: f64,
}

pub struct Gazetteer {
    cities: Vec<City>,
    /// Folded name/alias → city indices (by population, largest first).
    by_name: HashMap<String, Vec<u32>>,
    /// "CC" → country name.
    countries: HashMap<String, String>,
    /// "CC.code" → admin1 (state/region) name.
    admin1: HashMap<String, String>,
}

/// Lowercase, strip diacritics and punctuation, collapse spaces, and use one
/// spelling for common abbreviations (saint → st, mount → mt, fort → ft).
pub fn fold(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars().flat_map(char::to_lowercase) {
        let mapped: &str = match c {
            'à' | 'á' | 'â' | 'ã' | 'ä' | 'å' | 'ā' | 'ă' | 'ą' => "a",
            'æ' => "ae",
            'ç' | 'ć' | 'č' | 'ĉ' => "c",
            'ď' | 'đ' | 'ð' => "d",
            'è' | 'é' | 'ê' | 'ë' | 'ē' | 'ė' | 'ę' | 'ě' => "e",
            'ğ' | 'ģ' => "g",
            'ì' | 'í' | 'î' | 'ï' | 'ī' | 'į' | 'ı' => "i",
            'ķ' => "k",
            'ł' | 'ľ' | 'ļ' | 'ĺ' => "l",
            'ñ' | 'ń' | 'ň' | 'ņ' => "n",
            'ò' | 'ó' | 'ô' | 'õ' | 'ö' | 'ø' | 'ō' | 'ő' => "o",
            'œ' => "oe",
            'ř' | 'ŕ' => "r",
            'ś' | 'š' | 'ş' | 'ș' => "s",
            'ß' => "ss",
            'ť' | 'ţ' | 'ț' => "t",
            'ù' | 'ú' | 'û' | 'ü' | 'ū' | 'ů' | 'ű' | 'ų' => "u",
            'ý' | 'ÿ' => "y",
            'ź' | 'ż' | 'ž' => "z",
            'þ' => "th",
            '.' | '\'' | '’' | '`' => "",
            ',' | '-' | '/' | '(' | ')' => " ",
            _ => {
                out.push(if c.is_whitespace() { ' ' } else { c });
                continue;
            }
        };
        out.push_str(mapped);
    }
    let words: Vec<&str> = out
        .split_whitespace()
        .map(|w| match w {
            "saint" => "st",
            "sainte" => "ste",
            "mount" => "mt",
            "fort" => "ft",
            other => other,
        })
        .collect();
    words.join(" ")
}

/// Extra names people use for countries.
const COUNTRY_ALIASES: &[(&str, &str)] = &[
    ("usa", "US"),
    ("united states of america", "US"),
    ("america", "US"),
    ("uk", "GB"),
    ("england", "GB"),
    ("scotland", "GB"),
    ("wales", "GB"),
    ("great britain", "GB"),
    ("britain", "GB"),
    ("holland", "NL"),
    ("uae", "AE"),
    ("south korea", "KR"),
    ("korea", "KR"),
    ("russia", "RU"),
    ("czechia", "CZ"),
];

impl Gazetteer {
    pub fn load() -> Result<Self, String> {
        let mut text = String::new();
        flate2::read::GzDecoder::new(DATA)
            .read_to_string(&mut text)
            .map_err(|e| format!("gazetteer unreadable: {e}"))?;
        Ok(Self::parse(&text))
    }

    pub fn parse(text: &str) -> Self {
        let mut g = Gazetteer {
            cities: Vec::with_capacity(72_000),
            by_name: HashMap::with_capacity(200_000),
            countries: HashMap::new(),
            admin1: HashMap::new(),
        };
        for line in text.lines() {
            let f: Vec<&str> = line.split('\t').collect();
            match f.first() {
                Some(&"#country") if f.len() >= 3 => {
                    g.countries.insert(f[1].into(), f[2].into());
                }
                Some(&"#admin1") if f.len() >= 3 => {
                    g.admin1.insert(f[1].into(), f[2].into());
                }
                _ if f.len() >= 7 => {
                    let (Ok(lat), Ok(lon)) = (f[4].parse(), f[5].parse()) else {
                        continue;
                    };
                    let idx = g.cities.len() as u32;
                    let mut keys = vec![fold(f[0])];
                    keys.extend(f[1].split('|').filter(|a| !a.is_empty()).map(fold));
                    // "New York City" is also "New York"; "City of London" is "London".
                    let extra: Vec<String> = keys
                        .iter()
                        .filter_map(|k| {
                            k.strip_suffix(" city")
                                .or_else(|| k.strip_prefix("city of "))
                                .map(str::to_owned)
                        })
                        .collect();
                    keys.extend(extra);
                    keys.sort();
                    keys.dedup();
                    for k in keys {
                        if !k.is_empty() {
                            g.by_name.entry(k).or_default().push(idx);
                        }
                    }
                    g.cities.push(City {
                        name: f[0].into(),
                        country: f[2].into(),
                        admin1: f[3].into(),
                        lat,
                        lon,
                    });
                }
                _ => {}
            }
        }
        g
    }

    pub fn len(&self) -> usize {
        self.cities.len()
    }

    /// Does `qualifier` ("tx", "texas", "us", "france", "texas usa") describe city `c`?
    fn qualifies(&self, c: &City, qualifier: &str) -> bool {
        let admin_name = self
            .admin1
            .get(&format!("{}.{}", c.country, c.admin1))
            .map(|s| fold(s))
            .unwrap_or_default();
        let country_name = self
            .countries
            .get(&c.country)
            .map(|s| fold(s))
            .unwrap_or_default();
        let cc = c.country.to_lowercase();
        let code = c.admin1.to_lowercase();
        let is_country = |q: &str| {
            q == cc
                || q == country_name
                || COUNTRY_ALIASES
                    .iter()
                    .any(|(alias, code)| *alias == q && *code == c.country)
        };
        // US/CA-style codes ("TX", "ON") are the real admin1 codes there; other
        // countries use numbers, so only match codes that contain a letter.
        let is_admin =
            |q: &str| q == admin_name || (q == code && code.chars().any(|ch| ch.is_alphabetic()));
        if is_admin(qualifier) || is_country(qualifier) {
            return true;
        }
        // "texas usa", "tx us", "ontario canada": admin then country.
        let words: Vec<&str> = qualifier.split(' ').collect();
        (1..words.len()).any(|i| {
            let (a, b) = (words[..i].join(" "), words[i..].join(" "));
            is_admin(&a) && is_country(&b)
        })
    }

    /// Best match for free text like "Houston TX" (most populous wins ties).
    pub fn find(&self, text: &str) -> Option<&City> {
        let q = fold(text);
        let words: Vec<&str> = q.split(' ').filter(|w| !w.is_empty()).collect();
        // Longest city name first: "new york ny" → "new york" + "ny".
        for k in (1..=words.len()).rev() {
            let name = words[..k].join(" ");
            let Some(cands) = self.by_name.get(&name) else {
                continue;
            };
            let qualifier = words[k..].join(" ");
            let hit = cands
                .iter()
                .map(|&i| &self.cities[i as usize])
                .find(|c| qualifier.is_empty() || self.qualifies(c, &qualifier));
            if hit.is_some() {
                return hit;
            }
        }
        None
    }

    /// "Houston, Texas, US"
    pub fn label(&self, c: &City) -> String {
        let mut parts = vec![c.name.clone()];
        if let Some(a) = self.admin1.get(&format!("{}.{}", c.country, c.admin1))
            && *a != c.name
        {
            parts.push(a.clone());
        }
        parts.push(match c.country.as_str() {
            "US" => "US".into(),
            "GB" => "UK".into(),
            cc => self.countries.get(cc).cloned().unwrap_or_else(|| cc.into()),
        });
        parts.join(", ")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::OnceLock;

    fn g() -> &'static Gazetteer {
        static G: OnceLock<Gazetteer> = OnceLock::new();
        G.get_or_init(|| Gazetteer::load().unwrap())
    }

    fn find(q: &str) -> String {
        let g = g();
        g.find(q).map(|c| g.label(c)).unwrap_or_else(|| "-".into())
    }

    #[test]
    fn loads() {
        assert!(g().len() > 60_000);
    }

    #[test]
    fn finds_places() {
        assert_eq!(find("Houston TX"), "Houston, Texas, US");
        assert_eq!(find("houston, texas"), "Houston, Texas, US");
        assert_eq!(find("Houston"), "Houston, Texas, US");
        assert_eq!(find("Baton Rouge LA"), "Baton Rouge, Louisiana, US");
        assert_eq!(find("Paris"), "Paris, Ile-de-France, France");
        assert_eq!(find("Paris TX"), "Paris, Texas, US");
        assert_eq!(find("Paris, Texas, USA"), "Paris, Texas, US");
        assert_eq!(find("New York NY"), "New York City, New York, US");
        assert_eq!(find("St. Louis MO"), "St. Louis, Missouri, US");
        assert_eq!(find("Saint Louis, Missouri"), "St. Louis, Missouri, US");
        assert_eq!(find("Koln"), "Köln, North Rhine-Westphalia, Germany");
        assert_eq!(
            find("Cologne Germany"),
            "Köln, North Rhine-Westphalia, Germany"
        );
        assert_eq!(find("London"), "London, England, UK");
        assert_eq!(find("London Ontario"), "London, Ontario, Canada");
        assert_eq!(find("Tokyo"), "Tokyo, Japan");
        assert_eq!(find("Nowhereville Zzz"), "-");
    }

    #[test]
    fn folding() {
        assert_eq!(fold("  São Paulo, BR "), "sao paulo br");
        assert_eq!(fold("Saint-Étienne"), "st etienne");
        assert_eq!(fold("St. Louis"), "st louis");
    }
}
