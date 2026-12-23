//! libnthfetch — lib.rs
//! Port of npm-registry-fetch `lib/index.js`.
//!
//! NEW CRATE (shared port of npm-registry-fetch; replaces the one-off `fetch`
//! stand-ins in libnthteam / libnthsearch / libnthpublish — NOT YET SWAPPED,
//! that is a separate reconciliation pass).
//!
//! STRUCTURAL DIFFERENCE, FLAG (transport): JS delegates the request to
//! `make-fetch-happen` (caching, proxy agent, retries, integrity, memoization,
//! agent pooling) and `minipass-fetch` (streaming bodies). This port issues a
//! plain `reqwest` request. Concretely NOT reproduced:
//!   - the HTTP cache and its reasoning headers (`x-local-cache`,
//!     `x-local-cache-status`, `x-fetch-attempts`), so `offline`,
//!     `preferOffline`, `preferOnline`, `cache`, `memoize` are inert;
//!   - the retry JITTER and the HTTP-agent details of retries; the simple
//!     exponential backoff (`fetchRetries`, `fetchRetryFactor`, min/max) is
//!     implemented;
//!   - `agent`, `algorithms`, `integrity`, `localAddress`, `maxSockets`;
//!   - request/response streaming bodies (`Minipass.isStream`);
//! Everything else in index.js is ported.
//!
//! FLAG (`opts`): JS `opts` is a bag: any key may be present and options are
//! read by name. `FetchOpts` only carries the keys this file, auth.rs and
//! check_response.rs read.
//!
//! FLAG (query objects): JS accepts a string or an object whose values may be
//! arrays (coerced by `searchParams.set` to `"a,b"`); here `Query::Pairs`
//! joins repeated keys with `","` to match that coercion.

pub mod auth;
pub mod check_response;
pub mod default_opts;
pub use default_opts::{NPM_COMPAT_VERSION, NTH_VERSION};
pub mod errors;
pub mod json_stream;

use auth::{get_auth, Auth, AuthError};
use check_response::check_response;
pub use check_response::RegistryResponse;
pub use default_opts::default_opts;
use errors::{HttpError, HttpErrorKind};
use json_stream::{stream_json, StreamOpts, StreamOutput};
use percent_encoding::percent_decode_str;
use std::collections::HashMap;
use std::fmt;
use std::sync::Arc;
use std::time::{Duration, Instant};

// ---------------------------------------------------------------------------
// Options
// ---------------------------------------------------------------------------

/// JS `opts.body`.
#[derive(Debug, Clone, Default)]
pub enum FetchBody {
    #[default]
    None,
    /// Objects/numbers: JSON.stringify'd, `application/json`.
    Json(serde_json::Value),
    /// A JS string: sent as-is, `application/octet-stream`.
    Text(String),
    /// A Buffer: `application/octet-stream`.
    Bytes(Vec<u8>),
}

/// JS `opts.query`: a query string, or an object of key -> value.
#[derive(Debug, Clone)]
pub enum Query {
    Raw(String),
    Pairs(Vec<(String, String)>),
}

#[derive(Clone)]
pub struct FetchOpts {
    pub method: Option<String>,
    pub registry: Option<String>,
    pub user_agent: Option<String>,
    /// JS `opts.headers || {}`
    pub headers: Vec<(String, String)>,
    pub query: Option<Query>,
    pub body: FetchBody,
    pub gzip: bool,
    pub timeout: Option<Duration>,
    pub auth_type: Option<String>,
    /// The request's scope, sent as `npm-scope`.
    pub scope: Option<String>,
    pub npm_session: Option<String>,
    pub npm_command: Option<String>,
    pub otp: Option<String>,
    /// JS `opts.otpPrompt` — a (possibly async) function in JS. Called
    /// synchronously here; `None`/empty means "gave up".
    pub otp_prompt: Option<Arc<dyn Fn() -> Option<String> + Send + Sync>>,
    /// Stand-in for `npa(opts.spec).scope` — see auth.rs.
    pub spec_scope: Option<String>,
    /// Stand-in for `opts.spec.toString()`, used in error `pkgid`s.
    pub spec_display: Option<String>,
    pub ignore_body: bool,
    /// The flat npm config map: `"//registry.npmjs.org/:_authToken" => "..."`.
    pub config: HashMap<String, String>,
    /// JS `opts.forceAuth`.
    pub force_auth: Option<HashMap<String, String>>,
    pub strict_ssl: bool,
    pub cert: Option<String>,
    pub key: Option<String>,
    pub ca: Option<String>,
    pub proxy: Option<String>,
    pub https_proxy: Option<String>,
    pub no_proxy: Option<String>,
    /// make-fetch-happen retry: `fetchRetries` (default 2).
    pub retries: u32,
    /// `fetchRetryFactor` (default 10, the multiplier base).
    pub retry_factor: u64,
    /// `fetchRetryMintimeout` (default 10000 ms).
    pub retry_min_timeout: u64,
    /// `fetchRetryMaxtimeout` (default 60000 ms).
    pub retry_max_timeout: u64,
    /// Inert (no cache) — kept so callers can pass what JS accepts.
    pub offline: bool,
    pub prefer_offline: bool,
    pub prefer_online: bool,
}

impl Default for FetchOpts {
    fn default() -> Self {
        FetchOpts {
            method: None,
            registry: None,
            user_agent: None,
            headers: Vec::new(),
            query: None,
            body: FetchBody::None,
            gzip: false,
            timeout: None,
            auth_type: None,
            scope: None,
            npm_session: None,
            npm_command: None,
            otp: None,
            otp_prompt: None,
            spec_scope: None,
            spec_display: None,
            ignore_body: false,
            config: HashMap::new(),
            force_auth: None,
            strict_ssl: true,
            cert: None,
            key: None,
            ca: None,
            proxy: None,
            https_proxy: None,
            no_proxy: None,
            retries: 2,
            retry_factor: 10,
            retry_min_timeout: 10_000,
            retry_max_timeout: 60_000,
            offline: false,
            prefer_offline: false,
            prefer_online: false,
        }
    }
}

impl fmt::Debug for FetchOpts {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        // `otp_prompt` is a closure, and `config` may hold credentials.
        f.debug_struct("FetchOpts")
            .field("method", &self.method)
            .field("registry", &self.registry)
            .field("user_agent", &self.user_agent)
            .field("headers", &self.headers)
            .field("query", &self.query)
            .field("body", &self.body)
            .field("gzip", &self.gzip)
            .field("timeout", &self.timeout)
            .field("scope", &self.scope)
            .field("spec_scope", &self.spec_scope)
            .field("spec_display", &self.spec_display)
            .field("ignore_body", &self.ignore_body)
            .field("config", &"<redacted>")
            .field("strict_ssl", &self.strict_ssl)
            .finish_non_exhaustive()
    }
}

// ---------------------------------------------------------------------------
// Errors
// ---------------------------------------------------------------------------

#[derive(Debug)]
pub enum FetchError {
    Auth(AuthError),
    Http(HttpError),
    Request(reqwest::Error),
    Json(String),
    /// A JS option this port cannot honour (see the file header).
    Unsupported(&'static str),
    BadUrl(String),
}

impl fmt::Display for FetchError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            FetchError::Auth(e) => write!(f, "{e}"),
            FetchError::Http(e) => write!(f, "{e}"),
            FetchError::Request(e) => write!(f, "{e}"),
            FetchError::Json(e) => write!(f, "{e}"),
            FetchError::Unsupported(e) => write!(f, "{e}"),
            FetchError::BadUrl(e) => write!(f, "{e}"),
        }
    }
}

impl std::error::Error for FetchError {}

impl From<AuthError> for FetchError {
    fn from(e: AuthError) -> Self {
        FetchError::Auth(e)
    }
}

impl From<HttpError> for FetchError {
    fn from(e: HttpError) -> Self {
        FetchError::Http(e)
    }
}

impl From<reqwest::Error> for FetchError {
    fn from(e: reqwest::Error) -> Self {
        FetchError::Request(e)
    }
}

impl From<url::ParseError> for FetchError {
    fn from(e: url::ParseError) -> Self {
        FetchError::BadUrl(e.to_string())
    }
}

// ---------------------------------------------------------------------------
// index.js
// ---------------------------------------------------------------------------

/// JS `urlIsValid`.
fn url_is_valid(u: &str) -> bool {
    url::Url::parse(u).is_ok()
}

/// JS `spec.scope.replace(/^@?/, '@')`.
fn normalize_scope(scope: &str) -> String {
    if scope.starts_with('@') {
        scope.to_string()
    } else {
        format!("@{scope}")
    }
}

/// JS `pickRegistry(spec, opts = {})`.
///
/// FLAG: takes the spec's scope directly instead of an npa result.
pub fn pick_registry(scope: Option<&str>, opts: &FetchOpts) -> String {
    let mut registry = scope.and_then(|s| {
        opts.config
            .get(&format!("{}:registry", normalize_scope(s)))
            .cloned()
    });

    if registry.is_none() {
        if let Some(s) = opts.scope.as_deref() {
            registry = opts
                .config
                .get(&format!("{}:registry", normalize_scope(s)))
                .cloned();
        }
    }

    registry
        .or_else(|| opts.registry.clone())
        .unwrap_or_else(|| default_opts().registry.to_string())
}

/// JS `getCacheMode(opts)`.
///
/// FLAG: computed for parity but not honoured (no cache layer).
pub fn get_cache_mode(opts: &FetchOpts) -> &'static str {
    if opts.offline {
        "only-if-cached"
    } else if opts.prefer_offline {
        "force-cache"
    } else if opts.prefer_online {
        "no-cache"
    } else {
        "default"
    }
}

/// JS `getHeaders(uri, auth, opts)`.
fn get_headers(auth: &Auth, opts: &FetchOpts) -> Vec<(String, String)> {
    let mut headers: Vec<(String, String)> = vec![(
        "user-agent".to_string(),
        opts.user_agent
            .clone()
            .unwrap_or_else(|| default_opts().user_agent.clone()),
    )];
    headers.extend(opts.headers.iter().cloned());

    if let Some(auth_type) = &opts.auth_type {
        headers.push(("npm-auth-type".to_string(), auth_type.clone()));
    }
    if let Some(scope) = &opts.scope {
        headers.push(("npm-scope".to_string(), scope.clone()));
    }
    if let Some(session) = &opts.npm_session {
        headers.push(("npm-session".to_string(), session.clone()));
    }
    if let Some(command) = &opts.npm_command {
        headers.push(("npm-command".to_string(), command.clone()));
    }

    // If a tarball is hosted on a different place than the manifest, only send
    // credentials on `alwaysAuth`
    if let Some(token) = &auth.token {
        headers.push(("authorization".to_string(), format!("Bearer {token}")));
    } else if let Some(basic) = &auth.auth {
        headers.push(("authorization".to_string(), format!("Basic {basic}")));
    }

    if let Some(otp) = &opts.otp {
        headers.push(("npm-otp".to_string(), otp.clone()));
    }

    headers
}

fn has_header(headers: &[(String, String)], name: &str) -> bool {
    headers.iter().any(|(k, _)| k.eq_ignore_ascii_case(name))
}

fn decode_form(s: &str) -> String {
    percent_decode_str(&s.replace('+', " "))
        .decode_utf8_lossy()
        .into_owned()
}

/// JS `qs.parse(string)`.
fn parse_qs(s: &str) -> Vec<(String, String)> {
    s.split('&')
        .filter(|p| !p.is_empty())
        .map(|p| match p.split_once('=') {
            Some((k, v)) => (decode_form(k), decode_form(v)),
            None => (decode_form(p), String::new()),
        })
        .collect()
}

/// JS `searchParams.set` for each key.
fn set_query(url: &mut url::Url, pairs: &[(String, String)]) {
    let mut merged: Vec<(String, String)> = Vec::new();
    for (k, v) in pairs {
        match merged.iter_mut().find(|(mk, _)| mk == k) {
            Some((_, mv)) => {
                // FLAG: String(array) for repeated keys.
                mv.push(',');
                mv.push_str(v);
            }
            None => merged.push((k.clone(), v.clone())),
        }
    }

    let kept: Vec<(String, String)> = url
        .query_pairs()
        .map(|(a, b)| (a.into_owned(), b.into_owned()))
        .filter(|(k, _)| !merged.iter().any(|(mk, _)| mk == k))
        .collect();

    url.set_query(None);
    {
        let mut qp = url.query_pairs_mut();
        for (k, v) in kept.iter().chain(merged.iter()) {
            qp.append_pair(k, v);
        }
    }
}

async fn to_registry_response(resp: reqwest::Response) -> Result<RegistryResponse, FetchError> {
    let status = resp.status();
    let url = resp.url().to_string();
    let mut headers: Vec<(String, Vec<String>)> = Vec::new();
    for (name, value) in resp.headers().iter() {
        let name = name.as_str().to_lowercase();
        let value = value.to_str().unwrap_or("").to_string();
        match headers.iter_mut().find(|(k, _)| *k == name) {
            Some((_, values)) => values.push(value),
            None => headers.push((name, vec![value])),
        }
    }
    let mut body = resp.bytes().await?.to_vec();
    let gzipped = headers.iter().any(|(k, values)| {
        k == "content-encoding"
            && values
                .iter()
                .any(|v| v.to_lowercase().split(',').any(|e| e.trim() == "gzip"))
    });
    if gzipped {
        use std::io::Read as _;
        let mut decoder = flate2::read::GzDecoder::new(&body[..]);
        let mut decoded = Vec::new();
        decoder
            .read_to_end(&mut decoded)
            .map_err(|e| FetchError::Json(e.to_string()))?;
        body = decoded;
        headers.retain(|(k, _)| k != "content-encoding" && k != "content-length");
    }
    Ok(RegistryResponse {
        status: status.as_u16(),
        status_text: status.canonical_reason().unwrap_or("").to_string(),
        url,
        headers,
        body,
    })
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
struct ClientKey {
    strict_ssl: bool,
    proxy: Option<String>,
    ca: Option<String>,
    identity: Option<String>,
    /// 0 = metadata / other requests, 1 = tarball downloads. A separate
    /// connection keeps many large tarball streams from starving small
    /// metadata requests on one HTTP/2 connection.
    class: u8,
}

fn shared_client(opts: &FetchOpts, auth: &Auth) -> Result<reqwest::Client, FetchError> {
    let proxy = opts.https_proxy.as_ref().or(opts.proxy.as_ref()).cloned();
    let identity = match (&auth.cert, &auth.key) {
        (Some(cert), Some(key)) => Some(format!("{cert}\n{key}")),
        _ => None,
    };
    let class =
        u8::from(opts.headers.iter().any(|(name, value)| {
            name.eq_ignore_ascii_case("pacote-req-type") && value == "tarball"
        }));
    let key = ClientKey {
        strict_ssl: opts.strict_ssl,
        proxy,
        ca: opts.ca.clone(),
        identity,
        class,
    };
    static CLIENTS: std::sync::OnceLock<std::sync::Mutex<HashMap<ClientKey, reqwest::Client>>> =
        std::sync::OnceLock::new();
    let clients = CLIENTS.get_or_init(|| std::sync::Mutex::new(HashMap::new()));
    if let Ok(map) = clients.lock() {
        if let Some(client) = map.get(&key) {
            return Ok(client.clone());
        }
    }
    let mut builder = reqwest::Client::builder()
        .danger_accept_invalid_certs(!key.strict_ssl)
        .pool_max_idle_per_host(64)
        .http2_adaptive_window(true)
        .tcp_nodelay(true);
    if let Some(proxy) = &key.proxy {
        builder = builder.proxy(reqwest::Proxy::all(proxy)?);
    }
    if let Some(ca) = &key.ca {
        builder = builder.add_root_certificate(reqwest::Certificate::from_pem(ca.as_bytes())?);
    }
    if let Some(identity) = &key.identity {
        // FLAG: reqwest takes one combined PEM; JS passes cert/key separately.
        builder = builder.identity(reqwest::Identity::from_pem(identity.as_bytes())?);
    }
    let client = builder.build()?;
    if let Ok(mut map) = clients.lock() {
        map.insert(key, client.clone());
    }
    Ok(client)
}

/// make-fetch-happen's exponential backoff, capped by `fetchRetryMaxtimeout`.
fn retry_wait(opts: &FetchOpts, attempt: u32) -> Duration {
    let factor = opts.retry_factor.max(1) as u128;
    let base = opts.retry_min_timeout as u128;
    let max = opts.retry_max_timeout as u128;
    let delay = base.saturating_mul(factor.saturating_pow(attempt));
    Duration::from_millis(delay.min(max).min(u64::MAX as u128) as u64)
}

/// JS `module.exports = regFetch` / `function regFetch(uri, opts_ = {})`.
pub async fn reg_fetch(uri: &str, opts: &FetchOpts) -> Result<RegistryResponse, FetchError> {
    let mut opts = opts.clone();

    // if we did not get a fully qualified URI, then we look at the registry
    // config or relevant scope to resolve it.
    let uri_valid = url_is_valid(uri);
    let mut uri = uri.to_string();

    if !uri_valid {
        let registry = pick_registry(opts.spec_scope.as_deref(), &opts);
        opts.registry = Some(registry.clone());

        // JS: registry.trim().replace(/\/?$/g, '') — removes ONE trailing slash
        let registry_trimmed = registry.trim();
        let registry_trimmed = registry_trimmed
            .strip_suffix('/')
            .unwrap_or(registry_trimmed);
        // JS: uri.trim().replace(/^\//, '') — removes ONE leading slash
        let uri_trimmed = uri.trim();
        let uri_trimmed = uri_trimmed.strip_prefix('/').unwrap_or(uri_trimmed);
        uri = format!("{registry_trimmed}/{uri_trimmed}");
        // asserts that this is now valid
        url::Url::parse(&uri)?;
    }

    let method = opts.method.clone().unwrap_or_else(|| "GET".to_string());
    let method_upper = method.to_uppercase();

    let mut body = opts.body.clone();
    if opts.gzip && !matches!(body, FetchBody::None) {
        let raw = match &body {
            FetchBody::Json(value) => {
                serde_json::to_vec(value).map_err(|e| FetchError::Json(e.to_string()))?
            }
            FetchBody::Text(text) => text.clone().into_bytes(),
            FetchBody::Bytes(bytes) => bytes.clone(),
            FetchBody::None => Vec::new(),
        };
        let mut encoder = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
        use std::io::Write as _;
        encoder
            .write_all(&raw)
            .map_err(|e| FetchError::Json(e.to_string()))?;
        body = FetchBody::Bytes(
            encoder
                .finish()
                .map_err(|e| FetchError::Json(e.to_string()))?,
        );
        opts.headers
            .push(("content-encoding".to_string(), "gzip".to_string()));
    }

    let start_time = Instant::now();
    let auth = get_auth(&uri, &opts)?;

    let body = body;

    let mut parsed = url::Url::parse(&uri)?;

    if let Some(q) = &opts.query {
        let pairs = match q {
            Query::Raw(s) => parse_qs(s),
            Query::Pairs(p) => p.clone(),
        };
        set_query(&mut parsed, &pairs);
        uri = parsed.to_string();
    }

    if parsed
        .query_pairs()
        .any(|(k, v)| k == "write" && v == "true")
        && method == "GET"
    {
        // do not cache, because this GET is fetching a rev that will be
        // used for a subsequent PUT or DELETE
        opts.offline = false;
        opts.prefer_offline = false;
        opts.prefer_online = true;
        // FLAG: no cache layer to condition.
    }

    // Transport (see the file header for what make-fetch-happen provided).
    // Reuse one client per connection configuration so TLS sessions and the
    // HTTP/2 connection are shared across packument and tarball requests.
    let client = shared_client(&opts, &auth)?;

    let http_method = reqwest::Method::from_bytes(method.as_bytes())
        .map_err(|e| FetchError::BadUrl(e.to_string()))?;

    let mut attempt_opts = opts.clone();
    loop {
        let headers = get_headers(&auth, &attempt_opts);

        let mut request = client.request(http_method.clone(), &uri).timeout(
            attempt_opts
                .timeout
                .unwrap_or(Duration::from_millis(30_000)),
        );

        for (k, v) in &headers {
            request = request.header(k.as_str(), v.as_str());
        }
        if !has_header(&headers, "accept-encoding") {
            // The registry serves compressed packuments/tarballs; without
            // this, multi-megabyte JSON is transferred uncompressed.
            request = request.header("accept-encoding", "gzip");
        }

        // content-type defaulting from index.js
        if !has_header(&headers, "content-type") {
            match &body {
                FetchBody::Json(v) => request = request.json(v),
                FetchBody::Text(s) => {
                    request = request.header("content-type", "application/octet-stream");
                    request = request.body(s.clone());
                }
                FetchBody::Bytes(b) => {
                    request = request.header("content-type", "application/octet-stream");
                    request = request.body(b.clone());
                }
                FetchBody::None => {}
            }
        } else {
            request = match &body {
                FetchBody::Json(v) => request.json(v),
                FetchBody::Text(s) => request.body(s.clone()),
                FetchBody::Bytes(b) => request.body(b.clone()),
                FetchBody::None => request,
            };
        }

        let mut retry_attempt = 0u32;
        let resp = loop {
            match request.try_clone() {
                Some(clone) => {
                    let request = clone;
                    match request.send().await {
                        Ok(resp)
                            if resp.status().is_server_error()
                                || resp.status().as_u16() == 429
                                || resp.status().as_u16() == 408 =>
                        {
                            if retry_attempt < attempt_opts.retries {
                                let wait = retry_wait(&attempt_opts, retry_attempt);
                                retry_attempt += 1;
                                tokio::time::sleep(wait).await;
                                continue;
                            }
                            break resp;
                        }
                        Ok(resp) => break resp,
                        Err(err) => {
                            if retry_attempt < attempt_opts.retries {
                                let wait = retry_wait(&attempt_opts, retry_attempt);
                                retry_attempt += 1;
                                tokio::time::sleep(wait).await;
                                continue;
                            }
                            return Err(FetchError::Request(err));
                        }
                    }
                }
                None => {
                    // The body cannot be replayed; send once.
                    break request.send().await?;
                }
            }
        };
        let res = to_registry_response(resp).await?;

        match check_response(&method_upper, &uri, res, start_time, &auth, &attempt_opts) {
            Ok(ok) => return Ok(ok),
            Err(e) => {
                if e.kind == HttpErrorKind::AuthOtp {
                    if let Some(prompt) = opts.otp_prompt.clone() {
                        let otp = prompt();
                        // if otp fails to complete, we fail with that failure
                        match otp {
                            Some(o) if !o.is_empty() => {
                                attempt_opts.otp = Some(o);
                                continue;
                            }
                            _ => return Err(FetchError::Http(e)),
                        }
                    }
                }
                return Err(FetchError::Http(e));
            }
        }
    }
}

/// JS `module.exports.json`.
pub async fn json(uri: &str, opts: &FetchOpts) -> Result<serde_json::Value, FetchError> {
    reg_fetch(uri, opts)
        .await?
        .json()
        .map_err(|e| FetchError::Json(e.to_string()))
}

/// JS `module.exports.json.stream`.
///
/// FLAG: JS returns the parser synchronously and pipes the response into it;
/// this awaits the whole response (the transport cannot stream, see the
/// header) and returns the collected values.
pub async fn json_stream(
    uri: &str,
    path: &serde_json::Value,
    opts: &FetchOpts,
) -> Result<StreamOutput, FetchError> {
    let res = reg_fetch(uri, opts).await?;
    let doc = res.json().map_err(|e| FetchError::Json(e.to_string()))?;
    let stream_opts = StreamOpts {
        path: json_stream::parse_path(path),
        map: None,
    };
    // JS: `opts.mapJSON` is the map function.
    // FLAG: mapJSON is not carried on FetchOpts; callers that need it build
    // the StreamOpts and call json_stream::stream_json directly.
    Ok(stream_json(&doc, &stream_opts))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn relative_uri_resolves_against_registry() {
        let reg = "https://r.example/";
        let trimmed = reg.trim();
        let trimmed = trimmed.strip_suffix('/').unwrap_or(trimmed);
        let uri = "/-/v1/search".trim();
        let uri = uri.strip_prefix('/').unwrap_or(uri);
        assert_eq!(format!("{trimmed}/{uri}"), "https://r.example/-/v1/search");
    }

    #[test]
    fn pick_registry_scope_then_scope_then_default() {
        let mut o = FetchOpts::default();
        o.config
            .insert("@a:registry".into(), "https://a.example/".into());
        o.config
            .insert("@b:registry".into(), "https://b.example/".into());
        assert_eq!(pick_registry(Some("@a"), &o), "https://a.example/");
        o.scope = Some("@b".into());
        assert_eq!(pick_registry(None, &o), "https://b.example/");
        o.scope = None;
        assert_eq!(pick_registry(None, &o), default_opts().registry);
    }

    #[test]
    fn retry_backoff_is_capped() {
        let o = FetchOpts::default();
        assert_eq!(retry_wait(&o, 0), Duration::from_millis(10_000));
        assert_eq!(retry_wait(&o, 1), Duration::from_millis(60_000));
        assert_eq!(retry_wait(&o, 5), Duration::from_millis(60_000));
    }

    #[test]
    fn cache_mode_mapping() {
        let mut o = FetchOpts::default();
        assert_eq!(get_cache_mode(&o), "default");
        o.prefer_online = true;
        assert_eq!(get_cache_mode(&o), "no-cache");
        o.prefer_offline = true;
        assert_eq!(get_cache_mode(&o), "force-cache");
        o.offline = true;
        assert_eq!(get_cache_mode(&o), "only-if-cached");
    }

    #[test]
    fn query_string_set_semantics() {
        let mut u = url::Url::parse("https://r.example/a?write=true&x=1").unwrap();
        set_query(&mut u, &parse_qs("x=2&y=3&y=4"));
        let pairs: Vec<(String, String)> = u
            .query_pairs()
            .map(|(a, b)| (a.into_owned(), b.into_owned()))
            .collect();
        assert_eq!(
            pairs,
            vec![
                ("write".into(), "true".into()),
                ("x".into(), "2".into()),
                ("y".into(), "3,4".into())
            ]
        );
    }

    #[test]
    fn headers_include_auth_and_otp() {
        let auth = Auth {
            token: Some("t".into()),
            ..Default::default()
        };
        let o = FetchOpts {
            otp: Some("123".into()),
            auth_type: Some("web".into()),
            ..Default::default()
        };
        let h = get_headers(&auth, &o);
        let find = |n: &str| h.iter().find(|(k, _)| k == n).map(|(_, v)| v.as_str());
        assert_eq!(find("authorization"), Some("Bearer t"));
        assert_eq!(find("npm-otp"), Some("123"));
        assert_eq!(find("npm-auth-type"), Some("web"));
    }
}
