//! Port of `lib/umask.js`.

use crate::value::{Map, Value};

/// The JS error messages are plain `Error`s; the Rust port returns the same
/// message text so callers that surface it read identically.
#[derive(Debug, Clone, PartialEq)]
pub struct UmaskError(pub String);

impl std::fmt::Display for UmaskError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for UmaskError {}

/// `parse(val)`.
///
/// JS receives either a string (from nopt/.npmrc) or an already-parsed number.
pub fn parse(value: &Value) -> Result<f64, UmaskError> {
    match value {
        Value::String(text) => {
            if is_octal(text) {
                let digits = text.trim_start_matches("0o").trim_start_matches('0');
                let digits = if digits.is_empty() { "0" } else { digits };
                u32::from_str_radix(digits, 8)
                    .map(|n| n as f64)
                    .map_err(|_| invalid(text))
            } else if is_decimal(text) {
                text.parse::<f64>().map_err(|_| invalid(text))
            } else {
                Err(invalid(text))
            }
        }
        Value::Number(number) => {
            let floored = number.floor();
            if !(0.0..=511.0).contains(&floored) {
                return Err(invalid(&crate::value::js_number(*number)));
            }
            Ok(floored)
        }
        other => Err(invalid(&other.js_string())),
    }
}

fn invalid(value: &str) -> UmaskError {
    UmaskError(format!("invalid umask value: {value}"))
}

/// `/^0o?[0-7]+$/` — note the leading `0` is required.
fn is_octal(text: &str) -> bool {
    let rest = if let Some(rest) = text.strip_prefix("0o") {
        rest
    } else if let Some(rest) = text.strip_prefix('0') {
        rest
    } else {
        return false;
    };
    !rest.is_empty() && rest.bytes().all(|b| (b'0'..=b'7').contains(&b))
}

/// `/^[1-9][0-9]*$/`
fn is_decimal(text: &str) -> bool {
    let mut bytes = text.bytes();
    match bytes.next() {
        Some(first) if (b'1'..=b'9').contains(&first) => bytes.all(|b| b.is_ascii_digit()),
        _ => false,
    }
}

/// `validate(data, k, val)`
pub fn validate(data: &mut Map, key: &str, value: &Value) -> bool {
    match parse(value) {
        Ok(parsed) => {
            data.insert(key.to_string(), Value::Number(parsed));
            true
        }
        Err(_) => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn octal_and_decimal_strings() {
        assert_eq!(parse(&Value::str("0o755")), Ok(493.0));
        assert_eq!(parse(&Value::str("0755")), Ok(493.0));
        assert_eq!(parse(&Value::str("755")), Ok(755.0));
        // "9" matches the decimal branch of the JS regex
        assert_eq!(parse(&Value::str("9")), Ok(9.0));
        assert!(parse(&Value::str("8.x")).is_err());
    }

    #[test]
    fn numbers_are_floored_and_range_checked() {
        assert_eq!(parse(&Value::Number(22.9)), Ok(22.0));
        assert!(parse(&Value::Number(512.0)).is_err());
        assert!(parse(&Value::Number(-1.0)).is_err());
    }
}
