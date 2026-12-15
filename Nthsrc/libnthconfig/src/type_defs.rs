//! Port of `lib/type-defs.js` (which extends `nopt`'s `type-defs.js`).
//!
//! JS identifies a type by constructor identity (`type === Boolean`,
//! `type === typeDefs.path.type`, ...). Rust has no such constructor objects,
//! so the identity is the [`ConfigType`] enum and the validator is selected by
//! matching on it. `nopt.typeDefs = module.exports` (the global-kludge line at
//! the bottom of the JS file) has no Rust counterpart: validators are looked up
//! through [`validate`], the port of `nopt-lib`'s `validate()`.
//!
//! FLAG: `Stream` has no config definition and no Rust config value can hold a
//! stream; its validator always fails, exactly as a non-Stream value would.

use crate::umask;
use crate::value::{parse_date, Map, Value};
use std::path::{Path, PathBuf};

/// One entry of a definition's `type` list.
#[derive(Clone, Debug, PartialEq)]
pub enum ConfigType {
    /// JS `null`
    Null,
    String,
    Number,
    Boolean,
    Date,
    Array,
    /// `typeDefs.path.type`
    Path,
    /// `typeDefs.url.type`
    Url,
    /// `typeDefs.Umask.type`
    Umask,
    /// `typeDefs.semver.type`
    Semver,
    /// A literal string allowed value, e.g. `'restricted'`.
    Literal(String),
    /// A literal numeric allowed value, e.g. `1` (lockfile-version).
    LiteralNumber(f64),
    /// A literal boolean allowed value, e.g. `false` (`proxy`).
    LiteralBool(bool),
}

impl ConfigType {
    /// The text `describeType`/`typeDescription` use for this type when it has
    /// no explicit description. JS returns the constructor itself in that case;
    /// the Rust port returns its name. FLAG: for `String`/`Array` the JS
    /// `invalidHandler` ends up JSON-stringifying a function (`undefined`);
    /// this port prints the constructor name instead.
    pub fn name(&self) -> String {
        match self {
            ConfigType::Null => "null".to_string(),
            ConfigType::String => "String".to_string(),
            ConfigType::Number => "Number".to_string(),
            ConfigType::Boolean => "Boolean".to_string(),
            ConfigType::Date => "Date".to_string(),
            ConfigType::Array => "Array".to_string(),
            ConfigType::Path => "path".to_string(),
            ConfigType::Url => "url".to_string(),
            ConfigType::Umask => "Umask".to_string(),
            ConfigType::Semver => "semver".to_string(),
            ConfigType::Literal(s) => s.clone(),
            ConfigType::LiteralNumber(n) => crate::value::js_number(*n),
            ConfigType::LiteralBool(b) => b.to_string(),
        }
    }

    /// The `description` entry for this type, when the JS typeDefs has one.
    pub fn description(&self) -> Option<&'static str> {
        match self {
            ConfigType::Semver => Some("full valid SemVer string"),
            ConfigType::Umask => Some("octal number in range 0o000..0o777 (0..511)"),
            ConfigType::Url => Some("full url with \"http://\""),
            ConfigType::Path => Some("valid filesystem path"),
            ConfigType::Number => Some("numeric value"),
            ConfigType::Boolean => Some("boolean value (true or false)"),
            ConfigType::Date => Some("valid Date string"),
            _ => None,
        }
    }
}

/// `getLocalAddresses()` from `definitions.js`: every address of every network
/// interface, prefixed with `null`.
///
/// FLAG: `node:os.networkInterfaces()` is reimplemented with `getifaddrs(3)`
/// on unix. On non-unix targets there is no port and the list is just `[null]`.
pub fn local_addresses() -> Vec<Value> {
    let mut values = vec![Value::Null];
    #[cfg(unix)]
    {
        values.extend(unix_addresses().into_iter().map(Value::String));
    }
    values
}

#[cfg(unix)]
fn unix_addresses() -> Vec<String> {
    use std::ffi::CStr;
    use std::net::{Ipv4Addr, Ipv6Addr};

    let mut addresses = Vec::new();
    let mut head: *mut libc::ifaddrs = std::ptr::null_mut();
    // SAFETY: getifaddrs fills in a linked list; every pointer is checked
    // before being dereferenced and the list is freed exactly once below.
    unsafe {
        if libc::getifaddrs(&mut head) != 0 {
            return addresses;
        }
        let mut cursor = head;
        while !cursor.is_null() {
            let entry = &*cursor;
            if !entry.ifa_addr.is_null() {
                let family = (*entry.ifa_addr).sa_family as i32;
                if family == libc::AF_INET {
                    let addr = &*(entry.ifa_addr as *const libc::sockaddr_in);
                    let ip = Ipv4Addr::from(addr.sin_addr.s_addr.to_ne_bytes());
                    addresses.push(ip.to_string());
                } else if family == libc::AF_INET6 {
                    let addr = &*(entry.ifa_addr as *const libc::sockaddr_in6);
                    let ip = Ipv6Addr::from(addr.sin6_addr.s6_addr);
                    addresses.push(ip.to_string());
                }
            }
            if entry.ifa_name.is_null() {
                cursor = entry.ifa_next;
                continue;
            }
            // `ifa_name` is a NUL-terminated interface name; touch it so the
            // `CStr` import is used for the same field `networkInterfaces`
            // keys on (no address value depends on it).
            let _ = CStr::from_ptr(entry.ifa_name);
            cursor = entry.ifa_next;
        }
        libc::freeifaddrs(head);
    }
    addresses
}

/// `getLocalAddresses()` result used as the `local-address` type list.
pub fn local_address_types() -> Vec<ConfigType> {
    local_addresses()
        .into_iter()
        .map(|value| match value {
            Value::Null => ConfigType::Null,
            Value::String(s) => ConfigType::Literal(s),
            other => ConfigType::Literal(other.js_string()),
        })
        .collect()
}

fn home_dir() -> Option<PathBuf> {
    std::env::var_os("HOME").map(PathBuf::from)
}

/// `validateString`
fn validate_string(data: &mut Map, key: &str, value: &Value) -> bool {
    data.insert(key.to_string(), Value::String(value.js_string()));
    true
}

/// `validatePath` (`nopt`'s)
fn validate_path(data: &mut Map, key: &str, value: &Value, platform: &str) -> bool {
    if matches!(value, Value::Bool(true)) {
        return false;
    }
    if matches!(value, Value::Null) {
        return true;
    }
    let text = value.js_string();
    let home_pattern = if platform == "win32" {
        text.starts_with("~/") || text.starts_with("~\\")
    } else {
        text.starts_with("~/")
    };
    let resolved = match home_dir() {
        Some(home) if home_pattern => home.join(&text[2..]),
        _ => PathBuf::from(&text),
    };
    let resolved = absolutize(&resolved);
    data.insert(key.to_string(), Value::String(resolved.to_string_lossy().into_owned()));
    true
}

/// `path.resolve(value)` relative to the current directory.
pub fn absolutize(path: &Path) -> PathBuf {
    if path.is_absolute() {
        path.to_path_buf()
    } else {
        std::env::current_dir()
            .unwrap_or_else(|_| PathBuf::from("."))
            .join(path)
    }
}

/// `validateNumber`
fn validate_number(data: &mut Map, key: &str, value: &Value) -> bool {
    let text = value.js_string();
    match parse_js_number(&text) {
        Some(number) if !number.is_nan() => {
            data.insert(key.to_string(), Value::Number(number));
            true
        }
        _ => match value {
            Value::Number(n) if !n.is_nan() => {
                data.insert(key.to_string(), Value::Number(*n));
                true
            }
            _ => false,
        },
    }
}

fn parse_js_number(text: &str) -> Option<f64> {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return Some(0.0);
    }
    trimmed.parse::<f64>().ok()
}

/// `validateDate`
fn validate_date(data: &mut Map, key: &str, value: &Value) -> bool {
    let parsed = match value {
        Value::Date(ms) => Some(*ms),
        other => parse_date(&other.js_string()),
    };
    match parsed {
        Some(ms) => {
            data.insert(key.to_string(), Value::Date(ms));
            true
        }
        None => false,
    }
}

/// `validateBoolean`
fn validate_boolean(data: &mut Map, key: &str, value: &Value) -> bool {
    let result = match value {
        Value::String(text) => match parse_js_number(text) {
            Some(number) if !number.is_nan() && !text.trim().is_empty() => number != 0.0,
            _ => !(text == "null" || text == "false"),
        },
        other => other.truthy(),
    };
    data.insert(key.to_string(), Value::Bool(result));
    true
}

/// `validateUrl` (`URL.parse(...).href`).
///
/// FLAG: Node's legacy `url.parse` is lenient (it even accepts some relative
/// input); the `url` crate requires an absolute URL. Only absolute values are
/// accepted here and the stored value is the crate's normalized serialization.
fn validate_url(data: &mut Map, key: &str, value: &Value) -> bool {
    match url::Url::parse(&value.js_string()) {
        Ok(parsed) => {
            data.insert(key.to_string(), Value::String(parsed.as_str().to_string()));
            true
        }
        Err(_) => false,
    }
}

/// `validateStream` — see the module flag.
#[allow(dead_code)]
fn validate_stream(_data: &mut Map, _key: &str, _value: &Value) -> bool {
    false
}

/// Port of `nopt-lib`'s `validate(data, k, val, type, { typeDefs })`.
///
/// `type` can be an array (try each in order), the `Array` type (accept
/// anything), a literal value (`val === type`), or a type definition. A
/// literal check comes first, exactly as in the JS.
pub fn validate(data: &mut Map, key: &str, value: &Value, types: &[ConfigType]) -> bool {
    for config_type in types {
        if config_type == &ConfigType::Array {
            // handled by the caller's array logic; as a bare type it accepts
            // the value unchanged
            if types.len() == 1 {
                return true;
            }
            continue;
        }
        if validate_one(data, key, value, config_type) {
            return true;
        }
    }
    data.shift_remove(key);
    false
}

/// The `val === type` literal check plus one type definition.
fn validate_one(data: &mut Map, key: &str, value: &Value, config_type: &ConfigType) -> bool {
    // explicit literal values: `if (val === type) { data[k] = val; return true }`
    let literal_match = match config_type {
        ConfigType::Null => matches!(value, Value::Null),
        ConfigType::Literal(s) => matches!(value, Value::String(v) if v == s),
        ConfigType::LiteralNumber(n) => matches!(value, Value::Number(v) if v == n),
        ConfigType::LiteralBool(b) => matches!(value, Value::Bool(v) if v == b),
        _ => false,
    };
    if literal_match {
        data.insert(key.to_string(), value.clone());
        return true;
    }

    let platform = if cfg!(windows) { "win32" } else { "linux" };
    match config_type {
        ConfigType::String => validate_string(data, key, value),
        ConfigType::Number => validate_number(data, key, value),
        ConfigType::Boolean => validate_boolean(data, key, value),
        ConfigType::Date => validate_date(data, key, value),
        ConfigType::Path => validate_path(data, key, value, platform),
        ConfigType::Url => validate_url(data, key, value),
        ConfigType::Umask => umask::validate(data, key, value),
        ConfigType::Semver => {
            let valid = libnthsemver::valid(&value.js_string(), false);
            match valid {
                Some(version) => {
                    data.insert(key.to_string(), Value::String(version));
                    true
                }
                None => false,
            }
        }
        // `Stream` type is not in this enum; it is represented by a literal
        // that can never match. Kept explicit for completeness.
        ConfigType::Array => true,
        ConfigType::Null
        | ConfigType::Literal(_)
        | ConfigType::LiteralNumber(_)
        | ConfigType::LiteralBool(_) => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn booleans_follow_nopt() {
        let mut data = Map::new();
        assert!(validate_boolean(&mut data, "x", &Value::str("false")));
        assert_eq!(data.get("x"), Some(&Value::Bool(false)));
        assert!(validate_boolean(&mut data, "x", &Value::str("1")));
        assert_eq!(data.get("x"), Some(&Value::Bool(true)));
        assert!(validate_boolean(&mut data, "x", &Value::str("null")));
        assert_eq!(data.get("x"), Some(&Value::Bool(false)));
    }

    #[test]
    fn literal_types_match_by_value() {
        let mut data = Map::new();
        assert!(validate(
            &mut data,
            "lockfile-version",
            &Value::Number(2.0),
            &[ConfigType::Null, ConfigType::LiteralNumber(2.0)]
        ));
        assert_eq!(data.get("lockfile-version"), Some(&Value::Number(2.0)));
    }
}
