//! libnthsearch — port of libnpmsearch (index.js).
//!
//! NEW CRATE, not in the handoff structure. Name follows the locked
//! convention (libnpm<x> -> libnth<x>). Needs adding to the root workspace
//! `members`.
//!
//! Source seen: libnpmsearch `index.js` only. `npm-registry-fetch` has NOT
//! been seen, so `fetch_json` below is a minimal stand-in (same one-off
//! stand-in as libnthteam; both should be replaced by one shared port once
//! npm-registry-fetch source arrives). Everything standing in for it is
//! flagged `FLAG:` and is NOT 1:1.
//!
//! Cargo deps:
//!   cargo add reqwest --features json
//!   cargo add serde_json --features preserve_order   # shift_remove needs it
//!   cargo add chrono

use chrono::{DateTime, Utc};
use serde_json::{Map, Value};
use std::fmt;

const DEFAULT_REGISTRY: &str = "https://registry.npmjs.org/";
const SEARCH_URI: &str = "/-/v1/search";

// ---------------------------------------------------------------------------
// Errors
// ---------------------------------------------------------------------------

#[derive(Debug)]
pub enum SearchError {
    /// FLAG: stands in for npm-registry-fetch's HTTP errors (source not seen).
    Http { status: u16, url: String, body: String },
    Request(reqwest::Error),
    /// A result element wasn't shaped the way `mapJSON` needs. In JS this is
    /// a thrown TypeError (e.g. `obj.package.date` on undefined). Message
    /// text is NOT matched to V8's.
    UnexpectedShape(String),
}

impl fmt::Display for SearchError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            SearchError::Http { status, url, body } => {
                write!(f, "{status} from {url}: {body}")
            }
            SearchError::Request(e) => write!(f, "{e}"),
            SearchError::UnexpectedShape(m) => write!(f, "{m}"),
        }
    }
}

impl std::error::Error for SearchError {}

impl From<reqwest::Error> for SearchError {
    fn from(e: reqwest::Error) -> Self {
        SearchError::Request(e)
    }
}

// ---------------------------------------------------------------------------
// Query
// ---------------------------------------------------------------------------

/// JS: `query` is a string or an array of strings (joined with ' ').
#[derive(Debug, Clone)]
pub enum SearchQuery {
    Text(String),
    Terms(Vec<String>),
}

impl SearchQuery {
    // JS: Array.isArray(query) ? query.join(' ') : query
    fn text(&self) -> String {
        match self {
            SearchQuery::Text(s) => s.clone(),
            SearchQuery::Terms(v) => v.join(" "),
        }
    }
}

impl From<&str> for SearchQuery {
    fn from(s: &str) -> Self {
        SearchQuery::Text(s.to_string())
    }
}
impl From<String> for SearchQuery {
    fn from(s: String) -> Self {
        SearchQuery::Text(s)
    }
}
impl From<Vec<String>> for SearchQuery {
    fn from(v: Vec<String>) -> Self {
        SearchQuery::Terms(v)
    }
}

// ---------------------------------------------------------------------------
// Opts
// ---------------------------------------------------------------------------

/// JS `opts` is a free-form object: the search keys below plus anything
/// npm-registry-fetch understands, forwarded via `...opts`.
///
/// FLAG: `None` means "key absent". JS can also have a key present with value
/// `undefined`, which in `{...defaults, ...opts}` OVERRIDES the default with
/// undefined. That case is not representable here.
///
/// FLAG: `limit` / `from` are `u64`. JS accepts any value (e.g. a string from
/// the CLI, or 20.5) and just stringifies it into the query.
///
/// FLAG: `registry`, `token`, `client` are inventions of this port standing in
/// for npm-registry-fetch's forwarded opts. Not seen in libnpmsearch source.
#[derive(Debug, Clone, Default)]
pub struct SearchOpts {
    /// default false
    pub detailed: Option<bool>,
    /// default 20 (sent as `size`)
    pub limit: Option<u64>,
    /// default 0
    pub from: Option<u64>,
    /// default 0.65
    pub quality: Option<f64>,
    /// default 0.98
    pub popularity: Option<f64>,
    /// default 0.5
    pub maintenance: Option<f64>,
    /// "optimal" | "quality" | "popularity" | "maintenance". Overrides the
    /// three weights above. Unknown values are ignored (JS switch has no
    /// default branch).
    pub sort_by: Option<String>,
    /// JS `opts.opts` — "to support the cli's --searchopts parameter".
    /// Layered between the defaults and the outer opts.
    pub opts: Option<Box<SearchOpts>>,
    /// FLAG: invented, see struct doc.
    pub registry: Option<String>,
    /// FLAG: invented. Sent as `Authorization: Bearer`.
    pub token: Option<String>,
    /// FLAG: invented. Bring-your-own reqwest client.
    pub client: Option<reqwest::Client>,
}

#[derive(Debug, Clone)]
struct Resolved {
    detailed: bool,
    limit: u64,
    from: u64,
    quality: f64,
    popularity: f64,
    maintenance: f64,
    registry: Option<String>,
    token: Option<String>,
    client: Option<reqwest::Client>,
}

fn pick<T: Clone>(
    outer: &Option<T>,
    inner: Option<&SearchOpts>,
    f: impl Fn(&SearchOpts) -> &Option<T>,
) -> Option<T> {
    outer.clone().or_else(|| inner.and_then(|i| f(i).clone()))
}

impl SearchOpts {
    /// JS:
    ///   opts = { detailed:false, limit:20, from:0, quality:0.65,
    ///            popularity:0.98, maintenance:0.5, ...opts.opts, ...opts }
    ///   then the sortBy switch.
    /// Precedence: outer opts > opts.opts > defaults. Then sortBy wins over
    /// all three weights.
    fn resolve(&self) -> Resolved {
        let inner = self.opts.as_deref();

        let detailed = pick(&self.detailed, inner, |o| &o.detailed).unwrap_or(false);
        let limit = pick(&self.limit, inner, |o| &o.limit).unwrap_or(20);
        let from = pick(&self.from, inner, |o| &o.from).unwrap_or(0);
        let mut quality = pick(&self.quality, inner, |o| &o.quality).unwrap_or(0.65);
        let mut popularity = pick(&self.popularity, inner, |o| &o.popularity).unwrap_or(0.98);
        let mut maintenance = pick(&self.maintenance, inner, |o| &o.maintenance).unwrap_or(0.5);
        let sort_by = pick(&self.sort_by, inner, |o| &o.sort_by);

        match sort_by.as_deref() {
            Some("optimal") => {
                quality = 0.65;
                popularity = 0.98;
                maintenance = 0.5;
            }
            Some("quality") => {
                quality = 1.0;
                popularity = 0.0;
                maintenance = 0.0;
            }
            Some("popularity") => {
                quality = 0.0;
                popularity = 1.0;
                maintenance = 0.0;
            }
            Some("maintenance") => {
                quality = 0.0;
                popularity = 0.0;
                maintenance = 1.0;
            }
            _ => {}
        }

        Resolved {
            detailed,
            limit,
            from,
            quality,
            popularity,
            maintenance,
            registry: pick(&self.registry, inner, |o| &o.registry),
            token: pick(&self.token, inner, |o| &o.token),
            client: pick(&self.client, inner, |o| &o.client),
        }
    }
}

// ---------------------------------------------------------------------------
// Result types
// ---------------------------------------------------------------------------

/// Stand-in for a JS `Date`, which serde_json::Value cannot hold.
#[derive(Debug, Clone, PartialEq)]
pub enum JsDate {
    Valid(DateTime<Utc>),
    /// JS `new Date(garbage)` yields an Invalid Date instead of throwing.
    Invalid,
}

/// `obj.package` after mapJSON.
#[derive(Debug, Clone)]
pub struct SearchPackage {
    /// `package.date` converted via `new Date(...)`. `None` when the JS
    /// `if (obj.package.date)` was falsy (absent/null/false/0/""); in that
    /// case the original value, if any, is left untouched in `fields`.
    pub date: Option<JsDate>,
    /// Every other key of `package`, original order (needs preserve_order).
    pub fields: Map<String, Value>,
}

/// `detailed: true` — the whole result object, not just the package.
/// FLAG: `package` is hoisted out of the object, so its position among the
/// sibling keys (`flags`, `score`, `searchScore`, ...) is not preserved.
#[derive(Debug, Clone)]
pub struct DetailedItem {
    pub package: SearchPackage,
    pub rest: Map<String, Value>,
}

#[derive(Debug, Clone)]
pub enum SearchItem {
    /// `detailed: false` -> `obj.package`
    Package(SearchPackage),
    /// `detailed: true` -> `obj`
    Detailed(DetailedItem),
}

// ---------------------------------------------------------------------------
// mapJSON
// ---------------------------------------------------------------------------

/// JS `new Date(value)` for the falsy/truthy gate plus conversion.
/// Returns `None` when `if (obj.package.date)` would be false.
///
/// FLAG: JS Date parsing is far more lenient than RFC 3339 (date-only
/// strings, RFC 2822, locale formats...). The registry emits ISO 8601, so
/// that's what is parsed; anything else becomes `Invalid`.
/// FLAG: truthy non-string/non-number values (true, arrays, objects) are
/// coerced by JS in ways not replicated; they become `Invalid`.
fn js_date(v: &Value) -> Option<JsDate> {
    match v {
        Value::Null | Value::Bool(false) => None,
        Value::String(s) if s.is_empty() => None,
        Value::String(s) => Some(
            DateTime::parse_from_rfc3339(s)
                .map(|d| JsDate::Valid(d.with_timezone(&Utc)))
                .unwrap_or(JsDate::Invalid),
        ),
        Value::Number(n) => {
            let f = n.as_f64().unwrap_or(0.0);
            if f == 0.0 {
                None
            } else {
                // JS TimeClip truncates toward zero
                Some(
                    DateTime::from_timestamp_millis(f.trunc() as i64)
                        .map(JsDate::Valid)
                        .unwrap_or(JsDate::Invalid),
                )
            }
        }
        _ => Some(JsDate::Invalid),
    }
}

fn shape(msg: &str) -> SearchError {
    SearchError::UnexpectedShape(msg.to_string())
}

fn map_json(obj: Value, detailed: bool) -> Result<SearchItem, SearchError> {
    let Value::Object(mut top) = obj else {
        return Err(shape("search result element is not an object"));
    };
    // JS would throw a TypeError on `obj.package.date` if package is
    // undefined/null. FLAG: a non-object, non-null `package` (e.g. a string)
    // would NOT throw in JS; here it is an error too.
    let Some(Value::Object(mut fields)) = top.shift_remove("package") else {
        return Err(shape("search result has no object `package`"));
    };

    let date = match fields.get("date").and_then(js_date) {
        Some(d) => {
            fields.shift_remove("date");
            Some(d)
        }
        None => None,
    };
    let package = SearchPackage { date, fields };

    if detailed {
        Ok(SearchItem::Detailed(DetailedItem { package, rest: top }))
    } else {
        Ok(SearchItem::Package(package))
    }
}

// ---------------------------------------------------------------------------
// Stand-in for npm-registry-fetch
// ---------------------------------------------------------------------------

/// FLAG: stand-in for `npmFetch.json`. Not a port. Missing: retries, cache,
/// user-agent / npm-session headers, proxy/ca config, scope->registry
/// lookup, OTP, auth-by-registry lookup, its HTTP error taxonomy.
/// FLAG: query encoding uses reqwest (form-urlencoded, so spaces are `+`).
/// How npm-registry-fetch encodes them was not verified; registries accept
/// either.
async fn fetch_json(
    r: &Resolved,
    uri: &str,
    query: &[(&str, String)],
) -> Result<Value, SearchError> {
    let registry = r.registry.as_deref().unwrap_or(DEFAULT_REGISTRY);
    let base = registry.strip_suffix('/').unwrap_or(registry);
    let path = uri.strip_prefix('/').unwrap_or(uri);
    let url = format!("{base}/{path}");

    let client = r.client.clone().unwrap_or_default();
    let mut req = client.get(&url).query(query);
    if let Some(t) = &r.token {
        req = req.bearer_auth(t);
    }

    let resp = req.send().await?;
    let status = resp.status();
    if !status.is_success() {
        let body = resp.text().await.unwrap_or_default();
        return Err(SearchError::Http {
            status: status.as_u16(),
            url,
            body,
        });
    }
    Ok(resp.json::<Value>().await?)
}

/// JS stringifies numbers with Number#toString. Rust's f64 Display matches
/// for the realistic range here (0, 1, 0.65, 0.98, 0.5).
/// FLAG: differs for very small/large magnitudes (JS "1e-7" vs Rust
/// "0.0000001"). Irrelevant for sane weights.
fn num(f: f64) -> String {
    format!("{f}")
}

// ---------------------------------------------------------------------------
// search
// ---------------------------------------------------------------------------

/// `search(query, opts)` == `search.stream(query, opts).collect()`.
///
/// GET /-/v1/search?text&size&from&quality&popularity&maintenance
/// then take the elements of `objects` (JSON-stream path `objects.*`) and run
/// each through mapJSON.
///
/// FLAG: NOT streaming — the whole body is buffered, then split. The
/// incremental `search.stream` is NOT ported.
/// FLAG: if the body has no `objects` (or it isn't an array/object), a
/// `objects.*` path matches nothing, so this returns `Ok(vec![])` rather than
/// an error. This is my understanding of path-based JSON streaming, not from
/// seen source.
pub async fn search(
    query: impl Into<SearchQuery>,
    opts: &SearchOpts,
) -> Result<Vec<SearchItem>, SearchError> {
    let r = opts.resolve();

    let params: Vec<(&str, String)> = vec![
        ("text", query.into().text()),
        ("size", r.limit.to_string()),
        ("from", r.from.to_string()),
        ("quality", num(r.quality)),
        ("popularity", num(r.popularity)),
        ("maintenance", num(r.maintenance)),
    ];

    let body = fetch_json(&r, SEARCH_URI, &params).await?;

    let elements: Vec<Value> = match body {
        Value::Object(mut m) => match m.remove("objects") {
            Some(Value::Array(a)) => a,
            Some(Value::Object(o)) => o.into_iter().map(|(_, v)| v).collect(),
            _ => Vec::new(),
        },
        _ => Vec::new(),
    };

    elements
        .into_iter()
        .map(|v| map_json(v, r.detailed))
        .collect()
}

// ---------------------------------------------------------------------------
// Tests (pure logic only — no network)
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn defaults() {
        let r = SearchOpts::default().resolve();
        assert!(!r.detailed);
        assert_eq!(r.limit, 20);
        assert_eq!(r.from, 0);
        assert_eq!(r.quality, 0.65);
        assert_eq!(r.popularity, 0.98);
        assert_eq!(r.maintenance, 0.5);
    }

    #[test]
    fn precedence_outer_over_inner_over_defaults() {
        let o = SearchOpts {
            limit: Some(5),
            opts: Some(Box::new(SearchOpts {
                limit: Some(99),
                from: Some(10),
                ..Default::default()
            })),
            ..Default::default()
        };
        let r = o.resolve();
        assert_eq!(r.limit, 5); // outer wins
        assert_eq!(r.from, 10); // inner beats default
    }

    #[test]
    fn sort_by_overrides_weights() {
        let o = SearchOpts {
            quality: Some(0.1),
            sort_by: Some("popularity".into()),
            ..Default::default()
        };
        let r = o.resolve();
        assert_eq!((r.quality, r.popularity, r.maintenance), (0.0, 1.0, 0.0));

        let o = SearchOpts {
            sort_by: Some("nonsense".into()),
            ..Default::default()
        };
        let r = o.resolve();
        assert_eq!((r.quality, r.popularity, r.maintenance), (0.65, 0.98, 0.5));
    }

    #[test]
    fn query_join_and_num() {
        let q: SearchQuery = vec!["a".to_string(), "b".to_string()].into();
        assert_eq!(q.text(), "a b");
        assert_eq!(num(1.0), "1");
        assert_eq!(num(0.0), "0");
        assert_eq!(num(0.65), "0.65");
    }

    #[test]
    fn map_json_package_only() {
        let obj = json!({
            "package": { "name": "x", "date": "2020-01-02T03:04:05.000Z" },
            "score": { "final": 1 }
        });
        let SearchItem::Package(p) = map_json(obj, false).unwrap() else {
            panic!("expected Package");
        };
        assert!(matches!(p.date, Some(JsDate::Valid(_))));
        assert!(p.fields.contains_key("name"));
        assert!(!p.fields.contains_key("date"));
    }

    #[test]
    fn map_json_detailed_and_falsy_date() {
        let obj = json!({ "package": { "name": "x", "date": "" }, "score": 1 });
        let SearchItem::Detailed(d) = map_json(obj, true).unwrap() else {
            panic!("expected Detailed");
        };
        assert!(d.package.date.is_none());
        // falsy date is left untouched, like JS
        assert_eq!(d.package.fields.get("date"), Some(&json!("")));
        assert!(d.rest.contains_key("score"));
    }

    #[test]
    fn map_json_bad_date_and_missing_package() {
        let obj = json!({ "package": { "date": "not a date" } });
        let SearchItem::Package(p) = map_json(obj, false).unwrap() else {
            panic!();
        };
        assert_eq!(p.date, Some(JsDate::Invalid));

        assert!(map_json(json!({ "score": 1 }), false).is_err());
        assert!(map_json(json!(5), false).is_err());
    }
}
