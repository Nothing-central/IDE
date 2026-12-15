//! libnthhostedgit — from_url.rs
//! Port of hosted-git-info `lib/from-url.js`.
//!
//! JS:
//!   module.exports = (giturl, opts, { gitHosts, protocols }) => { ... }
//! The third argument is destructured here into `Hosts` + `protocols`.
//!
//! FLAG (signature): JS appends `opts` to the returned tuple
//! (`[host, user, auth, project, committish, default, opts]`); here the caller
//! already owns `opts` (lib.rs's `from_url`), so it is not threaded through.
//! Nothing in this file reads it.
//!
//! FLAG (index units): the JS shorthand test uses `indexOf`, which counts
//! UTF-16 code units, and compares those indexes with each other. This file
//! uses byte offsets. Every index comes from an ASCII character (`#`, `/`,
//! `:`, `@`) and is only compared against other such indexes, so the ordering
//! is identical. `arg[firstHash - 1]` is handled as a char, not a code unit:
//! a non-ASCII code point before `#` is `!== '/'` in both.
//!
//! FLAG (whitespace): JS `\s` and Rust `char::is_whitespace` are different
//! sets (JS `\s` includes U+FEFF and excludes U+0085; Rust is the Unicode
//! White_Space property). `is_js_whitespace` below is the JS set.

use crate::hosts::Host;
use crate::parse_url::parse_url;
use percent_encoding::percent_decode_str;
use std::collections::HashMap;

/// `GitHost.#protocols` entries / the `protocols` object argument.
/// JS shape: `{ 'git+ssh:': { name: 'sshurl' }, 'git:': { auth: true }, ... }`.
/// `name` is optional in JS; `None` is `undefined`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Protocol {
    pub name: Option<String>,
    pub auth: bool,
}

/// `{ gitHosts, protocols }` — gitHosts is `{ byShortcut, byDomain, ...hosts }`.
/// The host objects live under their name, so `hosts` is the name -> Host map.
pub struct Hosts<'a> {
    pub by_shortcut: &'a HashMap<String, String>,
    pub by_domain: &'a HashMap<String, String>,
    pub hosts: &'a HashMap<String, &'static Host>,
}

/// The tuple from-url.js returns, minus `opts`.
#[derive(Debug, Clone)]
pub struct FromUrlResult {
    /// JS `gitHostName` — the registry key ("github", ...).
    pub host_name: String,
    /// JS `gitHosts[gitHostName]`.
    pub host: &'static Host,
    pub user: Option<String>,
    pub auth: Option<String>,
    pub project: String,
    /// JS normally always sets this (`decodeURIComponent(committish)`), so
    /// `None` is rare — see the `undefined` quirk in the non-shortcut branch.
    pub committish: Option<String>,
    /// JS `defaultRepresentation`.
    pub default_representation: Option<String>,
}

/// JS `\s` — the set used by `/\s/.exec(arg)`.
fn is_js_whitespace(c: char) -> bool {
    matches!(
        c,
        '\t' | '\n' | '\u{000b}' | '\u{000c}' | '\r' | ' ' | '\u{00a0}' | '\u{1680}' | '\u{2000}'
            ..='\u{200a}'
                | '\u{2028}'
                | '\u{2029}'
                | '\u{202f}'
                | '\u{205f}'
                | '\u{3000}'
                | '\u{feff}'
    )
}

/// JS `decodeURIComponent`.
///
/// FLAG: returns `None` where JS throws `URIError`, which from-url.js catches
/// and turns into `undefined` (so this matches the *observable* behavior).
/// The explicit hex pre-check covers `decodeURIComponent('%')` /
/// `decodeURIComponent('%zz')`, which throw in JS but which the
/// `percent-encoding` crate would pass through unchanged. Malformed UTF-8
/// (lone surrogates, overlongs) fails `decode_utf8`, also a URIError in JS.
fn decode_uri_component(s: &str) -> Option<String> {
    let bytes = s.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' {
            let hex = bytes.get(i + 1..i + 3)?;
            if !hex.iter().all(u8::is_ascii_hexdigit) {
                return None;
            }
            i += 3;
        } else {
            i += 1;
        }
    }
    percent_decode_str(s)
        .decode_utf8()
        .ok()
        .map(|c| c.into_owned())
}

/// JS:
///   const isGitHubShorthand = (arg) => { ... }
/// Private in JS too (not exported).
fn is_github_shorthand(arg: &str) -> bool {
    let idx = |needle: char| arg.find(needle).map(|i| i as isize).unwrap_or(-1);

    let first_hash = idx('#');
    let first_slash = idx('/');
    let second_slash = if first_slash >= 0 {
        let from = first_slash as usize + 1;
        arg[from..]
            .find('/')
            .map(|i| i as isize + from as isize)
            .unwrap_or(-1)
    } else {
        -1
    };
    let first_colon = idx(':');
    let first_space = arg
        .char_indices()
        .find(|(_, c)| is_js_whitespace(*c))
        .map(|(i, _)| i as isize);
    let first_at = idx('@');

    let space_only_after_hash =
        first_space.is_none() || (first_hash > -1 && first_space.unwrap() > first_hash);
    let at_only_after_hash = first_at == -1 || (first_hash > -1 && first_at > first_hash);
    let colon_only_after_hash = first_colon == -1 || (first_hash > -1 && first_colon > first_hash);
    let second_slash_only_after_hash =
        second_slash == -1 || (first_hash > -1 && second_slash > first_hash);
    let has_slash = first_slash > 0;

    // JS: firstHash > -1 ? arg[firstHash - 1] !== '/' : !arg.endsWith('/')
    // For firstHash === 0, arg[-1] is undefined -> true.
    let does_not_end_with_slash = if first_hash > -1 {
        first_hash == 0 || arg[..first_hash as usize].chars().next_back() != Some('/')
    } else {
        !arg.ends_with('/')
    };
    let does_not_start_with_dot = !arg.starts_with('.');

    space_only_after_hash
        && has_slash
        && does_not_end_with_slash
        && does_not_start_with_dot
        && at_only_after_hash
        && colon_only_after_hash
        && second_slash_only_after_hash
}

/// Port of the module body.
///
/// FLAG: JS `return` with no value is `None` here. `opts` is not a parameter —
/// see the file header.
pub fn from_url(
    giturl: &str,
    hosts: &Hosts<'_>,
    protocols: &HashMap<String, Protocol>,
) -> Option<FromUrlResult> {
    // if (!giturl) return
    if giturl.is_empty() {
        return None;
    }

    let corrected = if is_github_shorthand(giturl) {
        format!("github:{giturl}")
    } else {
        giturl.to_string()
    };

    let parsed = parse_url(&corrected, Some(protocols))?;

    // JS `parsed.protocol` includes the colon; `Url::scheme()` does not.
    let protocol = format!("{}:", parsed.scheme());

    let git_host_shortcut = hosts.by_shortcut.get(&protocol).cloned();

    let hostname = parsed.host_str().unwrap_or("");
    let hostname = hostname.strip_prefix("www.").unwrap_or(hostname);
    let git_host_domain = hosts.by_domain.get(hostname).cloned();

    let git_host_name = git_host_shortcut.clone().or(git_host_domain)?;
    // FLAG: JS would reach `gitHostInfo.protocols` on `undefined` and throw if
    // a registry key has no host object; `None` here.
    let git_host_info: &'static Host = *hosts.hosts.get(&git_host_name)?;

    let mut auth = None;
    if protocols.get(&protocol).map(|p| p.auth).unwrap_or(false)
        && (!parsed.username().is_empty() || parsed.password().is_some_and(|p| !p.is_empty()))
    {
        let password = match parsed.password() {
            Some(p) if !p.is_empty() => format!(":{p}"),
            _ => String::new(),
        };
        auth = Some(format!("{}{}", parsed.username(), password));
    }

    let user: Option<String>;
    let mut project: String;
    let committish: Option<String>;
    let default_representation: Option<String>;

    if git_host_shortcut.is_some() {
        let pathname = parsed.path();
        let pathname = pathname.strip_prefix('/').unwrap_or(pathname);
        // we ignore auth for shortcuts, so just trim it out
        let pathname = match pathname.find('@') {
            Some(i) => &pathname[i + 1..],
            None => pathname,
        };

        match pathname.rfind('/') {
            Some(i) => {
                let u = decode_uri_component(&pathname[..i])?;
                // we want nulls only, never empty strings
                user = if u.is_empty() { None } else { Some(u) };
                project = decode_uri_component(&pathname[i + 1..])?;
            }
            None => {
                user = None;
                project = decode_uri_component(pathname)?;
            }
        }

        // Assignment, not a shadowing `let`: the final result is built outside
        // this block, so a shadow would leave the outer binding conditionally
        // moved.
        if let Some(p) = project.strip_suffix(".git") {
            project = p.to_string();
        }

        committish = match parsed.fragment() {
            Some(h) if !h.is_empty() => Some(decode_uri_component(h)?),
            _ => None,
        };

        default_representation = Some("shortcut".to_string());
    } else {
        if !git_host_info.protocols.contains(&protocol.as_str()) {
            return None;
        }

        let segments = (git_host_info.extract)(&parsed)?;

        user = match segments.user {
            Some(u) => Some(decode_uri_component(&u)?),
            None => None,
        };
        project = decode_uri_component(&segments.project)?;
        // FLAG (kept): `decodeURIComponent(undefined)` is the string
        // "undefined" in JS, and from-url.js calls it unconditionally. That is
        // visible for e.g. `https://github.com/u/p/tree`, so it is reproduced.
        committish = Some(decode_uri_component(
            segments.committish.as_deref().unwrap_or("undefined"),
        )?);
        default_representation = protocols
            .get(&protocol)
            .and_then(|p| p.name.clone())
            .or_else(|| Some(parsed.scheme().to_string()));
    }

    Some(FromUrlResult {
        host_name: git_host_name,
        host: git_host_info,
        user,
        auth,
        project,
        committish,
        default_representation,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hosts::HOSTS;

    fn protocols() -> HashMap<String, Protocol> {
        [
            (
                "git+ssh:",
                Protocol {
                    name: Some("sshurl".into()),
                    auth: false,
                },
            ),
            (
                "ssh:",
                Protocol {
                    name: Some("sshurl".into()),
                    auth: false,
                },
            ),
            (
                "git+https:",
                Protocol {
                    name: Some("https".into()),
                    auth: true,
                },
            ),
            (
                "git:",
                Protocol {
                    name: None,
                    auth: true,
                },
            ),
            (
                "http:",
                Protocol {
                    name: None,
                    auth: true,
                },
            ),
            (
                "https:",
                Protocol {
                    name: None,
                    auth: true,
                },
            ),
            (
                "git+http:",
                Protocol {
                    name: None,
                    auth: true,
                },
            ),
        ]
        .into_iter()
        .map(|(k, v)| (k.to_string(), v))
        .chain(["github", "bitbucket", "gitlab", "gist", "sourcehut"].into_iter().map(|name| {
            // `addHost` registers `<name>:` in protocols as well as byShortcut
            (
                format!("{name}:"),
                Protocol {
                    name: Some(name.to_string()),
                    auth: false,
                },
            )
        }))
        .collect()
    }

    fn hosts() -> (
        HashMap<String, String>,
        HashMap<String, String>,
        HashMap<String, &'static Host>,
    ) {
        let mut by_shortcut = HashMap::new();
        let mut by_domain = HashMap::new();
        let mut map = HashMap::new();
        for (name, host) in HOSTS.iter() {
            by_shortcut.insert(format!("{name}:"), name.to_string());
            by_domain.insert(host.domain.to_string(), name.to_string());
            map.insert(name.to_string(), host);
        }
        (by_shortcut, by_domain, map)
    }

    #[test]
    fn shorthand_detection() {
        assert!(is_github_shorthand("npm/cli"));
        assert!(is_github_shorthand("npm/cli#semver:^1"));
        assert!(!is_github_shorthand("@scope/pkg"));
        assert!(!is_github_shorthand("usr/repo/path"));
        assert!(!is_github_shorthand("git@github.com:npm/cli.git"));
        assert!(!is_github_shorthand("/abs/path"));
        assert!(!is_github_shorthand("./rel"));
        assert!(!is_github_shorthand("npm/cli/"));
    }

    #[test]
    fn shortcut_input() {
        let (s, d, h) = hosts();
        let p = protocols();
        let r = from_url(
            "npm/cli#v1",
            &Hosts {
                by_shortcut: &s,
                by_domain: &d,
                hosts: &h,
            },
            &p,
        )
        .unwrap();
        assert_eq!(r.host_name, "github");
        assert_eq!(r.user.as_deref(), Some("npm"));
        assert_eq!(r.project, "cli");
        assert_eq!(r.committish.as_deref(), Some("v1"));
        assert_eq!(r.default_representation.as_deref(), Some("shortcut"));
    }

    #[test]
    fn https_and_scp() {
        let (s, d, h) = hosts();
        let p = protocols();
        let hosts = Hosts {
            by_shortcut: &s,
            by_domain: &d,
            hosts: &h,
        };

        let r = from_url("https://github.com/npm/cli.git", &hosts, &p).unwrap();
        assert_eq!(r.project, "cli");
        assert_eq!(r.default_representation.as_deref(), Some("https"));

        let r = from_url("git@github.com:npm/cli.git", &hosts, &p).unwrap();
        assert_eq!(r.user.as_deref(), Some("npm"));
        assert_eq!(r.project, "cli");
        // JS `decodeURIComponent(parsed.hash.slice(1))` is the empty string
        assert_eq!(r.committish.as_deref(), Some(""));
    }

    #[test]
    fn auth_only_for_auth_protocols() {
        let (s, d, h) = hosts();
        let p = protocols();
        let hosts = Hosts {
            by_shortcut: &s,
            by_domain: &d,
            hosts: &h,
        };
        let r = from_url("https://u:p@github.com/npm/cli.git", &hosts, &p).unwrap();
        assert_eq!(r.auth.as_deref(), Some("u:p"));
        let r = from_url("git+ssh://git@github.com/npm/cli.git", &hosts, &p).unwrap();
        assert_eq!(r.auth, None);
    }

    #[test]
    fn unknown_host_is_none() {
        let (s, d, h) = hosts();
        let p = protocols();
        let r = from_url(
            "https://example.com/a/b.git",
            &Hosts {
                by_shortcut: &s,
                by_domain: &d,
                hosts: &h,
            },
            &p,
        );
        assert!(r.is_none());
    }

    #[test]
    fn undefined_committish_quirk() {
        let (s, d, h) = hosts();
        let p = protocols();
        let r = from_url(
            "https://github.com/npm/cli/tree",
            &Hosts {
                by_shortcut: &s,
                by_domain: &d,
                hosts: &h,
            },
            &p,
        )
        .unwrap();
        assert_eq!(r.committish.as_deref(), Some("undefined"));
    }
}
