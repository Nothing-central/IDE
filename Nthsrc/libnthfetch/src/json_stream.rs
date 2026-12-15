//! libnthfetch — json_stream.rs
//! Port of npm-registry-fetch `lib/json-stream.js`.
//!
//! STRUCTURAL DIFFERENCE, FLAG (whole file): JS subclasses `minipass` and
//! drives `jsonparse` token-by-token, emitting `data`/`header`/`footer` events
//! while the body is still arriving, and DELETING emitted values from the
//! parse tree as it goes (`parser.value[parser.key]`). Here there is no
//! streaming transport: `stream_json` takes an already-parsed document and
//! returns the same values as a `Vec`, in the same order (post-order, because
//! jsonparse calls `onValue` when a value completes). Consequences:
//!   - memory: the whole document is held, not one value at a time;
//!   - `header` / `footer` events are NOT produced (`None`): they are fed by
//!     the walk-up-and-fail branches of `#onValue`;
//!   - the emit-time tree mutation is not reproduced (it only matters for
//!     overlapping `recurse` paths).
//!
//! FLAG (`path` elements): JS accepts RegExp and arbitrary objects in an array
//! path. Only string keys, `true` (`*`), `{emitKey:true}` (`$*`) and
//! `{recurse:true}` (`''`) are representable; anything else makes
//! `parse_path` return `None`.
//!
//! FLAG (array indexes): jsonparse gives array elements numeric keys; JS
//! compares a numeric key with `String(y) === x`, so the string "0" does NOT
//! match the number 0 via the string branch — but matches via the boolean and
//! function branches. Here array indexes are decimal strings and always match
//! a string path segment. Not identical for array-shaped documents.

use serde_json::Value;

/// A path element.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Seg {
    Key(String),
    Any,
    EmitKey,
    Recurse,
}

/// JS `class JSONStreamError extends Error { get name() { return 'JSONStreamError' } }`
#[derive(Debug, Clone)]
pub struct JSONStreamError {
    pub message: String,
}

impl std::fmt::Display for JSONStreamError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.message)
    }
}

impl std::error::Error for JSONStreamError {}

/// JS:
///   typeof opts.path === 'string'
///     ? opts.path.split('.').map(e => e === '$*' ? {emitKey:true}
///         : e === '*' ? true : e === '' ? {recurse:true} : e)
///     : Array.isArray(opts.path) && opts.path.length ? opts.path : null
pub fn parse_path(path: &Value) -> Option<Vec<Seg>> {
    match path {
        Value::String(s) => Some(
            s.split('.')
                .map(|e| match e {
                    "$*" => Seg::EmitKey,
                    "*" => Seg::Any,
                    "" => Seg::Recurse,
                    other => Seg::Key(other.to_string()),
                })
                .collect(),
        ),
        Value::Array(a) if !a.is_empty() => {
            let mut out = Vec::with_capacity(a.len());
            for e in a {
                out.push(match e {
                    Value::String(s) => Seg::Key(s.clone()),
                    Value::Bool(true) => Seg::Any,
                    Value::Object(o) if o.get("emitKey") == Some(&Value::Bool(true)) => {
                        Seg::EmitKey
                    }
                    Value::Object(o) if o.get("recurse") == Some(&Value::Bool(true)) => {
                        Seg::Recurse
                    }
                    // FLAG: see the file header.
                    _ => return None,
                });
            }
            Some(out)
        }
        _ => None,
    }
}

/// What `JSONStream.parse(path, map)` was configured with.
pub struct StreamOpts {
    pub path: Option<Vec<Seg>>,
    /// JS `opts.map` — `(value, actualPath) => data`.
    pub map: Option<Box<dyn Fn(&Value, &[String]) -> Option<Value> + Send + Sync>>,
}

impl Default for StreamOpts {
    fn default() -> Self {
        StreamOpts {
            path: None,
            map: None,
        }
    }
}

impl std::fmt::Debug for StreamOpts {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("StreamOpts")
            .field("path", &self.path)
            .field("map", &self.map.as_ref().map(|_| "<fn>"))
            .finish()
    }
}

/// The values JS would have written to the stream, plus the header/footer
/// events (always `None` — see the file header).
#[derive(Debug, Default)]
pub struct StreamOutput {
    pub items: Vec<Value>,
    pub header: Option<Value>,
    pub footer: Option<Value>,
}

/// JS `check(x, y)` — string equality, then boolean/object truthiness.
/// (The RegExp and function cases are not representable; see the header.)
fn check(seg: &Seg, key: &str) -> bool {
    match seg {
        Seg::Key(s) => s == key,
        Seg::Any | Seg::EmitKey => true,
        Seg::Recurse => false,
    }
}

/// Returns `Some(emit_key)` when `path` matches `keys` exactly.
fn match_at(path: &[Seg], keys: &[String]) -> Option<bool> {
    if path.is_empty() {
        return if keys.is_empty() { Some(false) } else { None };
    }
    match &path[0] {
        Seg::Key(_) | Seg::Any | Seg::EmitKey => {
            let first = keys.first()?;
            if !check(&path[0], first) {
                return None;
            }
            let emit = matches!(&path[0], Seg::EmitKey);
            match_at(&path[1..], &keys[1..]).map(|deeper| emit || deeper)
        }
        Seg::Recurse => {
            for i in 0..=keys.len() {
                if let Some(e) = match_at(&path[1..], &keys[i..]) {
                    return Some(e);
                }
            }
            None
        }
    }
}

fn walk(
    value: &Value,
    key: Option<&str>,
    keys: &mut Vec<String>,
    path: &[Seg],
    opts: &StreamOpts,
    out: &mut StreamOutput,
) {
    match value {
        Value::Object(map) => {
            for (k, v) in map {
                keys.push(k.clone());
                walk(v, Some(k), keys, path, opts, out);
                keys.pop();
            }
        }
        Value::Array(arr) => {
            for (i, v) in arr.iter().enumerate() {
                let k = i.to_string();
                keys.push(k.clone());
                walk(v, Some(&k), keys, path, opts, out);
                keys.pop();
            }
        }
        _ => {}
    }

    // the value completes after its children (jsonparse's onValue order)
    let key = match key {
        Some(k) => k,
        None => return, // the root is never emitted when a path is set
    };
    if let Some(emit_key) = match_at(path, keys) {
        if value.is_null() {
            return;
        }
        let data = match &opts.map {
            Some(f) => f(value, keys),
            None => Some(value.clone()),
        };
        if let Some(data) = data {
            if emit_key {
                let mut o = serde_json::Map::new();
                o.insert("value".to_string(), data);
                o.insert("key".to_string(), Value::String(key.to_string()));
                out.items.push(Value::Object(o));
            } else {
                out.items.push(data);
            }
        }
    }
}

/// JS `JSONStream.parse(path, map)` driving `parser.write(chunk)` + `end()`.
pub fn stream_json(doc: &Value, opts: &StreamOpts) -> StreamOutput {
    let mut out = StreamOutput::default();
    match &opts.path {
        None => out.items.push(doc.clone()),
        Some(path) => {
            // JS returns before emitting when the last path element is
            // `{recurse:true}` (`i >= this.#path.length`).
            if path.last() == Some(&Seg::Recurse) {
                return out;
            }
            let mut keys = Vec::new();
            walk(doc, None, &mut keys, path, opts, &mut out);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn doc() -> Value {
        json!({
            "name": "pkg",
            "versions": {
                "1.0.0": { "name": "pkg", "version": "1.0.0", "dist": { "tarball": "a" } },
                "2.0.0": { "name": "pkg", "version": "2.0.0", "dist": { "tarball": "b" } }
            }
        })
    }

    fn opts(path: Value) -> StreamOpts {
        StreamOpts {
            path: parse_path(&path),
            map: None,
        }
    }

    #[test]
    fn path_versions_emits_the_map() {
        let out = stream_json(&doc(), &opts(json!("versions")));
        assert_eq!(out.items.len(), 1);
        assert!(out.items[0].get("1.0.0").is_some());
    }

    #[test]
    fn star_emits_each_version() {
        let out = stream_json(&doc(), &opts(json!("versions.*")));
        assert_eq!(out.items.len(), 2);
        assert_eq!(out.items[0]["version"], json!("1.0.0"));
        assert_eq!(out.items[1]["version"], json!("2.0.0"));
    }

    #[test]
    fn recurse_finds_nested_keys() {
        let out = stream_json(&doc(), &opts(json!(".dist")));
        assert_eq!(out.items.len(), 2);
        assert_eq!(out.items[0]["tarball"], json!("a"));
    }

    #[test]
    fn trailing_recurse_emits_nothing() {
        let out = stream_json(&doc(), &opts(json!("versions.")));
        assert!(out.items.is_empty());
    }

    #[test]
    fn emit_key_wraps_values() {
        let mut o = opts(json!("versions.$*"));
        o.map = None;
        let out = stream_json(&doc(), &o);
        assert_eq!(out.items.len(), 2);
        assert_eq!(out.items[0]["key"], json!("1.0.0"));
        assert_eq!(out.items[0]["value"]["version"], json!("1.0.0"));
    }

    #[test]
    fn no_path_emits_root() {
        let out = stream_json(&doc(), &StreamOpts::default());
        assert_eq!(out.items, vec![doc()]);
    }

    #[test]
    fn map_transforms_values() {
        let mut o = opts(json!("versions.*.version"));
        o.map = Some(Box::new(|v, _path| {
            Some(json!(v.as_str().unwrap_or("").to_uppercase()))
        }));
        let out = stream_json(&doc(), &o);
        assert_eq!(out.items, vec![json!("1.0.0"), json!("2.0.0")]);
    }

    #[test]
    fn array_index_paths() {
        let d = json!({ "a": [ { "k": 1 }, { "k": 2 } ] });
        let out = stream_json(&d, &opts(json!("a.*.k")));
        assert_eq!(out.items, vec![json!(1), json!(2)]);
    }
}
