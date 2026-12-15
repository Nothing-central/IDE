//! libnthfetch — errors.rs
//! Port of npm-registry-fetch `lib/errors.js`.
//!
//! JS has one base class (`HttpErrorBase`) and four subclasses. Here the
//! subclasses are one struct plus an `HttpErrorKind`, because they differ only
//! in `name`, `message` and (for OTP) `code`.
//!
//! FLAG (`headers`): JS stores `res.headers.raw()` when available, i.e. an
//! object of lowercased header name -> array of values. `ResMeta` carries the
//! same shape as a `Vec`, because `http::HeaderMap` hides repeated names.
//!
//! FLAG (`pkgid`): JS falls back to `packageName(res.url)` and then
//! `decodeURIComponent(...)`, which yields the string "undefined" for a URL
//! with no path segment. Reproduced.
//!
//! FLAG (`body`): JS may hold a Buffer or a parsed object. Here the body is
//! always the parsed JSON when the response body parsed, else a JSON string of
//! the raw bytes.

use std::fmt;

/// The response fields the error subclasses read.
#[derive(Debug, Clone)]
pub struct ResMeta {
    pub status: u16,
    pub status_text: String,
    pub url: String,
    /// Lowercased name -> values, like `Headers.raw()`.
    pub headers: Vec<(String, Vec<String>)>,
}

impl ResMeta {
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case(name))
            .and_then(|(_, v)| v.first())
            .map(String::as_str)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HttpErrorKind {
    General,
    AuthOtp,
    AuthIpAddress,
    AuthUnknown,
}

/// `HttpErrorBase` + subclasses.
#[derive(Debug, Clone)]
pub struct HttpError {
    pub kind: HttpErrorKind,
    /// JS `this.name = this.constructor.name`
    pub name: &'static str,
    pub headers: Vec<(String, Vec<String>)>,
    pub status_code: u16,
    /// JS `this.code`; `E<status>`, overridden to `EOTP` for AuthOTP.
    pub code: String,
    pub method: String,
    pub uri: String,
    /// JS `body` — parsed JSON when parsing succeeded, else the raw text.
    pub body: serde_json::Value,
    pub pkgid: Option<String>,
    pub message: String,
}

/// JS `packageName(href)`.
fn package_name(href: &str) -> Option<String> {
    let parsed = url::Url::parse(href).ok()?;
    let pathname = parsed.path();
    let base_path = pathname.strip_prefix('/').unwrap_or(pathname);
    if base_path.starts_with('-') {
        return None;
    }
    let parts: Vec<&str> = base_path.split('/').collect();
    let index = match parts.iter().position(|p| *p == "_rewrite") {
        Some(i) => i + 1,
        None => parts.len().checked_sub(1)?,
    };
    let segment = parts.get(index).copied().unwrap_or("undefined");
    Some(decode_uri_component(segment))
}

/// JS `decodeURIComponent` (see from_url.rs's note in libnthhostedgit).
fn decode_uri_component(s: &str) -> String {
    percent_encoding::percent_decode_str(s)
        .decode_utf8_lossy()
        .into_owned()
}

/// JS `typeof body === 'object' && !Buffer.isBuffer(body)` detail extraction.
fn detail_from_body(body: &serde_json::Value) -> String {
    let text = match body {
        serde_json::Value::Object(map) => map
            .get("error")
            .and_then(|v| v.as_str())
            .or_else(|| map.get("message").and_then(|v| v.as_str()))
            .map(str::to_string)
            .unwrap_or_else(|| body.to_string()),
        _ => String::new(),
    };
    if !text.is_empty() && text != "{}" {
        format!(" - {text}")
    } else {
        String::new()
    }
}

impl HttpError {
    fn base(
        kind: HttpErrorKind,
        method: &str,
        res: &ResMeta,
        body: serde_json::Value,
        spec: Option<&str>,
    ) -> Self {
        let pkgid = match spec {
            Some(s) => Some(s.to_string()),
            None => package_name(&res.url),
        };
        HttpError {
            kind,
            name: "HttpErrorGeneral",
            headers: res.headers.clone(),
            status_code: res.status,
            code: format!("E{}", res.status),
            method: method.to_string(),
            uri: res.url.clone(),
            body,
            pkgid,
            message: String::new(),
        }
    }

    /// `HttpErrorGeneral`
    pub fn general(
        method: &str,
        res: &ResMeta,
        body: serde_json::Value,
        spec: Option<&str>,
    ) -> Self {
        let mut err = Self::base(HttpErrorKind::General, method, res, body, spec);
        err.name = "HttpErrorGeneral";
        let detail = detail_from_body(&err.body);
        // JS: `${this.spec || this.uri}` — spec is opts.spec in practice
        let subject = spec.map(str::to_string).unwrap_or_else(|| err.uri.clone());
        err.message = format!(
            "{} {} - {} {}{}",
            res.status,
            res.status_text,
            method.to_uppercase(),
            subject,
            detail
        );
        err
    }

    /// `HttpErrorAuthOTP`
    pub fn auth_otp(
        method: &str,
        res: &ResMeta,
        body: serde_json::Value,
        spec: Option<&str>,
    ) -> Self {
        let mut err = Self::base(HttpErrorKind::AuthOtp, method, res, body, spec);
        err.name = "HttpErrorAuthOTP";
        err.message = "OTP required for authentication".to_string();
        err.code = "EOTP".to_string();
        err
    }

    /// `HttpErrorAuthIPAddress`
    pub fn auth_ip_address(
        method: &str,
        res: &ResMeta,
        body: serde_json::Value,
        spec: Option<&str>,
    ) -> Self {
        let mut err = Self::base(HttpErrorKind::AuthIpAddress, method, res, body, spec);
        err.name = "HttpErrorAuthIPAddress";
        err.message = "Login is not allowed from your IP address".to_string();
        err
    }

    /// `HttpErrorAuthUnknown`
    pub fn auth_unknown(
        method: &str,
        res: &ResMeta,
        body: serde_json::Value,
        spec: Option<&str>,
    ) -> Self {
        let mut err = Self::base(HttpErrorKind::AuthUnknown, method, res, body, spec);
        err.name = "HttpErrorAuthUnknown";
        // JS: 'Unable to authenticate, need: ' + res.headers.get(...)
        // (a missing header prints the text "null").
        let challenge = res.header("www-authenticate").unwrap_or("null");
        err.message = format!("Unable to authenticate, need: {challenge}");
        err
    }
}

impl fmt::Display for HttpError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.message)
    }
}

impl std::error::Error for HttpError {}

#[cfg(test)]
mod tests {
    use super::*;

    fn res(status: u16, url: &str, headers: &[(&str, &str)]) -> ResMeta {
        ResMeta {
            status,
            status_text: "Not Found".to_string(),
            url: url.to_string(),
            headers: headers
                .iter()
                .map(|(k, v)| (k.to_string(), vec![v.to_string()]))
                .collect(),
        }
    }

    #[test]
    fn package_name_cases() {
        assert_eq!(
            package_name("https://registry.npmjs.org/@scope%2fpkg").as_deref(),
            Some("@scope/pkg")
        );
        assert_eq!(package_name("https://registry.npmjs.org/-/v1/search"), None);
        assert_eq!(
            package_name("https://registry.npmjs.org/a/_rewrite/b").as_deref(),
            Some("b")
        );
    }

    #[test]
    fn general_message_and_code() {
        let e = HttpError::general(
            "get",
            &res(404, "https://registry.npmjs.org/missing", &[]),
            serde_json::json!({"error": "not found"}),
            None,
        );
        assert_eq!(e.code, "E404");
        assert_eq!(
            e.message,
            "404 Not Found - GET https://registry.npmjs.org/missing - not found"
        );
        assert_eq!(e.pkgid.as_deref(), Some("missing"));
    }

    #[test]
    fn otp_and_unknown() {
        let e = HttpError::auth_otp(
            "put",
            &res(401, "https://r/x", &[]),
            serde_json::json!({}),
            None,
        );
        assert_eq!(e.code, "EOTP");
        assert_eq!(e.message, "OTP required for authentication");

        let e = HttpError::auth_unknown(
            "put",
            &res(401, "https://r/x", &[("www-authenticate", "Bearer")]),
            serde_json::json!({}),
            Some("x@1"),
        );
        assert_eq!(e.message, "Unable to authenticate, need: Bearer");
        assert_eq!(e.pkgid.as_deref(), Some("x@1"));
    }
}
