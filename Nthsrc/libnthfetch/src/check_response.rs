//! libnthfetch — check_response.rs
//! Port of npm-registry-fetch `lib/check-response.js`.
//!
//! FLAG (`res`): JS receives a minipass-fetch `Response` with a streaming body
//! and event emitters. Here the transport has already collected the body into
//! `RegistryResponse`, so:
//!   - `res.body.on('end', () => logRequest(...))` becomes a log call right
//!     after the status check (same message, earlier timing);
//!   - `res.buffer()` becomes the collected bytes;
//!   - `new Response(null, res)` (ignoreBody) becomes an empty body with the
//!     original status and headers.
//!
//! FLAG (`proc-log`): JS `log.notice` / `log.warn` / `log.http` go through
//! proc-log, which is not ported. They are `eprintln!` here, same as the other
//! crates ("owed: proc-log port").
//!
//! FLAG (`@npmcli/redact`): `cleanUrl` is only used inside the log line. It is
//! approximated by removing URL credentials; token redaction is NOT reproduced.

use crate::auth::Auth;
use crate::errors::{HttpError, ResMeta};
use crate::FetchOpts;
use std::time::Instant;

const MORE_INFO_URL: &str =
    "https://github.com/npm/cli/wiki/No-auth-for-URI,-but-auth-present-for-scoped-registry";

/// The collected response handed around inside libnthfetch.
///
/// `headers` mirrors `Headers.raw()`: lowercased name -> values.
#[derive(Debug, Clone)]
pub struct RegistryResponse {
    pub status: u16,
    pub status_text: String,
    pub url: String,
    pub headers: Vec<(String, Vec<String>)>,
    pub body: Vec<u8>,
}

impl RegistryResponse {
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case(name))
            .and_then(|(_, v)| v.first())
            .map(String::as_str)
    }

    pub fn meta(&self) -> ResMeta {
        ResMeta {
            status: self.status,
            status_text: self.status_text.clone(),
            url: self.url.clone(),
            headers: self.headers.clone(),
        }
    }

    pub fn text(&self) -> String {
        String::from_utf8_lossy(&self.body).into_owned()
    }

    /// JS `res.json()`.
    pub fn json(&self) -> Result<serde_json::Value, serde_json::Error> {
        serde_json::from_slice(&self.body)
    }
}

/// FLAG: see the file header — @npmcli/redact is approximated.
fn clean_url(url: &str) -> String {
    match url::Url::parse(url) {
        Ok(mut u) => {
            let _ = u.set_username("");
            let _ = u.set_password(None);
            u.to_string()
        }
        Err(_) => url.to_string(),
    }
}

fn log_request(method: &str, res: &RegistryResponse, start_time: Instant) {
    let elapsed_ms = start_time.elapsed().as_millis();
    let attempt = res.header("x-fetch-attempts");
    let attempt_str = match attempt.and_then(|a| a.parse::<u64>().ok()) {
        Some(n) if n > 1 => format!(" attempt #{n}"),
        _ => String::new(),
    };
    let cache_status = res.header("x-local-cache-status");
    let cache_str = match cache_status {
        Some(s) => format!(" (cache {s})"),
        None => String::new(),
    };
    let url_str = clean_url(&res.url);

    // If make-fetch-happen reports a cache hit, then there was no fetch.
    // These lines are only shown at `--loglevel http` or above.
    if cache_status == Some("hit") {
        libnthproclog::log::http(vec![
            "cache".to_string(),
            format!("{url_str} {elapsed_ms}ms{attempt_str}{cache_str}"),
        ]);
    } else {
        libnthproclog::log::http(vec![
            "fetch".to_string(),
            method.to_uppercase(),
            res.status.to_string(),
            format!("{url_str} {elapsed_ms}ms{attempt_str}{cache_str}"),
        ]);
    }
}

/// JS `checkErrors(method, res, startTime, opts)`.
fn check_errors(method: &str, res: &RegistryResponse, opts: &FetchOpts) -> HttpError {
    let meta = res.meta();
    let spec = opts.spec_display.as_deref();

    // JS: body.toString('utf8') then JSON.parse, falling back to the raw body.
    // A failure to read the body (`.catch(() => null)`) cannot happen here.
    let raw = res.text();
    let parsed = serde_json::from_str::<serde_json::Value>(&raw)
        .unwrap_or_else(|_| serde_json::Value::String(raw.clone()));

    if res.status == 401 {
        if let Some(challenge) = res.header("www-authenticate") {
            let auth: Vec<String> = challenge
                .split(',')
                .map(|s| s.trim().to_lowercase())
                .collect();
            if auth.iter().any(|s| s == "ipaddress") {
                return HttpError::auth_ip_address(method, &meta, parsed, spec);
            } else if auth.iter().any(|s| s == "otp") {
                return HttpError::auth_otp(method, &meta, parsed, spec);
            } else {
                return HttpError::auth_unknown(method, &meta, parsed, spec);
            }
        } else if raw.contains("one-time pass") {
            // Heuristic for malformed OTP responses that don't include the
            // www-authenticate header.
            return HttpError::auth_otp(method, &meta, parsed, spec);
        }
    }

    HttpError::general(method, &meta, parsed, spec)
}

/// JS `checkResponse({ method, uri, res, startTime, auth, opts })`.
///
/// `uri` is unused in the JS function body except in the scoped-auth warning.
pub fn check_response(
    method: &str,
    uri: &str,
    mut res: RegistryResponse,
    start_time: Instant,
    auth: &Auth,
    opts: &FetchOpts,
) -> Result<RegistryResponse, HttpError> {
    if res.header("npm-notice").is_some() && res.header("x-local-cache").is_none() {
        eprintln!("notice {}", res.header("npm-notice").unwrap_or(""));
    }

    if res.status >= 400 {
        log_request(method, &res, start_time);
        if auth.scope_auth_key.is_some() && auth.token.is_none() && auth.auth.is_none() {
            // we didn't have auth for THIS request, but we do have auth for
            // requests to the registry indicated by the spec's scope value.
            eprintln!(
                "warn registry No auth for URI, but auth present for scoped registry.\n\nURI: {uri}\nScoped Registry Key: {}\n\nMore info here: {MORE_INFO_URL}",
                auth.scope_auth_key.as_deref().unwrap_or("")
            );
        }
        return Err(check_errors(method, &res, opts));
    }

    log_request(method, &res, start_time);
    if opts.ignore_body {
        res.body.clear();
    }
    Ok(res)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::default_opts::default_opts;

    fn res(status: u16, headers: &[(&str, &str)], body: &str) -> RegistryResponse {
        RegistryResponse {
            status,
            status_text: String::new(),
            url: "https://registry.npmjs.org/a".to_string(),
            headers: headers
                .iter()
                .map(|(k, v)| (k.to_string(), vec![v.to_string()]))
                .collect(),
            body: body.as_bytes().to_vec(),
        }
    }

    #[test]
    fn otp_challenge_classified() {
        let opts = FetchOpts::default();
        let r = res(401, &[("www-authenticate", "otp, Bearer")], "{}");
        let err = check_response(
            "PUT",
            "https://registry.npmjs.org/a",
            r,
            Instant::now(),
            &Auth::default(),
            &opts,
        )
        .unwrap_err();
        assert_eq!(err.code, "EOTP");
    }

    #[test]
    fn one_time_pass_heuristic() {
        let r = res(401, &[], "{\"error\":\"one-time pass required\"}");
        let err = check_response(
            "PUT",
            "u",
            r,
            Instant::now(),
            &Auth::default(),
            &FetchOpts::default(),
        )
        .unwrap_err();
        assert_eq!(err.kind, crate::errors::HttpErrorKind::AuthOtp);
    }

    #[test]
    fn ignore_body_empties_success_body() {
        let opts = FetchOpts {
            ignore_body: true,
            ..Default::default()
        };
        let r = res(200, &[], "hello");
        let out = check_response("PUT", "u", r, Instant::now(), &Auth::default(), &opts).unwrap();
        assert!(out.body.is_empty());
        assert_eq!(out.status, 200);
    }

    #[test]
    fn defaults_are_reachable() {
        assert_eq!(default_opts().max_sockets, 12);
    }
}
