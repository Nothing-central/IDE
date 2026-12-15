//! Port of `@npmcli/redact/lib/index.js` plus `lib/matchers.js` and the parts of
//! `lib/utils.js` that `index.js` needs.
//!
//! Only what `lib/` imports is ported: the CLI uses `redact` and `redactLog`.
//! `lib/server.js` (deep redaction of registry request/response objects) and
//! `lib/deep-map.js` are used by registry servers, not by the npm CLI, and are
//! not ported. `error.js` is likewise server-side only.
//!
//! JS's `redact(value)` returns `value` unchanged for non-strings. Rust has no
//! such freedom at the type level, so the `&str` signature covers the only
//! cases the CLI produces; callers holding a `serde_json::Value` must check the
//! type themselves.

use regex::Regex;
use std::borrow::Cow;
use std::sync::OnceLock;
use url::Url;

/// `REPLACE = '***'` from index.js.
const REPLACE: &str = "***";

fn npm_secret_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    // /\b(npms?_)[a-zA-Z0-9]{36,48}\b/gi
    RE.get_or_init(|| Regex::new(r"(?i)\b(npms?_)[a-zA-Z0-9]{36,48}\b").expect("npm secret regex"))
}

fn uuid_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    // /\b[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}\b/gi
    RE.get_or_init(|| {
        Regex::new(r"(?i)\b[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}\b")
            .expect("uuid regex")
    })
}

/// JS `decodeURIComponent`, restricted to `%XX` escapes.
///
/// `decodeURIComponent` throws on malformed input; the JS matcher's call sits
/// inside `redactUrlPasswordMatcher`'s pattern builder, which is reached only
/// after `new URL()` succeeded, so the password is well-formed. A malformed
/// escape here simply yields the input unchanged rather than throwing.
fn percent_decode(input: &str) -> Option<String> {
    let bytes = input.as_bytes();
    let mut out: Vec<u8> = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' {
            if i + 2 >= bytes.len() {
                return None;
            }
            let hex = std::str::from_utf8(&bytes[i + 1..i + 3]).ok()?;
            let byte = u8::from_str_radix(hex, 16).ok()?;
            out.push(byte);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8(out).ok()
}

/// JS `escapeRegExp`: escapes `-[\]{}()*+?.,\\^$|#\s`.
///
/// The set differs from `regex::escape` only in that a few characters are
/// escaped that Rust's regex does not require; escaping more is harmless.
fn escape_reg_exp(text: &str) -> String {
    regex::escape(text)
}

/// `urlEncodeRegexGroup`: the encoded, decoded and raw forms of a value,
/// de-duplicated and alternation-joined.
fn url_encode_regex_group(value: &str) -> String {
    let mut forms: Vec<String> = Vec::new();
    let decoded = percent_decode(value).unwrap_or_else(|| value.to_string());
    // JS order is `[encoded, decoded, value]` before Set de-duplication; the
    // url crate hands us the encoded form as `value`, and the decoded form is
    // derived from it.
    for form in [value.to_string(), decoded] {
        if !forms.contains(&form) {
            forms.push(form);
        }
    }
    forms
        .iter()
        .map(|f| escape_reg_exp(f))
        .collect::<Vec<_>>()
        .join("|")
}

/// `(replacement || asterisk())` with `asterisk()`'s minimum of eight stars.
fn asterisk(length: usize) -> String {
    "*".repeat(length.max(8))
}

/// `redactUrlPasswordMatcher` applied to a single string value.
///
/// JS builds the pattern from the parsed URL and uses `String.prototype.replace`
/// with a string replacement of `$1<replacement>`, anchored at `^`. The regex
/// crate's `${1}` syntax is used for the same capture reference.
pub fn redact_url_password(value: &str, replacement: Option<&str>) -> String {
    let Ok(url) = Url::parse(value) else {
        return value.to_string();
    };
    // JS predicate: `({ url }) => url.password` — empty string is falsy.
    let Some(password) = url.password() else {
        return value.to_string();
    };
    if password.is_empty() {
        return value.to_string();
    }

    let protocol = format!("{}:", url.scheme());
    let username = url.username();

    // pattern = (^<protocol>//<username>:)<password-variants>
    let pattern = format!(
        "(^{}//{}:)({})",
        url_encode_regex_group(&protocol),
        url_encode_regex_group(username),
        url_encode_regex_group(password),
    );

    let replacement = replacement
        .map(str::to_string)
        .unwrap_or_else(|| asterisk(password.chars().count()));

    match Regex::new(&pattern) {
        Ok(re) => re
            .replace(value, format!("${{1}}{replacement}"))
            .into_owned(),
        Err(_) => value.to_string(),
    }
}

/// `redact(value)` from index.js.
pub fn redact(value: &str) -> String {
    if value.is_empty() {
        return value.to_string();
    }
    let with_url_password = redact_url_password(value, Some(REPLACE));
    let with_secret = npm_secret_re().replace_all(&with_url_password, format!("npm_{REPLACE}"));
    uuid_re().replace_all(&with_secret, REPLACE).into_owned()
}

/// `splitAndRedact`: split on `[\s=]`, redact each piece, keep the separators.
fn split_and_redact(s: &str) -> String {
    let mut result = String::with_capacity(s.len());
    let mut index = 0usize;
    let chars: Vec<char> = s.chars().collect();
    let mut i = 0usize;
    while i < chars.len() {
        let c = chars[i];
        if c.is_whitespace() || c == '=' {
            let piece: String = chars[index..i].iter().collect();
            result.push_str(&redact(&piece));
            result.push(c);
            index = i + 1;
        }
        i += 1;
    }
    let tail: String = chars[index..].iter().collect();
    result.push_str(&redact(&tail));
    result
}

/// `redactLog` for a single string.
///
/// JS also accepts an array and maps over it; in Rust a `&[String]` overload
/// would be a distinct signature, so callers map themselves. The CLI only ever
/// passes a single string at the call sites ported so far.
pub fn redact_log(arg: &str) -> String {
    split_and_redact(arg)
}

/// `redactLog` for an argument list (the JS array branch).
pub fn redact_log_args(args: &[String]) -> Vec<String> {
    args.iter().map(|a| split_and_redact(a)).collect()
}

/// Kept for parity with the JS module's exports; the CLI does not call it.
pub fn asterisk_public(length: usize) -> Cow<'static, str> {
    Cow::Owned(asterisk(length))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn npm_secret_is_replaced() {
        let secret = format!("npm_{}", "a".repeat(36));
        assert_eq!(redact(&secret), "npm_***".to_string());
    }

    #[test]
    fn uuid_is_replaced() {
        assert_eq!(
            redact("id 123e4567-e89b-12d3-a456-426614174000 here"),
            "id *** here"
        );
    }

    #[test]
    fn url_password_is_replaced() {
        assert_eq!(
            redact("https://user:sekret@example.com/path"),
            "https://user:***@example.com/path"
        );
    }

    #[test]
    fn splits_on_whitespace_and_equals() {
        assert_eq!(
            redact_log("--token=npm_aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"),
            "--token=npm_***"
        );
    }
}
