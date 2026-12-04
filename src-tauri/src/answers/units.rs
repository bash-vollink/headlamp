//! Unit conversion: "10 km to mi", "5 ft in cm", "72f to c", "3 cups in ml",
//! "(2+3) GB to MB". The amount may be any calculator expression.

use super::calc;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Dim {
    Length,
    Mass,
    Volume,
    Temperature,
    Time,
    Speed,
    Area,
    Data,
    Energy,
    Pressure,
}

/// (dimension, factor to the base unit, display symbol, aliases)
/// Base units: m, kg, L, (temperature special), s, m/s, m², byte, J, Pa.
const UNITS: &[(Dim, f64, &str, &[&str])] = &[
    // length
    (
        Dim::Length,
        1e-3,
        "mm",
        &[
            "mm",
            "millimeter",
            "millimeters",
            "millimetre",
            "millimetres",
        ],
    ),
    (
        Dim::Length,
        1e-2,
        "cm",
        &[
            "cm",
            "centimeter",
            "centimeters",
            "centimetre",
            "centimetres",
        ],
    ),
    (
        Dim::Length,
        1.0,
        "m",
        &["m", "meter", "meters", "metre", "metres"],
    ),
    (
        Dim::Length,
        1e3,
        "km",
        &[
            "km",
            "kilometer",
            "kilometers",
            "kilometre",
            "kilometres",
            "kms",
        ],
    ),
    (Dim::Length, 0.0254, "in", &["in", "inch", "inches", "\""]),
    (Dim::Length, 0.3048, "ft", &["ft", "foot", "feet", "'"]),
    (Dim::Length, 0.9144, "yd", &["yd", "yard", "yards"]),
    (Dim::Length, 1609.344, "mi", &["mi", "mile", "miles"]),
    (
        Dim::Length,
        1852.0,
        "nmi",
        &["nmi", "nautical mile", "nautical miles"],
    ),
    // mass
    (Dim::Mass, 1e-6, "mg", &["mg", "milligram", "milligrams"]),
    (Dim::Mass, 1e-3, "g", &["g", "gram", "grams", "gr"]),
    (
        Dim::Mass,
        1.0,
        "kg",
        &["kg", "kilogram", "kilograms", "kilo", "kilos"],
    ),
    (
        Dim::Mass,
        1e3,
        "t",
        &["t", "tonne", "tonnes", "metric ton", "metric tons"],
    ),
    (Dim::Mass, 0.028349523125, "oz", &["oz", "ounce", "ounces"]),
    (
        Dim::Mass,
        0.45359237,
        "lb",
        &["lb", "lbs", "pound", "pounds"],
    ),
    (Dim::Mass, 6.35029318, "st", &["st", "stone", "stones"]),
    (
        Dim::Mass,
        907.18474,
        "ton",
        &["ton", "tons", "short ton", "short tons"],
    ),
    // volume (US customary)
    (
        Dim::Volume,
        1e-3,
        "mL",
        &[
            "ml",
            "milliliter",
            "milliliters",
            "millilitre",
            "millilitres",
        ],
    ),
    (
        Dim::Volume,
        1e-2,
        "cL",
        &["cl", "centiliter", "centiliters"],
    ),
    (
        Dim::Volume,
        1.0,
        "L",
        &["l", "liter", "liters", "litre", "litres"],
    ),
    (
        Dim::Volume,
        0.00492892159375,
        "tsp",
        &["tsp", "teaspoon", "teaspoons"],
    ),
    (
        Dim::Volume,
        0.01478676478125,
        "tbsp",
        &["tbsp", "tablespoon", "tablespoons"],
    ),
    (
        Dim::Volume,
        0.0295735295625,
        "fl oz",
        &["fl oz", "floz", "fluid ounce", "fluid ounces"],
    ),
    (Dim::Volume, 0.2365882365, "cup", &["cup", "cups"]),
    (Dim::Volume, 0.473176473, "pt", &["pt", "pint", "pints"]),
    (Dim::Volume, 0.946352946, "qt", &["qt", "quart", "quarts"]),
    (
        Dim::Volume,
        3.785411784,
        "gal",
        &["gal", "gallon", "gallons"],
    ),
    (
        Dim::Volume,
        1e3,
        "m³",
        &["m3", "m³", "cubic meter", "cubic meters"],
    ),
    // temperature (factor unused)
    (
        Dim::Temperature,
        0.0,
        "°C",
        &["c", "°c", "celsius", "centigrade", "degc"],
    ),
    (
        Dim::Temperature,
        0.0,
        "°F",
        &["f", "°f", "fahrenheit", "degf"],
    ),
    (Dim::Temperature, 0.0, "K", &["k", "kelvin", "kelvins"]),
    // time
    (
        Dim::Time,
        1e-3,
        "ms",
        &["ms", "millisecond", "milliseconds"],
    ),
    (
        Dim::Time,
        1.0,
        "s",
        &["s", "sec", "secs", "second", "seconds"],
    ),
    (
        Dim::Time,
        60.0,
        "min",
        &["min", "mins", "minute", "minutes"],
    ),
    (Dim::Time, 3600.0, "h", &["h", "hr", "hrs", "hour", "hours"]),
    (Dim::Time, 86400.0, "days", &["d", "day", "days"]),
    (
        Dim::Time,
        604800.0,
        "weeks",
        &["wk", "wks", "week", "weeks"],
    ),
    (
        Dim::Time,
        31557600.0,
        "years",
        &["yr", "yrs", "year", "years"],
    ),
    // speed
    (Dim::Speed, 1.0, "m/s", &["m/s", "mps", "meters per second"]),
    (
        Dim::Speed,
        1.0 / 3.6,
        "km/h",
        &["km/h", "kmh", "kph", "kmph", "kilometers per hour"],
    ),
    (
        Dim::Speed,
        0.44704,
        "mph",
        &["mph", "mi/h", "miles per hour"],
    ),
    (
        Dim::Speed,
        0.514444444,
        "kn",
        &["kn", "kt", "knot", "knots"],
    ),
    (Dim::Speed, 0.3048, "ft/s", &["ft/s", "fps"]),
    // area
    (
        Dim::Area,
        1.0,
        "m²",
        &["m2", "m²", "sq m", "square meter", "square meters", "sqm"],
    ),
    (
        Dim::Area,
        1e6,
        "km²",
        &[
            "km2",
            "km²",
            "sq km",
            "square kilometer",
            "square kilometers",
        ],
    ),
    (
        Dim::Area,
        0.09290304,
        "ft²",
        &["ft2", "ft²", "sq ft", "sqft", "square foot", "square feet"],
    ),
    (Dim::Area, 4046.8564224, "acres", &["ac", "acre", "acres"]),
    (Dim::Area, 1e4, "ha", &["ha", "hectare", "hectares"]),
    (
        Dim::Area,
        2589988.110336,
        "mi²",
        &["mi2", "mi²", "sq mi", "square mile", "square miles"],
    ),
    // data (SI and binary)
    (Dim::Data, 0.125, "bit", &["bit", "bits"]),
    (Dim::Data, 1.0, "B", &["b", "byte", "bytes"]),
    (Dim::Data, 1e3, "KB", &["kb", "kilobyte", "kilobytes"]),
    (Dim::Data, 1e6, "MB", &["mb", "megabyte", "megabytes"]),
    (Dim::Data, 1e9, "GB", &["gb", "gigabyte", "gigabytes"]),
    (Dim::Data, 1e12, "TB", &["tb", "terabyte", "terabytes"]),
    (Dim::Data, 1024.0, "KiB", &["kib", "kibibyte", "kibibytes"]),
    (
        Dim::Data,
        1048576.0,
        "MiB",
        &["mib", "mebibyte", "mebibytes"],
    ),
    (
        Dim::Data,
        1073741824.0,
        "GiB",
        &["gib", "gibibyte", "gibibytes"],
    ),
    (
        Dim::Data,
        1099511627776.0,
        "TiB",
        &["tib", "tebibyte", "tebibytes"],
    ),
    // energy
    (Dim::Energy, 1.0, "J", &["j", "joule", "joules"]),
    (Dim::Energy, 1e3, "kJ", &["kj", "kilojoule", "kilojoules"]),
    (
        Dim::Energy,
        4184.0,
        "kcal",
        &["kcal", "calorie", "calories", "cal"],
    ),
    (
        Dim::Energy,
        3.6e6,
        "kWh",
        &["kwh", "kilowatt hour", "kilowatt hours"],
    ),
    (Dim::Energy, 1055.05585262, "BTU", &["btu", "btus"]),
    // pressure
    (Dim::Pressure, 1.0, "Pa", &["pa", "pascal", "pascals"]),
    (Dim::Pressure, 1e3, "kPa", &["kpa"]),
    (Dim::Pressure, 1e5, "bar", &["bar", "bars"]),
    (Dim::Pressure, 6894.757293168, "psi", &["psi"]),
    (Dim::Pressure, 101325.0, "atm", &["atm"]),
    (Dim::Pressure, 133.322387415, "mmHg", &["mmhg"]),
];

#[derive(Debug, Clone, Copy)]
struct Unit {
    dim: Dim,
    factor: f64,
    symbol: &'static str,
}

fn unit(text: &str) -> Option<Unit> {
    let t = text.trim().to_lowercase();
    let t = t
        .strip_prefix("degrees ")
        .or_else(|| t.strip_prefix("degree "))
        .unwrap_or(&t);
    UNITS
        .iter()
        .find(|(_, _, _, aliases)| aliases.contains(&t))
        .map(|(dim, factor, symbol, _)| Unit {
            dim: *dim,
            factor: *factor,
            symbol,
        })
}

fn to_celsius(v: f64, symbol: &str) -> f64 {
    match symbol {
        "°F" => (v - 32.0) * 5.0 / 9.0,
        "K" => v - 273.15,
        _ => v,
    }
}
fn from_celsius(c: f64, symbol: &str) -> f64 {
    match symbol {
        "°F" => c * 9.0 / 5.0 + 32.0,
        "K" => c + 273.15,
        _ => c,
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Conversion {
    pub value: f64,
    pub from_amount: f64,
    pub from: &'static str,
    pub to: &'static str,
}

/// Split "amount unit" ("10km", "5 ft", "(2+3) GB", "72°F") into its parts.
fn amount_and_unit(s: &str) -> Option<(f64, Unit)> {
    let s = s.trim();
    // Try split points from the left: the first one whose right side is a unit
    // and left side a number wins, so "10 fl oz" finds "fl oz".
    let idx: Vec<usize> = s.char_indices().map(|(i, _)| i).chain([s.len()]).collect();
    for &i in idx.iter().skip(1) {
        let (num, u) = s.split_at(i);
        let Some(u) = unit(u) else { continue };
        let num = num.trim();
        let amount = num
            .parse::<f64>()
            .ok()
            .or_else(|| calc::eval(num))
            .or_else(|| num.replace(',', "").parse().ok());
        if let Some(a) = amount {
            return Some((a, u));
        }
    }
    None
}

/// Parse and convert. None unless the whole query is a conversion.
pub fn convert(query: &str) -> Option<Conversion> {
    let q = query.trim();
    if !q.chars().next()?.is_ascii_digit() && !q.starts_with(['(', '.', '-']) {
        return None;
    }
    let lower = q.to_lowercase();
    for sep in [" to ", " in ", " as ", " into ", " = ", " -> ", " → "] {
        let mut from = 0;
        while let Some(pos) = lower[from..].find(sep) {
            let at = from + pos;
            let (left, right) = (&q[..at], &q[at + sep.len()..]);
            from = at + 1;
            let Some(to) = unit(right) else { continue };
            let Some((amount, src)) = amount_and_unit(left) else {
                continue;
            };
            if src.dim != to.dim {
                continue;
            }
            let value = if src.dim == Dim::Temperature {
                from_celsius(to_celsius(amount, src.symbol), to.symbol)
            } else {
                amount * src.factor / to.factor
            };
            return value.is_finite().then_some(Conversion {
                value,
                from_amount: amount,
                from: src.symbol,
                to: to.symbol,
            });
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn conv(q: &str) -> (f64, &'static str) {
        let c = convert(q).unwrap_or_else(|| panic!("{q:?} didn't convert"));
        (c.value, c.to)
    }

    fn near(q: &str, want: f64) {
        let (v, _) = conv(q);
        assert!(
            (v - want).abs() < want.abs() * 1e-6 + 1e-9,
            "{q:?} = {v}, want {want}"
        );
    }

    #[test]
    fn conversions() {
        near("10 km to mi", 6.21371192);
        near("10km in miles", 6.21371192);
        near("5 ft in cm", 152.4);
        near("12 in in cm", 30.48);
        near("72 f to c", 22.2222222);
        near("100°C to °F", 212.0);
        near("0 c to k", 273.15);
        near("3 cups in ml", 709.7647095);
        near("8 fl oz to ml", 236.588236);
        near("1 GiB to MB", 1073.741824);
        near("(2+3) GB to MB", 5000.0);
        near("60 mph to kph", 96.56064);
        near("2 hours to minutes", 120.0);
        near("1,500 lbs to kg", 680.388555);
        near("1 acre to sq ft", 43560.0);
        near("1 atm to psi", 14.6959488);
    }

    #[test]
    fn not_conversions() {
        for q in [
            "10 km to kg",
            "safari to go",
            "10 to 20",
            "km to mi",
            "1 + 2",
            "10 km",
        ] {
            assert!(convert(q).is_none(), "{q:?} should not convert");
        }
    }
}
