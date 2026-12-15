//! libnthfetch — auth.rs
//! Port of npm-registry-fetch `lib/auth.js`.
//!
//! FLAG (`npa`): `getRegistry` in JS calls npm-package-arg on `opts.spec` and
//! looks at `spec.scope` / `subSpec.scope`. npm-package-arg is not ported yet,
//! so the caller supplies the already-derived scope as `FetchOpts::spec_scope`.
//! It is normalized to a leading `@` here, which npa's scope always has.
//!
//! FLAG (`opts` object): JS indexes `opts` with computed keys like
//! `//registry.npmjs.org/:_authToken`. `FetchOpts::config` is that flat map.
//! `forceAuth` is `FetchOpts::force_auth`.
//!
//! FLAG: when `regKey` is `false`, JS still builds key names from it
//! (`"false:_authToken"`). Those are read here as "no value", since no real
//! config maps that string.

use crate::FetchOpts;
use base64::Engine;
use std::collections::HashMap;
use std::fmt;
use std::io::ErrorKind;

#[derive(Debug)]
pub enum AuthError {
    /// JS `throw new Error('URI is required')` (no code).
    UriRequired,
    BadUri(url::ParseError),
    /// A cert/key read error other than ENOENT. JS rethrows the fs error.
    Io(String),
}

impl fmt::Display for AuthError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            AuthError::UriRequired => write!(f, "URI is required"),
            AuthError::BadUri(e) => write!(f, "{e}"),
            AuthError::Io(e) => write!(f, "{e}"),
        }
    }
}

impl std::error::Error for AuthError {}

/// JS `class Auth`.
#[derive(Debug, Clone, Default)]
pub struct Auth {
    /// same as regKey but only present for scoped auth
    pub scope_auth_key: Option<String>,
    /// JS `false` when no auth key matched -> `None`.
    pub reg_key: Option<String>,
    /// `_authToken` | `_auth` | `username` | `certfile`
    pub auth_key: Option<String>,
    pub token: Option<String>,
    pub auth: Option<String>,
    pub is_basic_auth: bool,
    pub cert: Option<String>,
    pub key: Option<String>,
}

/// JS: `opts[`${regKey}:${suffix}`]`
fn cfg(config: &HashMap<String, String>, reg_key: &str, suffix: &str) -> Option<String> {
    config.get(&format!("{reg_key}{suffix}")).cloned()
}

fn truthy(v: &Option<String>) -> bool {
    v.as_deref().is_some_and(|s| !s.is_empty())
}

/// JS `hasAuth(regKey, opts)` — returns the auth config key, or `None`.
fn has_auth(reg_key: &str, config: &HashMap<String, String>) -> Option<&'static str> {
    if truthy(&cfg(config, reg_key, ":_authToken")) {
        return Some("_authToken");
    }
    if truthy(&cfg(config, reg_key, ":_auth")) {
        return Some("_auth");
    }
    if truthy(&cfg(config, reg_key, ":username")) && truthy(&cfg(config, reg_key, ":_password")) {
        return Some("username");
    }
    if truthy(&cfg(config, reg_key, ":certfile")) && truthy(&cfg(config, reg_key, ":keyfile")) {
        return Some("certfile");
    }
    None
}

/// JS `regFromURI(uri, opts)`.
/// Returns `(regKey, authKey)` with `regKey = None` for JS `false`.
fn reg_from_uri(
    uri: &str,
    config: &HashMap<String, String>,
) -> Result<(Option<String>, Option<String>), AuthError> {
    let parsed = url::Url::parse(uri).map_err(AuthError::BadUri)?;
    let host = match parsed.port() {
        Some(p) => format!("{}:{}", parsed.host_str().unwrap_or(""), p),
        None => parsed.host_str().unwrap_or("").to_string(),
    };
    let mut reg_key = format!("//{host}{}", parsed.path());

    // We walk up the "path" until we're left with just //<host>[:<port>],
    // stopping when we reach '//'.
    while reg_key.len() > 2 {
        if let Some(auth_key) = has_auth(&reg_key, config) {
            return Ok((Some(reg_key), Some(auth_key.to_string())));
        }

        // JS: regKey.replace(/([^/]+|\/)$/, '')
        // removes the last segment, keeping the slash before it; a trailing
        // slash is removed on its own.
        reg_key = if let Some(stripped) = reg_key.strip_suffix('/') {
            stripped.to_string()
        } else {
            match reg_key.rfind('/') {
                Some(i) => reg_key[..=i].to_string(),
                None => String::new(),
            }
        };
    }
    Ok((None, None))
}

fn host_of(u: &str) -> Result<String, AuthError> {
    let parsed = url::Url::parse(u).map_err(AuthError::BadUri)?;
    Ok(match parsed.port() {
        Some(p) => format!("{}:{}", parsed.host_str().unwrap_or(""), p),
        None => parsed.host_str().unwrap_or("").to_string(),
    })
}

/// JS `sameHost(a, b)` — compares `URL.host` (hostname plus port).
fn same_host(a: &str, b: &str) -> Result<bool, AuthError> {
    Ok(host_of(a)? == host_of(b)?)
}

/// JS `getRegistry(opts)`.
fn get_registry(opts: &FetchOpts) -> Option<String> {
    let scope_reg = opts.spec_scope.as_deref().and_then(|scope| {
        let with_at = if scope.starts_with('@') {
            scope.to_string()
        } else {
            format!("@{scope}")
        };
        opts.config.get(&format!("{with_at}:registry")).cloned()
    });
    scope_reg.or_else(|| opts.registry.clone())
}

fn maybe_read_file(file: &str) -> Result<Option<String>, AuthError> {
    match std::fs::read_to_string(file) {
        Ok(s) => Ok(Some(s)),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(None),
        Err(e) => Err(AuthError::Io(e.to_string())),
    }
}

/// JS `class Auth`'s constructor body.
#[allow(clippy::too_many_arguments)]
fn build_auth(
    scope_auth_key: Option<String>,
    reg_key: Option<String>,
    auth_key: Option<String>,
    token: Option<String>,
    auth: Option<String>,
    username: Option<String>,
    password: Option<String>,
    certfile: Option<String>,
    keyfile: Option<String>,
) -> Result<Auth, AuthError> {
    let mut out = Auth {
        scope_auth_key,
        reg_key,
        auth_key,
        ..Default::default()
    };

    if truthy(&token) {
        out.token = token;
    } else if truthy(&auth) {
        out.auth = auth;
    } else if truthy(&username) && truthy(&password) {
        let password = password.unwrap();
        // JS: Buffer.from(password, 'base64').toString('utf8')
        // FLAG: `decode` rejects invalid base64 where Buffer silently skips
        // invalid characters; on failure the raw string is used instead.
        let decoded = base64::engine::general_purpose::STANDARD
            .decode(password.as_bytes())
            .ok()
            .and_then(|b| String::from_utf8(b).ok())
            .unwrap_or(password);
        let combined = format!("{}:{}", username.unwrap(), decoded);
        out.auth = Some(base64::engine::general_purpose::STANDARD.encode(combined.as_bytes()));
        out.is_basic_auth = true;
    }

    // mTLS may be used in conjunction with another auth method above
    if let (Some(certfile), Some(keyfile)) = (certfile, keyfile) {
        let cert = maybe_read_file(&certfile)?;
        let key = maybe_read_file(&keyfile)?;
        if cert.is_some() && key.is_some() {
            out.cert = cert;
            out.key = key;
        }
    }

    Ok(out)
}

/// JS `getAuth(uri, opts = {})`.
pub fn get_auth(uri: &str, opts: &FetchOpts) -> Result<Auth, AuthError> {
    if uri.is_empty() {
        return Err(AuthError::UriRequired);
    }

    let force = opts.force_auth.as_ref();
    let search_map = force.unwrap_or(&opts.config);
    let (reg_key, auth_key) = reg_from_uri(uri, search_map)?;

    // we are only allowed to use what's in forceAuth if specified
    if let Some(force) = force {
        if reg_key.is_none() {
            let f = |k: &str| force.get(k).cloned();
            return build_auth(
                None,
                None,
                None,
                f("_authToken").or_else(|| f("token")),
                f("_auth").or_else(|| f("auth")),
                f("username"),
                f("_password").or_else(|| f("password")),
                f("certfile"),
                f("keyfile"),
            );
        }
    }

    // no auth for this URI, but might have it for the registry
    if reg_key.is_none() {
        let registry = get_registry(opts);
        if let Some(registry) = registry.as_deref() {
            if registry != uri && same_host(uri, registry)? {
                return get_auth(registry, opts);
            }
        }

        if registry != opts.registry {
            // If making a tarball request to a different base URI than the
            // registry where we logged in, but the same auth SHOULD be sent to
            // that artifact host, then we track where it was coming in from,
            // and warn the user if we get a 4xx error on it.
            let registry = registry.unwrap_or_default();
            let (scope_auth_key, auth_key) = reg_from_uri(&registry, &opts.config)?;
            return build_auth(
                scope_auth_key.clone(),
                scope_auth_key,
                auth_key,
                None,
                None,
                None,
                None,
                None,
                None,
            );
        }
    }

    // FLAG: JS reads these from `opts` (not forceAuth) at this point.
    // `reg_key` is moved into `build_auth` below; the closure reads a clone.
    let reg_key_for_read = reg_key.clone();
    let read = |suffix: &str| match reg_key_for_read.as_deref() {
        Some(k) => cfg(&opts.config, k, suffix),
        None => None,
    };

    build_auth(
        None,
        reg_key,
        auth_key,
        read(":_authToken"),
        read(":_auth"),
        read(":username"),
        read(":_password"),
        read(":certfile"),
        read(":keyfile"),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn opts_with(pairs: &[(&str, &str)]) -> FetchOpts {
        FetchOpts {
            config: pairs
                .iter()
                .map(|(k, v)| (k.to_string(), v.to_string()))
                .collect(),
            ..Default::default()
        }
    }

    #[test]
    fn walks_up_to_registry_root() {
        let o = opts_with(&[("//registry.npmjs.org/:_authToken".into(), "tok".into())]);
        let a = get_auth("https://registry.npmjs.org/@scope%2fpkg", &o).unwrap();
        assert_eq!(a.token.as_deref(), Some("tok"));
        assert_eq!(a.reg_key.as_deref(), Some("//registry.npmjs.org/"));
        assert_eq!(a.auth_key.as_deref(), Some("_authToken"));
    }

    #[test]
    fn path_scoped_auth_wins() {
        let o = opts_with(&[
            ("//registry.npmjs.org/:_authToken", "root".into()),
            ("//registry.npmjs.org/org/:_authToken", "org".into()),
        ]);
        let a = get_auth("https://registry.npmjs.org/org/pkg", &o).unwrap();
        assert_eq!(a.token.as_deref(), Some("org"));
        assert_eq!(a.reg_key.as_deref(), Some("//registry.npmjs.org/org/"));
    }

    #[test]
    fn basic_auth_from_base64_password() {
        let password = base64::engine::general_purpose::STANDARD.encode("secret");
        let o = opts_with(&[
            ("//r/:_authToken", "".into()),
            ("//r/:username", "u".into()),
            ("//r/:_password", password.as_str()),
        ]);
        let a = get_auth("https://r/x", &o).unwrap();
        assert!(a.is_basic_auth);
        let expected = base64::engine::general_purpose::STANDARD.encode("u:secret");
        assert_eq!(a.auth.as_deref(), Some(expected.as_str()));
    }

    #[test]
    fn force_auth_without_registry_key() {
        let mut force = HashMap::new();
        force.insert("_authToken".to_string(), "forced".to_string());
        let o = FetchOpts {
            force_auth: Some(force),
            ..Default::default()
        };
        let a = get_auth("https://unknown.example/x", &o).unwrap();
        assert_eq!(a.token.as_deref(), Some("forced"));
        assert_eq!(a.reg_key, None);
    }

    #[test]
    fn empty_uri_errors() {
        assert!(matches!(
            get_auth("", &FetchOpts::default()),
            Err(AuthError::UriRequired)
        ));
    }

    #[test]
    fn scoped_registry_resolves_through_registry_auth() {
        let o = FetchOpts {
            spec_scope: Some("@myscope".into()),
            config: [
                (
                    "@myscope:registry".to_string(),
                    "https://npm.myscope.com/".to_string(),
                ),
                (
                    "//npm.myscope.com/:_authToken".to_string(),
                    "scoped".to_string(),
                ),
            ]
            .into_iter()
            .collect(),
            ..Default::default()
        };
        let a = get_auth("https://npm.myscope.com/x", &o).unwrap();
        assert_eq!(a.token.as_deref(), Some("scoped"));
    }
}
