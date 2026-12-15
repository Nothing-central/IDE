//! libnthteam — port of libnpmteam (index.js).
//!
//! Source seen: libnpmteam `index.js` only. `npm-registry-fetch` and `aproba`
//! sources have NOT been seen, so everything below that stands in for them is
//! flagged `FLAG:` and is NOT 1:1.
//!
//! Cargo deps this file needs (differs from handoff list: `url` is not used,
//! `percent-encoding` and `regex` are):
//!   cargo add reqwest --features json
//!   cargo add serde_json --features preserve_order
//!   cargo add percent-encoding regex

use percent_encoding::{utf8_percent_encode, AsciiSet, NON_ALPHANUMERIC};
use regex::Regex;
use reqwest::Method;
use serde_json::{json, Map, Value};
use std::fmt;
use std::sync::OnceLock;

// ---------------------------------------------------------------------------
// encodeURIComponent
// ---------------------------------------------------------------------------

// JS encodeURIComponent leaves unescaped: A-Z a-z 0-9 - _ . ! ~ * ' ( )
const EU_SET: &AsciiSet = &NON_ALPHANUMERIC
    .remove(b'-')
    .remove(b'_')
    .remove(b'.')
    .remove(b'!')
    .remove(b'~')
    .remove(b'*')
    .remove(b'\'')
    .remove(b'(')
    .remove(b')');

fn eu(s: &str) -> String {
    utf8_percent_encode(s, EU_SET).to_string()
}

// ---------------------------------------------------------------------------
// Errors
// ---------------------------------------------------------------------------

#[derive(Debug)]
pub enum TeamError {
    /// Stands in for aproba's thrown TypeError (validate('SSO', ...)).
    /// FLAG: aproba source not seen; message text is NOT matched to aproba's.
    BadArgs(String),
    /// Stands in for npm-registry-fetch's thrown HTTP errors.
    /// FLAG: npm-registry-fetch source not seen; real one has error classes,
    /// `code`, `headers`, `opts`, `pkgid`, OTP/auth challenge handling, etc.
    Http { status: u16, url: String, body: String },
    Request(reqwest::Error),
    /// FLAG: guess. ls_teams / ls_users got a JSON value that is not an
    /// array or object, so there is nothing to stream. Real JSON-stream
    /// behavior for this case not verified (source not seen).
    UnexpectedShape(String),
}

impl fmt::Display for TeamError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            TeamError::BadArgs(m) => write!(f, "{m}"),
            TeamError::Http { status, url, body } => {
                write!(f, "{status} from {url}: {body}")
            }
            TeamError::Request(e) => write!(f, "{e}"),
            TeamError::UnexpectedShape(m) => write!(f, "{m}"),
        }
    }
}

impl std::error::Error for TeamError {}

impl From<reqwest::Error> for TeamError {
    fn from(e: reqwest::Error) -> Self {
        TeamError::Request(e)
    }
}

// ---------------------------------------------------------------------------
// Opts
// ---------------------------------------------------------------------------

const DEFAULT_REGISTRY: &str = "https://registry.npmjs.org/";

/// FLAG: the JS `opts` is a free-form object forwarded wholesale to
/// npm-registry-fetch (registry, `@scope:registry`, auth, otp, retries,
/// proxy, ca, timeouts, ...). That surface is NOT ported. This struct holds
/// only the minimum needed to make the six calls work, and every field below
/// except `description` is an invention of this port, not something seen in
/// libnpmteam's source.
#[derive(Debug, Clone, Default)]
pub struct TeamOpts {
    /// Registry base URL. Default: https://registry.npmjs.org/
    /// FLAG: JS also picks the registry per-`scope` (`@scope:registry`
    /// config) via npm-registry-fetch. That lookup is NOT ported — the
    /// `scope` JS passes to npmFetch is accepted-and-dropped here.
    pub registry: Option<String>,
    /// Sent as `Authorization: Bearer <token>`.
    /// FLAG: real auth handling (basic, legacy, _authToken lookup by
    /// registry key) lives in npm-registry-fetch; not ported.
    pub token: Option<String>,
    /// Sent as `npm-otp` header. FLAG: header name from memory.
    pub otp: Option<String>,
    /// Used by `create` only (JS: `opts.description`).
    pub description: Option<String>,
    /// Bring-your-own reqwest client (proxy, timeouts, etc.).
    pub client: Option<reqwest::Client>,
}

// ---------------------------------------------------------------------------
// splitEntity
// ---------------------------------------------------------------------------

// JS: entity.match(/^@?([^:]+):(.*)$/)
// JS `.` excludes \n \r \u2028 \u2029 (Rust's excludes only \n), so the class
// is spelled out to keep the semantics identical. No `m` flag in JS, and
// Rust's `$` without (?m) is also end-of-text only.
fn entity_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r"^@?([^:]+):([^\n\r\x{2028}\x{2029}]*)$").expect("static regex")
    })
}

/// JS returns `{ scope: undefined, team: undefined }` on no match and
/// aproba's validate('SSO') then throws. Here `None` means "no match" and
/// callers convert it to `TeamError::BadArgs`.
fn split_entity(entity: &str) -> Option<(String, String)> {
    let caps = entity_re().captures(entity)?;
    Some((caps[1].to_string(), caps[2].to_string()))
}

fn require_entity(entity: &str) -> Result<(String, String), TeamError> {
    split_entity(entity).ok_or_else(|| {
        // FLAG: stands in for aproba's EBADARGS-style throw; text not matched.
        TeamError::BadArgs(format!(
            "invalid team entity {entity:?}: expected \"scope:team\" or \"@scope:team\""
        ))
    })
}

// ---------------------------------------------------------------------------
// Minimal stand-in for npm-registry-fetch
// ---------------------------------------------------------------------------

/// FLAG: stand-in for `npmFetch(uri, opts)`. Not a port. Missing vs the real
/// thing: retries/backoff, cache, user-agent, `npm-session`/`npm-command`
/// headers, proxy/ca config, scope->registry lookup, OTP/web-auth challenge
/// flow, and its HTTP error taxonomy.
async fn fetch(
    opts: &TeamOpts,
    method: Method,
    uri: &str,
    query: &[(&str, &str)],
    body: Option<Value>,
) -> Result<reqwest::Response, TeamError> {
    let registry = opts.registry.as_deref().unwrap_or(DEFAULT_REGISTRY);
    // one trailing slash on registry, one leading slash on uri (matches the
    // single-slash normalization; not verified against npm-registry-fetch)
    let base = registry.strip_suffix('/').unwrap_or(registry);
    let path = uri.strip_prefix('/').unwrap_or(uri);
    let url = format!("{base}/{path}");

    let client = opts.client.clone().unwrap_or_default();
    let mut req = client.request(method, &url);
    if !query.is_empty() {
        req = req.query(query);
    }
    if let Some(t) = &opts.token {
        req = req.bearer_auth(t);
    }
    if let Some(o) = &opts.otp {
        req = req.header("npm-otp", o);
    }
    if let Some(b) = &body {
        req = req.json(b);
    }

    let resp = req.send().await?;
    let status = resp.status();
    if !status.is_success() {
        let body = resp.text().await.unwrap_or_default();
        return Err(TeamError::Http {
            status: status.as_u16(),
            url,
            body,
        });
    }
    Ok(resp)
}

/// Stand-in for `npmFetch.json`.
async fn fetch_json(
    opts: &TeamOpts,
    method: Method,
    uri: &str,
    query: &[(&str, &str)],
    body: Option<Value>,
) -> Result<Value, TeamError> {
    let resp = fetch(opts, method, uri, query, body).await?;
    Ok(resp.json::<Value>().await?)
}

/// Stand-in for `npmFetch.json.stream(uri, '.*', ...).collect()`.
/// FLAG: NOT streaming. The whole body is buffered, then split the way a
/// `'.*'` JSON-stream path would: array -> each element, object -> each
/// value. The incremental `.stream` variants (`cmd.lsTeams.stream`,
/// `cmd.lsUsers.stream`) are NOT ported. Object-handling is from my
/// understanding of the `.*` path, not from seen source.
async fn fetch_json_collect(
    opts: &TeamOpts,
    uri: &str,
    query: &[(&str, &str)],
) -> Result<Vec<Value>, TeamError> {
    match fetch_json(opts, Method::GET, uri, query, None).await? {
        Value::Array(a) => Ok(a),
        Value::Object(o) => Ok(o.into_iter().map(|(_, v)| v).collect()),
        other => Err(TeamError::UnexpectedShape(format!(
            "expected array or object from {uri}, got {other}"
        ))),
    }
}

// ---------------------------------------------------------------------------
// cmd.create
// ---------------------------------------------------------------------------

/// PUT /-/org/:scope/team  body { name: team, description }
/// JS note: `description` is `undefined` when absent, and JSON.stringify drops
/// undefined keys, so it is omitted here when `None`.
pub async fn create(entity: &str, opts: &TeamOpts) -> Result<Value, TeamError> {
    let (scope, team) = require_entity(entity)?;
    let uri = format!("/-/org/{}/team", eu(&scope));
    let mut body = Map::new();
    body.insert("name".into(), Value::String(team));
    if let Some(d) = &opts.description {
        body.insert("description".into(), Value::String(d.clone()));
    }
    fetch_json(opts, Method::PUT, &uri, &[], Some(Value::Object(body))).await
}

// ---------------------------------------------------------------------------
// cmd.destroy
// ---------------------------------------------------------------------------

/// DELETE /-/team/:scope/:team   (ignoreBody: true)  -> true
pub async fn destroy(entity: &str, opts: &TeamOpts) -> Result<bool, TeamError> {
    let (scope, team) = require_entity(entity)?;
    let uri = format!("/-/team/{}/{}", eu(&scope), eu(&team));
    // body intentionally not read (ignoreBody)
    fetch(opts, Method::DELETE, &uri, &[], None).await?;
    Ok(true)
}

// ---------------------------------------------------------------------------
// cmd.add
// ---------------------------------------------------------------------------

/// PUT /-/team/:scope/:team/user  body { user }
/// JS note: `cmd.add` is NOT an async fn, so a bad entity throws synchronously
/// in JS rather than rejecting. Rust async fns can only return the error via
/// the future; difference is unavoidable.
pub async fn add(user: &str, entity: &str, opts: &TeamOpts) -> Result<Value, TeamError> {
    let (scope, team) = require_entity(entity)?;
    let uri = format!("/-/team/{}/{}/user", eu(&scope), eu(&team));
    fetch_json(opts, Method::PUT, &uri, &[], Some(json!({ "user": user }))).await
}

// ---------------------------------------------------------------------------
// cmd.rm
// ---------------------------------------------------------------------------

/// DELETE /-/team/:scope/:team/user  body { user }  (ignoreBody: true) -> true
pub async fn rm(user: &str, entity: &str, opts: &TeamOpts) -> Result<bool, TeamError> {
    let (scope, team) = require_entity(entity)?;
    let uri = format!("/-/team/{}/{}/user", eu(&scope), eu(&team));
    fetch(
        opts,
        Method::DELETE,
        &uri,
        &[],
        Some(json!({ "user": user })),
    )
    .await?;
    Ok(true)
}

// ---------------------------------------------------------------------------
// cmd.lsTeams  (collected form only; see fetch_json_collect FLAG)
// ---------------------------------------------------------------------------

/// GET /-/org/:scope/team?format=cli  -> collected items
/// JS `validate('SO', [scope, opts])` only checks scope is a string; an empty
/// scope is allowed and yields `/-/org//team`, same here.
pub async fn ls_teams(scope: &str, opts: &TeamOpts) -> Result<Vec<Value>, TeamError> {
    let uri = format!("/-/org/{}/team", eu(scope));
    fetch_json_collect(opts, &uri, &[("format", "cli")]).await
}

// ---------------------------------------------------------------------------
// cmd.lsUsers  (collected form only; see fetch_json_collect FLAG)
// ---------------------------------------------------------------------------

/// GET /-/team/:scope/:team/user?format=cli  -> collected items
pub async fn ls_users(entity: &str, opts: &TeamOpts) -> Result<Vec<Value>, TeamError> {
    let (scope, team) = require_entity(entity)?;
    let uri = format!("/-/team/{}/{}/user", eu(&scope), eu(&team));
    fetch_json_collect(opts, &uri, &[("format", "cli")]).await
}

// ---------------------------------------------------------------------------
// cmd.edit
// ---------------------------------------------------------------------------

/// JS: `throw new Error('edit is not implemented yet')`.
/// Per handoff spec this is `unimplemented!()`. STRUCTURAL DIFFERENCE: this
/// panics, where JS throws a catchable Error (a JS caller could try/catch it;
/// a Rust caller needs catch_unwind). Say the word if you'd rather have
/// `Err(TeamError::...)` instead.
pub fn edit() -> ! {
    unimplemented!("edit is not implemented yet")
}

// ---------------------------------------------------------------------------
// Tests (pure logic only — no network)
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn split_basic() {
        assert_eq!(split_entity("@npm:devs"), Some(("npm".into(), "devs".into())));
        assert_eq!(split_entity("npm:devs"), Some(("npm".into(), "devs".into())));
        // team may be empty (JS `(.*)` allows it)
        assert_eq!(split_entity("npm:"), Some(("npm".into(), "".into())));
        // team may contain further colons
        assert_eq!(split_entity("a:b:c"), Some(("a".into(), "b:c".into())));
    }

    #[test]
    fn split_backtracks_like_js() {
        // JS: "@:foo" -> @? backtracks to empty, scope = "@"
        assert_eq!(split_entity("@:foo"), Some(("@".into(), "foo".into())));
    }

    #[test]
    fn split_no_match() {
        assert_eq!(split_entity(""), None);
        assert_eq!(split_entity("nocolon"), None);
        assert_eq!(split_entity(":team"), None);
        // JS `.` does not match \n or \r
        assert_eq!(split_entity("a:b\nc"), None);
        assert_eq!(split_entity("a:b\rc"), None);
    }

    #[test]
    fn eu_matches_encode_uri_component() {
        assert_eq!(eu("abc-_.!~*'()"), "abc-_.!~*'()");
        assert_eq!(eu("a b/c@d"), "a%20b%2Fc%40d");
        assert_eq!(eu("é"), "%C3%A9");
    }
}
