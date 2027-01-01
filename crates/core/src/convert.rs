//! Instant unit and number-base conversions for Start search:
//! `100 km to mi`, `72 f to c`, `5'11" to cm`, `16 gb to mb`, `255 to hex`, `24 px to rem`.

use crate::calc;

#[derive(Clone, Debug, PartialEq)]
pub struct Conversion {
    /// Formatted result with target unit (e.g. `62.1371 mi`, `22.2222 °C`, `0xFF`).
    pub display: String,
    /// Clean value to copy to clipboard (e.g. `62.1371`, `0xFF`).
    pub copy: String,
    /// Human-readable input summary (e.g. `100 km → mi`).
    pub detail: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Dim {
    Length,
    Mass,
    Temp,
    Volume,
    Speed,
    Data,
    Rate,
    Time,
    Area,
    Css,
}

#[derive(Clone, Copy, Debug)]
struct Unit {
    dim: Dim,
    /// Factor to convert 1 of this unit into the dimension's base unit (ignored for Temp).
    factor: f64,
    label: &'static str,
}

/// Evaluate a unit or number-base conversion query. Returns `None` if the query isn't a conversion.
pub fn eval(src: &str, comma: bool) -> Option<Conversion> {
    let s = crate::quickadd::narrow(src);
    let q = s.trim();
    if q.len() < 4 || q.len() > 96 {
        return None;
    }
    let (lhs, rhs) = split_query(q)?;
    let (lhs, rhs) = (lhs.trim(), rhs.trim());
    if lhs.is_empty() || rhs.is_empty() {
        return None;
    }

    if let Some(base) = eval_base(lhs, rhs) {
        return Some(base);
    }

    let to = parse_unit(rhs)?;
    let (val, from_label, from_unit) = parse_amount(lhs, comma)?;
    if from_unit.dim != to.dim {
        return None;
    }
    let out = match from_unit.dim {
        Dim::Temp => convert_temp(val, from_unit.label, to.label)?,
        _ => val * from_unit.factor / to.factor,
    };
    if !out.is_finite() {
        return None;
    }
    let rounded = if (out - out.round()).abs() < 1e-9 && out.abs() < 1e12 { out.round() } else { (out * 10_000.0).round() / 10_000.0 };
    let num = calc::show(rounded, comma);
    let display = format!("{num} {}", to.label);
    let detail = format!("{from_label} → {}", to.label);
    Some(Conversion { display, copy: num, detail })
}

fn split_query(q: &str) -> Option<(&str, &str)> {
    for sep in [" -> ", " => ", " to ", " in ", " as ", " = "] {
        let low = q.to_ascii_lowercase();
        if let Some(at) = low.find(sep) {
            return Some((&q[..at], &q[at + sep.len()..]));
        }
    }
    for sep in ["->", "=>"] {
        if let Some((a, b)) = q.split_once(sep) {
            return Some((a, b));
        }
    }
    None
}

fn eval_base(lhs: &str, rhs: &str) -> Option<Conversion> {
    let target = match rhs.to_ascii_lowercase().as_str() {
        "hex" | "hexadecimal" | "base16" => "hex",
        "bin" | "binary" | "base2" => "bin",
        "oct" | "octal" | "base8" => "oct",
        "dec" | "decimal" | "base10" => "dec",
        _ => return None,
    };
    let clean: String = lhs.chars().filter(|c| *c != '_' && *c != ' ').collect();
    let low = clean.to_ascii_lowercase();
    let (n, from_name) = if let Some(h) = low.strip_prefix("0x") {
        (u128::from_str_radix(h, 16).ok()?, "hex")
    } else if let Some(b) = low.strip_prefix("0b") {
        (u128::from_str_radix(b, 2).ok()?, "bin")
    } else if let Some(o) = low.strip_prefix("0o") {
        (u128::from_str_radix(o, 8).ok()?, "oct")
    } else if let Some(h) = low.strip_suffix("hex") {
        (u128::from_str_radix(h.trim(), 16).ok()?, "hex")
    } else if let Some(b) = low.strip_suffix("bin") {
        (u128::from_str_radix(b.trim(), 2).ok()?, "bin")
    } else {
        (low.parse::<u128>().ok()?, "dec")
    };
    if from_name == target {
        return None;
    }
    let formatted = match target {
        "hex" => format!("0x{n:X}"),
        "bin" => format!("0b{n:b}"),
        "oct" => format!("0o{n:o}"),
        _ => n.to_string(),
    };
    Some(Conversion { display: formatted.clone(), copy: formatted, detail: format!("{lhs} → {target}") })
}

fn parse_amount(lhs: &str, comma: bool) -> Option<(f64, String, Unit)> {
    // Height shorthand: `5'11"`, `5'11`, `6' 2"` -> inches.
    if let Some((ft_s, rest)) = lhs.split_once('\'') {
        let in_s = rest.trim().trim_end_matches('"').trim();
        let ft: f64 = ft_s.trim().parse().ok()?;
        let inches: f64 = if in_s.is_empty() { 0.0 } else { in_s.parse().ok()? };
        if ft >= 0.0 && (0.0..12.0).contains(&inches) {
            let total_in = ft * 12.0 + inches;
            let unit = parse_unit("in")?;
            return Some((total_in, lhs.trim().to_string(), unit));
        }
    }

    // Split leading signed number from unit suffix (allowing optional space: `72f` or `72 f`).
    let bytes = lhs.as_bytes();
    let mut i = 0;
    if i < bytes.len() && matches!(bytes[i], b'+' | b'-') {
        i += 1;
    }
    let mut digits = false;
    while i < bytes.len() && (bytes[i].is_ascii_digit() || matches!(bytes[i], b'.' | b',' | b'_')) {
        if bytes[i].is_ascii_digit() {
            digits = true;
        }
        i += 1;
    }
    if !digits {
        return None;
    }
    let num_raw = lhs[..i].replace('_', "");
    let num_norm = if comma && num_raw.contains(',') && !num_raw.contains('.') { num_raw.replace(',', ".") } else { num_raw.replace(',', "") };
    let val: f64 = num_norm.parse().ok()?;
    let unit_str = lhs[i..].trim();
    let unit = parse_unit(unit_str)?;
    let label = format!("{} {}", calc::show(val, comma), unit.label);
    Some((val, label, unit))
}

fn convert_temp(v: f64, from: &str, to: &str) -> Option<f64> {
    let c = match from {
        "°C" => v,
        "°F" => (v - 32.0) * 5.0 / 9.0,
        "K" => v - 273.15,
        _ => return None,
    };
    Some(match to {
        "°C" => c,
        "°F" => c * 9.0 / 5.0 + 32.0,
        "K" => c + 273.15,
        _ => return None,
    })
}

fn parse_unit(raw: &str) -> Option<Unit> {
    let u = raw.trim().to_ascii_lowercase().replace('°', "");
    let u = u.as_str();
    let unit = |dim, factor, label| Some(Unit { dim, factor, label });
    match u {
        // Length (base: meter)
        "mm" | "millimeter" | "millimeters" | "millimetre" | "millimetres" => unit(Dim::Length, 0.001, "mm"),
        "cm" | "centimeter" | "centimeters" | "centimetre" | "centimetres" => unit(Dim::Length, 0.01, "cm"),
        "m" | "meter" | "meters" | "metre" | "metres" => unit(Dim::Length, 1.0, "m"),
        "km" | "kilometer" | "kilometers" | "kilometre" | "kilometres" => unit(Dim::Length, 1000.0, "km"),
        "in" | "inch" | "inches" | "\"" => unit(Dim::Length, 0.0254, "in"),
        "ft" | "foot" | "feet" => unit(Dim::Length, 0.3048, "ft"),
        "yd" | "yard" | "yards" => unit(Dim::Length, 0.9144, "yd"),
        "mi" | "mile" | "miles" => unit(Dim::Length, 1609.344, "mi"),
        "nmi" | "nm" => unit(Dim::Length, 1852.0, "nmi"),

        // Mass (base: kilogram)
        "mg" | "milligram" | "milligrams" => unit(Dim::Mass, 1e-6, "mg"),
        "g" | "gram" | "grams" => unit(Dim::Mass, 0.001, "g"),
        "kg" | "kilogram" | "kilograms" | "kilo" | "kilos" => unit(Dim::Mass, 1.0, "kg"),
        "oz" | "ounce" | "ounces" => unit(Dim::Mass, 0.028349523125, "oz"),
        "lb" | "lbs" | "pound" | "pounds" => unit(Dim::Mass, 0.45359237, "lb"),
        "st" | "stone" | "stones" => unit(Dim::Mass, 6.35029318, "st"),
        "t" | "tonne" | "tonnes" => unit(Dim::Mass, 1000.0, "t"),

        // Temperature
        "c" | "celsius" | "centigrade" => unit(Dim::Temp, 1.0, "°C"),
        "f" | "fahrenheit" => unit(Dim::Temp, 1.0, "°F"),
        "k" | "kelvin" => unit(Dim::Temp, 1.0, "K"),

        // Volume (base: liter)
        "ml" | "milliliter" | "milliliters" | "millilitre" | "millilitres" => unit(Dim::Volume, 0.001, "mL"),
        "cl" => unit(Dim::Volume, 0.01, "cL"),
        "l" | "liter" | "liters" | "litre" | "litres" => unit(Dim::Volume, 1.0, "L"),
        "tsp" | "teaspoon" | "teaspoons" => unit(Dim::Volume, 0.00492892159375, "tsp"),
        "tbsp" | "tablespoon" | "tablespoons" => unit(Dim::Volume, 0.01478676478125, "tbsp"),
        "floz" | "fl oz" | "fl. oz" => unit(Dim::Volume, 0.0295735295625, "fl oz"),
        "cup" | "cups" => unit(Dim::Volume, 0.2365882365, "cups"),
        "pt" | "pint" | "pints" => unit(Dim::Volume, 0.473176473, "pt"),
        "qt" | "quart" | "quarts" => unit(Dim::Volume, 0.946352946, "qt"),
        "gal" | "gallon" | "gallons" => unit(Dim::Volume, 3.785411784, "gal"),

        // Speed (base: m/s)
        "m/s" | "mps" => unit(Dim::Speed, 1.0, "m/s"),
        "km/h" | "kmh" | "kph" => unit(Dim::Speed, 1.0 / 3.6, "km/h"),
        "mph" => unit(Dim::Speed, 0.44704, "mph"),
        "kn" | "kt" | "knot" | "knots" => unit(Dim::Speed, 1852.0 / 3600.0, "kn"),

        // Data size (base: bytes)
        "b" | "byte" | "bytes" => unit(Dim::Data, 1.0, "B"),
        "kb" => unit(Dim::Data, 1_000.0, "KB"),
        "mb" => unit(Dim::Data, 1_000_000.0, "MB"),
        "gb" => unit(Dim::Data, 1_000_000_000.0, "GB"),
        "tb" => unit(Dim::Data, 1_000_000_000_000.0, "TB"),
        "pb" => unit(Dim::Data, 1_000_000_000_000_000.0, "PB"),
        "kib" => unit(Dim::Data, 1024.0, "KiB"),
        "mib" => unit(Dim::Data, 1024.0 * 1024.0, "MiB"),
        "gib" => unit(Dim::Data, 1024.0 * 1024.0 * 1024.0, "GiB"),
        "tib" => unit(Dim::Data, 1024.0 * 1024.0 * 1024.0 * 1024.0, "TiB"),

        // Data transfer rate (base: bits/s)
        "bps" => unit(Dim::Rate, 1.0, "bps"),
        "kbps" => unit(Dim::Rate, 1_000.0, "Kbps"),
        "mbps" => unit(Dim::Rate, 1_000_000.0, "Mbps"),
        "gbps" => unit(Dim::Rate, 1_000_000_000.0, "Gbps"),
        "kb/s" => unit(Dim::Rate, 8_000.0, "KB/s"),
        "mb/s" => unit(Dim::Rate, 8_000_000.0, "MB/s"),
        "gb/s" => unit(Dim::Rate, 8_000_000_000.0, "GB/s"),

        // Time (base: seconds)
        "ms" | "millisecond" | "milliseconds" => unit(Dim::Time, 0.001, "ms"),
        "s" | "sec" | "secs" | "second" | "seconds" => unit(Dim::Time, 1.0, "s"),
        "min" | "mins" | "minute" | "minutes" => unit(Dim::Time, 60.0, "min"),
        "h" | "hr" | "hrs" | "hour" | "hours" => unit(Dim::Time, 3600.0, "hr"),
        "d" | "day" | "days" => unit(Dim::Time, 86400.0, "days"),
        "wk" | "wks" | "week" | "weeks" => unit(Dim::Time, 604800.0, "weeks"),
        "yr" | "yrs" | "year" | "years" => unit(Dim::Time, 31557600.0, "years"),

        // Area (base: square meters)
        "mm2" | "sqmm" => unit(Dim::Area, 1e-6, "mm²"),
        "cm2" | "sqcm" => unit(Dim::Area, 1e-4, "cm²"),
        "m2" | "sqm" => unit(Dim::Area, 1.0, "m²"),
        "km2" | "sqkm" => unit(Dim::Area, 1e6, "km²"),
        "in2" | "sqin" => unit(Dim::Area, 0.00064516, "in²"),
        "ft2" | "sqft" => unit(Dim::Area, 0.09290304, "ft²"),
        "yd2" | "sqyd" => unit(Dim::Area, 0.83612736, "yd²"),
        "acre" | "acres" => unit(Dim::Area, 4046.8564224, "acres"),
        "ha" | "hectare" | "hectares" => unit(Dim::Area, 10000.0, "ha"),

        // CSS (base: px, 1 rem = 16 px)
        "px" => unit(Dim::Css, 1.0, "px"),
        "rem" => unit(Dim::Css, 16.0, "rem"),
        "em" => unit(Dim::Css, 16.0, "em"),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn converts_common_units_and_bases() {
        assert_eq!(eval("100 km to mi", false).unwrap().display, "62.1371 mi");
        assert_eq!(eval("72 f to c", false).unwrap().display, "22.2222 °C");
        assert_eq!(eval("-40c to f", false).unwrap().display, "-40 °F");
        assert_eq!(eval("0 c in k", false).unwrap().display, "273.15 K");
        assert_eq!(eval("5'11\" to cm", false).unwrap().display, "180.34 cm");
        assert_eq!(eval("180 lb -> kg", false).unwrap().display, "81.6466 kg");
        assert_eq!(eval("16 gb to mb", false).unwrap().display, "16000 MB");
        assert_eq!(eval("100 mbps to mb/s", false).unwrap().display, "12.5 MB/s");
        assert_eq!(eval("90 min to hr", false).unwrap().display, "1.5 hr");
        assert_eq!(eval("24 px to rem", false).unwrap().display, "1.5 rem");
        assert_eq!(eval("255 to hex", false).unwrap().display, "0xFF");
        assert_eq!(eval("0xff to dec", false).unwrap().display, "255");
        assert_eq!(eval("42 to bin", false).unwrap().display, "0b101010");
        assert_eq!(eval("100 km to kg", false), None);
        assert_eq!(eval("hello to world", false), None);
    }
}
