//! The value model shared by `Config`, `parse-field`, `ini` and the
//! definitions table.
//!
//! JS config values are `undefined`, `null`, boolean, number (including
//! `Infinity`/`NaN`), string, array, `Date`, or plain object. Rust needs an
//! explicit shape for the first and the last two, hence this enum. Everything
//! else mirrors JS exactly:
//!
//! * [`Value::Undefined`] is JS `undefined` (`void 0`); it is distinct from
//!   [`Value::Null`]. `hasOwnProperty` is modelled by map containment, so an
//!   absent key is the "undefined" answer for reads that distinguish it.
//! * [`Value::Date`] stores epoch milliseconds, as `Date#getTime()`.
//! * [`Value::Object`] is a plain object, used for `retry`/`search` flat
//!   options and nested ini sections.
//!
//! FLAG: JS has no `f64`/integer split; `Value::Number` is always `f64`, which
//! matches JS numeric semantics but prints `2` as `2` (see [`Value::js_string`]).

/// An insertion-ordered string-keyed map. `Map` is `Map<Value>`; other value
/// types (types, shorthands, env strings) use the generic form.
///
/// FLAG: `serde_json::Map`'s inherent methods only exist for
/// `Map<String, Value>`, so generic config maps use `IndexMap` directly. Both
/// preserve insertion order, so `Object.keys` order (definitions, version
/// docs) is unchanged.
pub type Map<V = Value> = indexmap::IndexMap<String, V>;

#[derive(Clone, Debug, PartialEq)]
pub enum Value {
    Undefined,
    Null,
    Bool(bool),
    Number(f64),
    String(String),
    List(Vec<Value>),
    /// A `Date`, in milliseconds since the Unix epoch.
    Date(f64),
    Object(Map),
}

impl Default for Value {
    fn default() -> Self {
        Value::Undefined
    }
}

impl Value {
    pub fn str(value: impl Into<String>) -> Value {
        Value::String(value.into())
    }

    pub fn list(items: impl IntoIterator<Item = Value>) -> Value {
        Value::List(items.into_iter().collect())
    }

    pub fn is_undefined(&self) -> bool {
        matches!(self, Value::Undefined)
    }

    pub fn is_null(&self) -> bool {
        matches!(self, Value::Null)
    }

    /// JS truthiness (`if (value)`).
    pub fn truthy(&self) -> bool {
        match self {
            Value::Undefined | Value::Null => false,
            Value::Bool(b) => *b,
            Value::Number(n) => *n != 0.0 && !n.is_nan(),
            Value::String(s) => !s.is_empty(),
            Value::List(_) | Value::Object(_) | Value::Date(_) => true,
        }
    }

    pub fn as_str(&self) -> Option<&str> {
        match self {
            Value::String(s) => Some(s),
            _ => None,
        }
    }

    pub fn as_bool(&self) -> Option<bool> {
        match self {
            Value::Bool(b) => Some(*b),
            _ => None,
        }
    }

    pub fn as_f64(&self) -> Option<f64> {
        match self {
            Value::Number(n) => Some(*n),
            _ => None,
        }
    }

    pub fn as_list(&self) -> Option<&[Value]> {
        match self {
            Value::List(items) => Some(items),
            _ => None,
        }
    }

    pub fn as_object(&self) -> Option<&Map> {
        match self {
            Value::Object(map) => Some(map),
            _ => None,
        }
    }

    /// `String(value)`.
    ///
    /// Arrays join with `,` (JS `Array#toString`, which recursively uses the
    /// same coercion and renders `null`/`undefined` as an empty string);
    /// objects render `[object Object]`; a `Date` renders as its ISO string
    /// (JS uses the locale string — FLAG: locale formatting is not ported, the
    /// ISO-8601 form is used instead and only `before` is ever a `Date` here).
    pub fn js_string(&self) -> String {
        match self {
            Value::Undefined => "undefined".to_string(),
            Value::Null => "null".to_string(),
            Value::Bool(b) => b.to_string(),
            Value::Number(n) => js_number(*n),
            Value::String(s) => s.clone(),
            Value::List(items) => items
                .iter()
                .map(|item| match item {
                    Value::Undefined | Value::Null => String::new(),
                    other => other.js_string(),
                })
                .collect::<Vec<_>>()
                .join(","),
            Value::Date(ms) => format_date(*ms),
            Value::Object(_) => "[object Object]".to_string(),
        }
    }

    /// `JSON.stringify(value)`-ish. Only used by `describeValue`, where
    /// non-strings are passed through `String()` instead.
    pub fn json_string(&self) -> String {
        match self {
            Value::String(s) => serde_json::to_string(s).unwrap_or_else(|_| "\"\"".to_string()),
            other => other.js_string(),
        }
    }
}

/// Number to string the way JS does it: integers without a decimal point,
/// `Infinity`/`NaN` spelled out.
pub fn js_number(n: f64) -> String {
    if n.is_nan() {
        "NaN".to_string()
    } else if n == f64::INFINITY {
        "Infinity".to_string()
    } else if n == f64::NEG_INFINITY {
        "-Infinity".to_string()
    } else if n.fract() == 0.0 && n.abs() < 1e21 {
        format!("{}", n as i64)
    } else {
        format!("{n}")
    }
}

/// `new Date(ms).toISOString()` (sub-millisecond precision dropped).
fn format_date(ms: f64) -> String {
    // Days-to-civil conversion (Howard Hinnant's algorithm), UTC only.
    let total_ms = ms as i64;
    let days = total_ms.div_euclid(86_400_000);
    let millis_of_day = total_ms.rem_euclid(86_400_000);
    let (year, month, day) = civil_from_days(days);
    let seconds = millis_of_day / 1000;
    let hour = seconds / 3600;
    let minute = (seconds % 3600) / 60;
    let second = seconds % 60;
    let milli = millis_of_day % 1000;
    format!("{year:04}-{month:02}-{day:02}T{hour:02}:{minute:02}:{second:02}.{milli:03}Z")
}

/// `new Date(string)` for the ISO-8601 / RFC-3339 subset npm configs use
/// (`--before=1999-12-31`, `--before=2020-01-02T03:04:05Z`).
///
/// FLAG: this is not a full port of V8's `Date.parse`. It accepts
/// `YYYY`, `YYYY-MM`, `YYYY-MM-DD`, optionally `T`/space + `HH:MM[:SS[.mmm]]`,
/// optionally `Z` or `±HH:MM`. Anything else returns `None`, which the caller
/// treats as an invalid date, matching `isNaN(Date.parse(...))`.
pub fn parse_date(input: &str) -> Option<f64> {
    let s = input.trim();
    let (date_part, time_part) = match s.find(['T', 't', ' ']) {
        Some(index) => (&s[..index], Some(s[index + 1..].trim())),
        None => (s, None),
    };
    let mut date_iter = date_part.split('-');
    let year: i32 = date_iter.next()?.parse().ok()?;
    if year < 0 || year > 9999 {
        return None;
    }
    let month: u32 = match date_iter.next() {
        Some(part) => part.parse().ok()?,
        None => 1,
    };
    let day: u32 = match date_iter.next() {
        Some(part) => part.parse().ok()?,
        None => 1,
    };
    if date_iter.next().is_some() || !(1..=12).contains(&month) || !(1..=31).contains(&day) {
        return None;
    }

    let (mut hour, mut minute, mut second, mut milli) = (0u32, 0u32, 0u32, 0u32);
    let mut offset_minutes = 0i64;
    if let Some(time) = time_part.filter(|t| !t.is_empty()) {
        let (clock, zone) = split_zone(time);
        let mut clock_iter = clock.split(':');
        hour = clock_iter.next()?.parse().ok()?;
        minute = clock_iter.next().unwrap_or("0").parse().ok()?;
        if let Some(sec) = clock_iter.next() {
            let (whole, fraction) = match sec.split_once('.') {
                Some((whole, fraction)) => (whole, Some(fraction)),
                None => (sec, None),
            };
            second = whole.parse().ok()?;
            if let Some(fraction) = fraction {
                let digits: String = fraction.chars().take(3).collect();
                let padded = format!("{digits:0<3}");
                milli = padded.parse().ok()?;
            }
        }
        if let Some(zone) = zone {
            match zone {
                "Z" | "z" => {}
                _ => {
                    let sign = if zone.starts_with('-') { -1 } else { 1 };
                    let body = &zone[1..];
                    let mut parts = body.split(':');
                    let hours: i64 = parts.next()?.parse().ok()?;
                    let minutes: i64 = parts.next().unwrap_or("0").parse().ok()?;
                    offset_minutes = sign * (hours * 60 + minutes);
                }
            }
        }
    }
    if hour > 23 || minute > 59 || second > 59 {
        return None;
    }

    let days = days_from_civil(year, month, day);
    let utc_ms = days * 86_400_000
        + (hour as i64) * 3_600_000
        + (minute as i64) * 60_000
        + (second as i64) * 1000
        + milli as i64
        - offset_minutes * 60_000;
    Some(utc_ms as f64)
}

fn split_zone(time: &str) -> (&str, Option<&str>) {
    if let Some(stripped) = time.strip_suffix(['Z', 'z']) {
        return (stripped, Some(&time[stripped.len()..]));
    }
    // ±HH:MM — only after the clock part
    if let Some(index) = time.rfind(['+', '-']) {
        if index > 0 {
            return (&time[..index], Some(&time[index..]));
        }
    }
    (time, None)
}

fn days_from_civil(year: i32, month: u32, day: u32) -> i64 {
    let y = if month <= 2 { year - 1 } else { year } as i64;
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400;
    let m = month as i64;
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + day as i64 - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

fn civil_from_days(days: i64) -> (i64, u32, u32) {
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = (if mp < 10 { mp + 3 } else { mp - 9 }) as u32;
    (if m <= 2 { y + 1 } else { y }, m, d)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn js_number_formatting() {
        assert_eq!(js_number(2.0), "2");
        assert_eq!(js_number(1.5), "1.5");
        assert_eq!(js_number(f64::INFINITY), "Infinity");
    }

    #[test]
    fn array_string_uses_js_coercion() {
        assert_eq!(
            Value::List(vec![Value::Number(1.0), Value::Null, Value::Bool(true)]).js_string(),
            "1,,true"
        );
    }

    #[test]
    fn parses_iso_dates() {
        assert_eq!(parse_date("1970-01-01T00:00:00Z"), Some(0.0));
        assert_eq!(parse_date("1970-01-02"), Some(86_400_000.0));
        assert!(parse_date("not a date").is_none());
    }
}
