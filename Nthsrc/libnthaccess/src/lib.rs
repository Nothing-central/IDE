//! libnthaccess — port of libnpmaccess (`lib/index.js`).
//!
//! NEW CRATE. Name follows the locked convention (libnpm<x> -> libnth<x>).
//!
//! FLAG (`npa`): `npar` uses libnthnpkgarg instead of npm-package-arg; the
//! check is the same (`spec.registry` must be truthy, else "must use package
//! name only").
//!
//! FLAG (`opts`): JS spreads the whole fetch opts bag into each request.
//! `FetchOpts` is that bag here. The `spec` passed alongside it in JS is
//! carried as `spec_scope` / `spec_display`, which are what npm-registry-fetch
//! reads off a spec (scope for registry selection, toString for pkgids).
//!
//! FLAG (`return`): the setters return `true` in JS after an ignored body;
//! here they return `Ok(())` — same information, and `ignore_body` is still set
//! so the response body is not read.

use libnthfetch::{FetchError, FetchOpts};
use libnthnpkgarg::{npa, NpaError, Spec};
use percent_encoding::{utf8_percent_encode, AsciiSet, NON_ALPHANUMERIC};
use serde_json::Value;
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

#[derive(Debug)]
pub enum AccessError {
    Npa(NpaError),
    Fetch(FetchError),
    /// `throw new Error(...)` with no code
    Plain(String),
}

impl fmt::Display for AccessError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            AccessError::Npa(e) => write!(f, "{e}"),
            AccessError::Fetch(e) => write!(f, "{e}"),
            AccessError::Plain(e) => write!(f, "{e}"),
        }
    }
}

impl std::error::Error for AccessError {}

impl From<NpaError> for AccessError {
    fn from(e: NpaError) -> Self {
        AccessError::Npa(e)
    }
}

impl From<FetchError> for AccessError {
    fn from(e: FetchError) -> Self {
        AccessError::Fetch(e)
    }
}

fn plain(message: impl Into<String>) -> AccessError {
    AccessError::Plain(message.into())
}

/// JS `npar(spec)`.
fn npar(spec: &str) -> Result<Spec, AccessError> {
    let spec = npa(spec, None)?;
    if spec.registry != Some(true) {
        return Err(plain("must use package name only"));
    }
    Ok(spec)
}

/// JS `parseTeam(scopeTeam)` — `[scope, team]` from `scopeTeam.slice(slice)`,
/// each `encodeURIComponent`'d. `team` is `None` when there is no ':'.
fn parse_team(scope_team: &str) -> (String, Option<String>) {
    let slice = if scope_team.starts_with('@') { 1 } else { 0 };
    let rest = scope_team.get(slice..).unwrap_or(scope_team);
    let mut parts = rest.split(':').map(eu);
    let scope = parts.next().unwrap_or_default();
    let team = parts.next();
    (scope, team)
}

/// JS `getPackages(scopeTeam, opts)`.
pub async fn get_packages(scope_team: &str, opts: &FetchOpts) -> Result<Value, AccessError> {
    let (scope, team) = parse_team(scope_team);

    let mut uri = match &team {
        Some(team) => format!("/-/team/{scope}/{team}/package"),
        None => format!("/-/org/{scope}/package"),
    };

    match libnthfetch::json(&uri, opts).await {
        Ok(v) => Ok(v),
        Err(FetchError::Http(err)) if err.code == "E404" => {
            uri = format!("/-/user/{scope}/package");
            Ok(libnthfetch::json(&uri, opts).await?)
        }
        Err(e) => Err(e.into()),
    }
}

/// The opts JS builds for a package request: `{ ...opts, spec }`.
fn opts_with_spec(opts: &FetchOpts, spec: &Spec) -> FetchOpts {
    let mut o = opts.clone();
    o.spec_scope = spec.scope.clone();
    o.spec_display = Some(spec.to_string_js());
    o
}

/// JS `getCollaborators(pkg, opts)`.
pub async fn get_collaborators(pkg: &str, opts: &FetchOpts) -> Result<Value, AccessError> {
    let spec = npar(pkg)?;
    let uri = format!(
        "/-/package/{}/collaborators",
        spec.escaped_name.clone().unwrap_or_default()
    );
    Ok(libnthfetch::json(&uri, &opts_with_spec(opts, &spec)).await?)
}

/// JS `getVisibility(pkg, opts)`.
pub async fn get_visibility(pkg: &str, opts: &FetchOpts) -> Result<Value, AccessError> {
    let spec = npar(pkg)?;
    let uri = format!(
        "/-/package/{}/visibility",
        spec.escaped_name.clone().unwrap_or_default()
    );
    Ok(libnthfetch::json(&uri, &opts_with_spec(opts, &spec)).await?)
}

/// JS `setAccess(pkg, access, opts)`.
pub async fn set_access(pkg: &str, access: &str, opts: &FetchOpts) -> Result<(), AccessError> {
    let spec = npar(pkg)?;
    let uri = format!(
        "/-/package/{}/access",
        spec.escaped_name.clone().unwrap_or_default()
    );

    let mut o = opts_with_spec(opts, &spec);
    o.method = Some("POST".to_string());
    o.body = libnthfetch::FetchBody::Json(serde_json::json!({ "access": access }));
    o.ignore_body = true;

    libnthfetch::reg_fetch(&uri, &o).await?;
    Ok(())
}

/// JS `setMfa(pkg, level, opts)`.
pub async fn set_mfa(pkg: &str, level: &str, opts: &FetchOpts) -> Result<(), AccessError> {
    let spec = npar(pkg)?;

    let body = match level {
        "none" => serde_json::json!({ "publish_requires_tfa": false }),
        "publish" => {
            // tfa is required, automation tokens cannot override tfa
            serde_json::json!({
                "publish_requires_tfa": true,
                "automation_token_overrides_tfa": false,
            })
        }
        "automation" => {
            // tfa is required, automation tokens can override tfa
            serde_json::json!({
                "publish_requires_tfa": true,
                "automation_token_overrides_tfa": true,
            })
        }
        other => return Err(plain(format!("Invalid mfa setting {other}"))),
    };

    let uri = format!(
        "/-/package/{}/access",
        spec.escaped_name.clone().unwrap_or_default()
    );

    let mut o = opts_with_spec(opts, &spec);
    o.method = Some("POST".to_string());
    o.body = libnthfetch::FetchBody::Json(body);
    o.ignore_body = true;

    libnthfetch::reg_fetch(&uri, &o).await?;
    Ok(())
}

/// JS `setPermissions(scopeTeam, pkg, permissions, opts)`.
pub async fn set_permissions(
    scope_team: &str,
    pkg: &str,
    permissions: &str,
    opts: &FetchOpts,
) -> Result<(), AccessError> {
    let spec = npar(pkg)?;
    let (scope, team) = parse_team(scope_team);
    let team = match team {
        Some(t) if !scope.is_empty() && !t.is_empty() => t,
        _ => return Err(plain("team must be in format `scope:team`")),
    };

    let uri = format!("/-/team/{scope}/{team}/package");
    let mut o = opts_with_spec(opts, &spec);
    o.method = Some("PUT".to_string());
    o.body = libnthfetch::FetchBody::Json(serde_json::json!({
        "package": spec.name.clone(),
        "permissions": permissions,
    }));
    o.scope = Some(scope);
    o.ignore_body = true;

    libnthfetch::reg_fetch(&uri, &o).await?;
    Ok(())
}

/// JS `removePermissions(scopeTeam, pkg, opts)`.
pub async fn remove_permissions(
    scope_team: &str,
    pkg: &str,
    opts: &FetchOpts,
) -> Result<(), AccessError> {
    let spec = npar(pkg)?;
    let (scope, team) = parse_team(scope_team);
    let team = team.unwrap_or_default();

    let uri = format!("/-/team/{scope}/{team}/package");
    let mut o = opts_with_spec(opts, &spec);
    o.method = Some("DELETE".to_string());
    o.body = libnthfetch::FetchBody::Json(serde_json::json!({ "package": spec.name.clone() }));
    o.ignore_body = true;

    libnthfetch::reg_fetch(&uri, &o).await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn team_parsing() {
        assert_eq!(
            parse_team("@scope:team"),
            ("scope".to_string(), Some("team".to_string()))
        );
        assert_eq!(
            parse_team("scope:team"),
            ("scope".to_string(), Some("team".to_string()))
        );
        assert_eq!(parse_team("@scope"), ("scope".to_string(), None));
        // encodeURIComponent on each part
        assert_eq!(
            parse_team("@a b:c/d"),
            ("a%20b".to_string(), Some("c%2Fd".to_string()))
        );
    }

    #[test]
    fn npar_rejects_non_registry_specs() {
        assert!(npar("foo").is_ok());
        let err = npar("git+https://x/y.git").unwrap_err();
        assert_eq!(err.to_string(), "must use package name only");
    }
}
