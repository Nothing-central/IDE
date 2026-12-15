//! Port of `lib/parse-field.js`.

use crate::env_replace::env_replace;
use crate::type_defs::{absolutize, ConfigType};
use crate::umask;
use crate::value::{Map, Value};
use std::path::Path;

/// The parts of `Config` that `parseField` reads (`platform`, `types`, `home`,
/// `env`). `Config::parse_field` builds this from itself.
pub struct ParseFieldOptions<'a> {
    pub platform: &'a str,
    pub types: &'a Map<Vec<ConfigType>>,
    pub home: Option<&'a str>,
    pub env: &'a Map<String>,
}

/// `parseField(f, key, opts, listElement = false)`
pub fn parse_field(
    field: &Value,
    key: &str,
    options: &ParseFieldOptions<'_>,
    list_element: bool,
) -> Value {
    if !matches!(field, Value::String(_) | Value::List(_)) {
        return field.clone();
    }

    let mut type_list: Vec<ConfigType> = options.types.get(key).cloned().unwrap_or_default();

    let is_path = type_list.contains(&ConfigType::Path);
    let is_bool = type_list.contains(&ConfigType::Boolean);
    let is_string = is_path || type_list.contains(&ConfigType::String);
    let is_umask = type_list.contains(&ConfigType::Umask);
    let is_number = type_list.contains(&ConfigType::Number);
    let is_list = !list_element && type_list.contains(&ConfigType::Array);
    let is_date = type_list.contains(&ConfigType::Date);
    // JS keeps the list around for the Date/lookup branches; `type_list` is
    // only read above, so silence the otherwise-unused mut warning while
    // preserving the single-to-array coercion the JS does.
    type_list.shrink_to_fit();

    if let Value::List(items) = field {
        if !is_list {
            return field.clone();
        }
        return Value::List(
            items
                .iter()
                .map(|item| parse_field(item, key, options, true))
                .collect(),
        );
    }

    // now we know it's a string
    let text = field.as_str().unwrap_or("").trim().to_string();

    // list types get put in the environment separated by double-newline
    if is_list {
        let parts: Vec<Value> = text
            .split("\n\n")
            .map(|part| Value::String(part.to_string()))
            .collect();
        return parse_field(&Value::List(parts), key, options, false);
    }

    // --foo is like --foo=true for boolean types
    if is_bool && !is_string && text.is_empty() {
        return Value::Bool(true);
    }

    // string types can be the string 'true', 'false', etc.
    if !is_string && !is_path && !is_number {
        match text.as_str() {
            "true" => return Value::Bool(true),
            "false" => return Value::Bool(false),
            "null" => return Value::Null,
            "undefined" => return Value::Undefined,
            _ => {}
        }
    }

    let text = env_replace(&text, &|name| options.env.get(name).cloned());

    if is_date {
        return match crate::value::parse_date(&text) {
            Some(ms) => Value::Date(ms),
            None => Value::String(text),
        };
    }

    let text = if is_path {
        let home_pattern = if options.platform == "win32" {
            text.starts_with("~/") || text.starts_with("~\\")
        } else {
            text.starts_with("~/")
        };
        match (home_pattern, options.home) {
            (true, Some(home)) => absolutize(&Path::new(home).join(&text[2..]))
                .to_string_lossy()
                .into_owned(),
            _ => absolutize(Path::new(&text)).to_string_lossy().into_owned(),
        }
    } else {
        text
    };

    if is_umask {
        return match umask::parse(&Value::String(text.clone())) {
            Ok(value) => Value::Number(value),
            // let it warn later when we validate
            Err(_) => Value::String(text),
        };
    }

    if is_number {
        if let Some(number) = js_number(&text) {
            if !number.is_nan() {
                return Value::Number(number);
            }
        }
    }

    Value::String(text)
}

/// `+f` after `!isNaN(f)`: accepts JS numeric strings (empty → 0, hex, and
/// decimal). FLAG: binary/octal literals (`0b`, `0o`) are not accepted; JS
/// accepts `0o` but `.npmrc` umask values are handled by the umask branch.
fn js_number(text: &str) -> Option<f64> {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return Some(0.0);
    }
    let lower = trimmed.to_lowercase();
    if let Some(hex) = lower.strip_prefix("0x") {
        return i64::from_str_radix(hex, 16).ok().map(|value| value as f64);
    }
    if lower == "infinity" || lower == "+infinity" {
        return Some(f64::INFINITY);
    }
    if lower == "-infinity" {
        return Some(f64::NEG_INFINITY);
    }
    trimmed.parse::<f64>().ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn options() -> (Map<Vec<ConfigType>>, Map<String>) {
        let mut types = Map::new();
        types.insert("bool".to_string(), vec![ConfigType::Boolean]);
        types.insert("num".to_string(), vec![ConfigType::Number]);
        types.insert("path".to_string(), vec![ConfigType::Path]);
        types.insert(
            "list".to_string(),
            vec![ConfigType::String, ConfigType::Array],
        );
        (types, Map::new())
    }

    #[test]
    fn coerces_booleans_numbers_and_paths() {
        let (types, env) = options();
        let opts = ParseFieldOptions {
            platform: "linux",
            types: &types,
            home: Some("/home/user"),
            env: &env,
        };
        assert_eq!(parse_field(&Value::str("true"), "bool", &opts, false), Value::Bool(true));
        assert_eq!(parse_field(&Value::str("42"), "num", &opts, false), Value::Number(42.0));
        assert_eq!(
            parse_field(&Value::str("~/x"), "path", &opts, false),
            Value::str("/home/user/x")
        );
    }

    #[test]
    fn list_types_split_on_double_newline() {
        let (types, env) = options();
        let opts = ParseFieldOptions {
            platform: "linux",
            types: &types,
            home: None,
            env: &env,
        };
        assert_eq!(
            parse_field(&Value::str("a\n\nb"), "list", &opts, false),
            Value::List(vec![Value::str("a"), Value::str("b")])
        );
    }
}
