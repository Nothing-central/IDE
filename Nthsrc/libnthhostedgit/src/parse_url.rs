//! libnthhostedgit — parse_url.rs
//! Port of hosted-git-info `lib/parse-url.js`.
//!
//! NEW CRATE `libnthhostedgit` (port of hosted-git-info). Needs adding to the
//! root workspace `members`.
//!
//! Cargo deps:
//!   cargo add url
//!
//! JS exports a single function, so this module exposes one: `parse_url`.
//!
//! FLAG (whole file): JS uses the WHATWG `URL` class (Node's `ada`). Rust uses
//! the `url` crate, which also implements the WHATWG URL standard, but they
//! are separate implementations and edge cases could differ. Not verified.
//!
//! FLAG (for the next files, from_url.rs / lib.rs): the returned `Url` has a
//! different API from JS `URL`, and the differences matter there:
//!   - JS `hostname` is `""` when there is no host; Rust `host_str()` is `None`.
//!   - JS `hash` is `"#frag"` (or `""` when absent OR when the fragment is
//!     empty); Rust `fragment()` has no `#` and `Some("")` is possible.
//!   - JS `pathname` / `username` / `password` / `protocol` (`"git+ssh:"` with
//!     the colon) map to `path()` / `username()` / `password()` /
//!     `scheme()` (no colon).
//!
//! INDEXING: JS `indexOf` / `slice` count UTF-16 code units; this file uses
//! byte offsets. Every index here comes from an ASCII character (`:` `@` `#`)
//! and is only compared with other such indexes or used to slice at them, so
//! results are identical.

use std::collections::HashMap;
use url::Url;

/// JS:
///   const lastIndexOfBefore = (str, char, beforeChar) => {
///     const startPosition = str.indexOf(beforeChar)
///     return str.lastIndexOf(char, startPosition > -1 ? startPosition : Infinity)
///   }
/// Last index of `ch` at or before the first `before` (or anywhere, when
/// `before` is absent). `-1` when not found. `ch` is never equal to `before`
/// at any call site, so searching `s[..first_before]` is equivalent.
fn last_index_of_before(s: &str, ch: char, before: char) -> i64 {
    let end = s.find(before).unwrap_or(s.len());
    s[..end].rfind(ch).map(|i| i as i64).unwrap_or(-1)
}

/// JS:
///   const safeUrl = (u) => { try { return new URL(u) } catch { /* never throws */ } }
fn safe_url(u: &str) -> Option<Url> {
    Url::parse(u).ok()
}

/// accepts input like git:github.com:user/repo and inserts the // after the first :
///
/// `protocols` is the JS object keyed by protocol string (`"git+ssh:"`, ...).
/// Only the KEYS are used here, so the value type is left generic.
fn correct_protocol<V>(arg: &str, protocols: &HashMap<String, V>) -> String {
    // -1 when there is no ':', exactly like JS indexOf
    let first_colon = arg.find(':').map(|i| i as i64).unwrap_or(-1);
    // JS: arg.slice(0, firstColon + 1). For firstColon == -1 this is slice(0, 0) == "".
    let proto_end = (first_colon + 1) as usize;
    let proto = &arg[..proto_end];
    if protocols.contains_key(proto) {
        return arg.to_string();
    }

    // JS: arg.substr(firstColon, 3) === '://'
    // (for firstColon == -1, substr(-1, 3) is just the last character, which
    // can never equal '://', so that case is simply "no")
    if first_colon >= 0 {
        let fc = first_colon as usize;
        if arg.get(fc..fc + 3) == Some("://") {
            // If arg is given as <foo>://<bar>, then this is already a valid URL.
            return arg.to_string();
        }
    }

    let first_at = arg.find('@').map(|i| i as i64).unwrap_or(-1);
    if first_at > -1 {
        if first_at > first_colon {
            // URL has the form of <foo>:<bar>@<baz>. Assume this is a git+ssh URL.
            return format!("git+ssh://{arg}");
        } else {
            // URL has the form 'git@github.com:npm/hosted-git-info.git'.
            return arg.to_string();
        }
    }

    // Correct <foo>:<bar> to <foo>://<bar>
    format!("{}//{}", &arg[..proto_end], &arg[proto_end..])
}

/// attempt to correct an scp style url so that it will parse with `new URL()`
fn correct_url(giturl: &str) -> String {
    let mut giturl = giturl.to_string();

    // ignore @ that come after the first hash since the denotes the start
    // of a committish which can contain @ characters
    // (the JS names this `firstAt` but it is the LAST '@' before the hash;
    // kept as-is)
    let first_at = last_index_of_before(&giturl, '@', '#');
    // ignore colons that come after the hash since that could include colons such as:
    // git@github.com:user/package-2#semver:^1.0.0
    let last_colon_before_hash = last_index_of_before(&giturl, ':', '#');

    if last_colon_before_hash > first_at {
        // the last : comes after the first @ (or there is no @)
        // like it would in:
        // proto://hostname.com:user/repo
        // username@hostname.com:user/repo
        // :password@hostname.com:user/repo
        // username:password@hostname.com:user/repo
        // proto://username@hostname.com:user/repo
        // proto://:password@hostname.com:user/repo
        // proto://username:password@hostname.com:user/repo
        // then we replace the last : with a / to create a valid path
        let i = last_colon_before_hash as usize;
        let replaced = format!("{}/{}", &giturl[..i], &giturl[i + 1..]);
        giturl = replaced;
    }

    if last_index_of_before(&giturl, ':', '#') == -1 && !giturl.contains("//") {
        // we have no : at all
        // as it would be in:
        // username@hostname.com/user/repo
        // then we prepend a protocol
        giturl = format!("git+ssh://{giturl}");
    }

    giturl
}

/// JS:
///   module.exports = (giturl, protocols) => {
///     const withProtocol = protocols ? correctProtocol(giturl, protocols) : giturl
///     return safeUrl(withProtocol) || safeUrl(correctUrl(withProtocol))
///   }
///
/// `protocols: None` is the JS "no protocols object" case. `Some(map)` is
/// truthy in JS even when empty, so an empty map still runs `correct_protocol`.
/// With `None` the value type can't be inferred; call as
/// `parse_url::<()>(url, None)` (this is how `GitHost.parseUrl` calls it).
///
/// Returns `None` where the JS returns `undefined`.
pub fn parse_url<V>(giturl: &str, protocols: Option<&HashMap<String, V>>) -> Option<Url> {
    let with_protocol = match protocols {
        Some(p) => correct_protocol(giturl, p),
        None => giturl.to_string(),
    };
    safe_url(&with_protocol).or_else(|| safe_url(&correct_url(&with_protocol)))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn protos() -> HashMap<String, ()> {
        ["git+ssh:", "github:", "https:"]
            .iter()
            .map(|k| (k.to_string(), ()))
            .collect()
    }

    #[test]
    fn last_index_of_before_cases() {
        assert_eq!(last_index_of_before("a@b#c@d", '@', '#'), 1);
        assert_eq!(last_index_of_before("a@b@c", '@', '#'), 3);
        assert_eq!(last_index_of_before("abc", '@', '#'), -1);
        // only after the '#': ignored
        assert_eq!(last_index_of_before("ab#c@d", '@', '#'), -1);
    }

    #[test]
    fn correct_protocol_cases() {
        let p = protos();
        // known protocol: unchanged
        assert_eq!(correct_protocol("github:user/repo", &p), "github:user/repo");
        // already <foo>://<bar>
        assert_eq!(correct_protocol("foo://bar", &p), "foo://bar");
        // <foo>:<bar>@<baz> -> git+ssh
        assert_eq!(
            correct_protocol("user:pw@host.com/x", &p),
            "git+ssh://user:pw@host.com/x"
        );
        // scp style: '@' before ':' -> unchanged
        assert_eq!(
            correct_protocol("git@github.com:npm/x.git", &p),
            "git@github.com:npm/x.git"
        );
        // <foo>:<bar> -> <foo>://<bar>
        assert_eq!(correct_protocol("foo:bar", &p), "foo://bar");
        // no colon, no '@': JS slice(0,0) + '//' + slice(0)
        assert_eq!(correct_protocol("nocolon", &p), "//nocolon");
        // no colon but an '@'
        assert_eq!(correct_protocol("nocolon@x", &p), "git+ssh://nocolon@x");
    }

    #[test]
    fn correct_url_cases() {
        assert_eq!(
            correct_url("git@github.com:user/repo.git"),
            "git+ssh://git@github.com/user/repo.git"
        );
        // a ':' after the '#' must be ignored
        assert_eq!(
            correct_url("git@github.com:user/package-2#semver:^1.0.0"),
            "git+ssh://git@github.com/user/package-2#semver:^1.0.0"
        );
        assert_eq!(
            correct_url("proto://host.com:user/repo"),
            "proto://host.com/user/repo"
        );
    }

    #[test]
    fn parse_scp_style() {
        let p = protos();
        let u = parse_url("git@github.com:npm/hosted-git-info.git", Some(&p)).unwrap();
        assert_eq!(u.scheme(), "git+ssh");
        assert_eq!(u.username(), "git");
        assert_eq!(u.host_str(), Some("github.com"));
        assert_eq!(u.path(), "/npm/hosted-git-info.git");
    }

    #[test]
    fn parse_shortcut_and_https() {
        let p = protos();
        let u = parse_url("github:user/repo", Some(&p)).unwrap();
        assert_eq!(u.scheme(), "github");
        assert_eq!(u.path(), "user/repo");

        let u = parse_url::<()>("https://github.com/npm/cli", None).unwrap();
        assert_eq!(u.host_str(), Some("github.com"));
        assert_eq!(u.path(), "/npm/cli");
    }
}
