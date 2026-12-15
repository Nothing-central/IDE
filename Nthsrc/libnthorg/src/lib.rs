//! libnthorg — port of libnpmorg (`lib/index.js`).
//!
//! NEW CRATE. Name follows the locked convention (libnpm<x> -> libnth<x>).
//!
//! FLAG (`aproba`): JS calls `validate('SSSO|SSZO', [...])` / `validate('SO',
//! [...])`. aproba is not ported; Rust's argument types enforce the same
//! constraints (all arguments are `&str`, `opts` is a `&FetchOpts`).
//!
//! FLAG (`set` overload): JS `cmd.set(org, user, role, opts = {})` treats a
//! non-string `role` as `opts` and leaves role undefined. Rust cannot pass two
//! types for one parameter; call `set(org, user, None, opts)` for that case.
//!
//! FLAG (`ls.stream`): JS returns a minipass stream fed by
//! `npmFetch.json.stream(..., '*', { mapJSON: (value, [key]) => [key, value] })`.
//! libnthfetch's json_stream is already a collected equivalent (see its file
//! header), so `ls_stream` fetches the whole roster and returns its entries in
//! document order. Same entries, no incremental delivery.
//!
//! FLAG (classes): `MembershipDetail` and `Roster` are empty JS classes used
//! only as `Object.assign` targets; here they wrap the response object.

use libnthfetch::{FetchError, FetchOpts};
use percent_encoding::{utf8_percent_encode, AsciiSet, NON_ALPHANUMERIC};
use serde_json::{Map, Value};
use std::fmt;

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

/// JS `user.replace(/^@?/, '')` / `org.replace(/^@?/, '')`.
fn strip_at(s: &str) -> &str {
    s.strip_prefix('@').unwrap_or(s)
}

#[derive(Debug)]
pub enum OrgError {
    Fetch(FetchError),
    /// `throw new Error(...)` with no code
    Plain(String),
}

impl fmt::Display for OrgError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            OrgError::Fetch(e) => write!(f, "{e}"),
            OrgError::Plain(e) => write!(f, "{e}"),
        }
    }
}

impl std::error::Error for OrgError {}

impl From<FetchError> for OrgError {
    fn from(e: FetchError) -> Self {
        OrgError::Fetch(e)
    }
}

/// Membership detail object (`new MembershipDetail()` + the response fields).
#[derive(Debug, Clone, Default)]
pub struct MembershipDetail(pub Map<String, Value>);

/// Org roster (`new Roster()` + every entry of the streamed response).
#[derive(Debug, Clone, Default)]
pub struct Roster(pub Map<String, Value>);

fn detail_from(value: Value) -> MembershipDetail {
    match value {
        Value::Object(m) => MembershipDetail(m),
        _ => MembershipDetail(Map::new()),
    }
}

/// JS `cmd.set(org, user, role, opts = {})`.
pub async fn set(
    org: &str,
    user: &str,
    role: Option<&str>,
    opts: &FetchOpts,
) -> Result<MembershipDetail, OrgError> {
    let user = strip_at(user);
    let org = strip_at(org);

    let mut body = Map::new();
    body.insert("user".to_string(), Value::String(user.to_string()));
    if let Some(role) = role {
        body.insert("role".to_string(), Value::String(role.to_string()));
    }

    let mut o = opts.clone();
    o.method = Some("PUT".to_string());
    o.body = libnthfetch::FetchBody::Json(Value::Object(body));

    let ret = libnthfetch::json(&format!("/-/org/{}/user", eu(org)), &o).await?;
    Ok(detail_from(ret))
}

/// JS `cmd.rm(org, user, opts = {})` — resolves `null`.
pub async fn rm(org: &str, user: &str, opts: &FetchOpts) -> Result<(), OrgError> {
    let user = strip_at(user);
    let org = strip_at(org);

    let mut o = opts.clone();
    o.method = Some("DELETE".to_string());
    o.body = libnthfetch::FetchBody::Json(serde_json::json!({ "user": user }));
    o.ignore_body = true;

    libnthfetch::reg_fetch(&format!("/-/org/{}/user", eu(org)), &o).await?;
    Ok(())
}

/// JS `cmd.ls.stream(org, opts = {})`.
pub async fn ls_stream(org: &str, opts: &FetchOpts) -> Result<Vec<(String, Value)>, OrgError> {
    let org = strip_at(org);
    let uri = format!("/-/org/{}/user", eu(org));

    let value = libnthfetch::json(&uri, opts).await?;
    match value {
        Value::Object(m) => Ok(m.into_iter().collect()),
        // FLAG: JS's JSONStream emits nothing for a non-object root.
        _ => Ok(Vec::new()),
    }
}

/// JS `cmd.ls(org, opts = {})`.
pub async fn ls(org: &str, opts: &FetchOpts) -> Result<Roster, OrgError> {
    let entries = ls_stream(org, opts).await?;
    let mut roster = Map::new();
    for (key, value) in entries {
        roster.insert(key, value);
    }
    Ok(Roster(roster))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scopes_and_orgs_are_unprefixed_and_encoded() {
        assert_eq!(strip_at("@scope"), "scope");
        assert_eq!(strip_at("scope"), "scope");
        assert_eq!(eu("a b/c"), "a%20b%2Fc");
    }

    #[test]
    fn detail_from_non_object_is_empty() {
        assert!(detail_from(Value::Null).0.is_empty());
        assert_eq!(
            detail_from(serde_json::json!({"role": "developer"}))
                .0
                .get("role"),
            Some(&Value::String("developer".to_string()))
        );
    }
}
