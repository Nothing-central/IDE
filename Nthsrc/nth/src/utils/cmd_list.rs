//! Port of `lib/utils/cmd-list.js`.
//!
//! The command list drives `deref` (alias/abbreviation expansion), `npm -l`
//! output, tab completion and the "did you mean" suggestions.
//!
//! The `abbrev` dependency is the real port in `libnthabbrev`, not a local
//! reimplementation.

use libnthabbrev::abbrev;
use std::collections::BTreeMap;
use std::sync::OnceLock;

/// These correspond to filenames in `lib/commands`. Kept sorted alphabetically,
/// exactly as in the JS source.
pub const COMMANDS: [&str; 68] = [
    "access",
    "approve-scripts",
    "audit",
    "bugs",
    "cache",
    "ci",
    "completion",
    "config",
    "dedupe",
    "deny-scripts",
    "deprecate",
    "diff",
    "dist-tag",
    "docs",
    "doctor",
    "edit",
    "exec",
    "explain",
    "explore",
    "find-dupes",
    "fund",
    "get",
    "help",
    "help-search",
    "init",
    "install",
    "install-ci-test",
    "install-scripts",
    "install-test",
    "link",
    "ll",
    "login",
    "logout",
    "ls",
    "org",
    "outdated",
    "owner",
    "pack",
    "patch",
    "ping",
    "pkg",
    "prefix",
    "profile",
    "prune",
    "publish",
    "query",
    "rebuild",
    "repo",
    "restart",
    "root",
    "run",
    "sbom",
    "search",
    "set",
    "stage",
    "start",
    "stop",
    "team",
    "test",
    "token",
    "trust",
    "undeprecate",
    "uninstall",
    "unpublish",
    "update",
    "version",
    "view",
    "whoami",
];

/// These must resolve to an entry in [`COMMANDS`].
///
/// A `Vec` of pairs rather than a `HashMap` so that `Object.keys(aliases)` order
/// (used to build the abbreviation table) is preserved.
pub const ALIASES: &[(&str, &str)] = &[
    // aliases
    ("author", "owner"),
    ("home", "docs"),
    ("issues", "bugs"),
    ("info", "view"),
    ("show", "view"),
    ("find", "search"),
    ("add", "install"),
    ("unlink", "uninstall"),
    ("remove", "uninstall"),
    ("rm", "uninstall"),
    ("r", "uninstall"),
    // short names for common things
    ("un", "uninstall"),
    ("rb", "rebuild"),
    ("list", "ls"),
    ("ln", "link"),
    ("create", "init"),
    ("i", "install"),
    ("it", "install-test"),
    ("cit", "install-ci-test"),
    ("u", "update"),
    ("up", "update"),
    ("c", "config"),
    ("s", "search"),
    ("se", "search"),
    ("tst", "test"),
    ("t", "test"),
    ("ddp", "dedupe"),
    ("v", "view"),
    ("run-script", "run"),
    ("clean-install", "ci"),
    ("clean-install-test", "install-ci-test"),
    ("x", "exec"),
    ("why", "explain"),
    ("la", "ll"),
    ("verison", "version"),
    ("ic", "ci"),
    // typos
    ("innit", "init"),
    // manually abbrev so that install-test doesn't make insta stop working
    ("in", "install"),
    ("ins", "install"),
    ("inst", "install"),
    ("insta", "install"),
    ("instal", "install"),
    ("isnt", "install"),
    ("isnta", "install"),
    ("isntal", "install"),
    ("isntall", "install"),
    ("install-clean", "ci"),
    ("isntall-clean", "ci"),
    ("hlep", "help"),
    ("dist-tags", "dist-tag"),
    ("upgrade", "update"),
    ("udpate", "update"),
    ("rum", "run"),
    ("sit", "install-ci-test"),
    ("urn", "run"),
    ("ogr", "org"),
];

/// `aliases[c]` lookup.
pub fn alias(c: &str) -> Option<&'static str> {
    ALIASES
        .iter()
        .find(|(key, _)| *key == c)
        .map(|(_, value)| *value)
}

/// `abbrev(commands.concat(Object.keys(aliases)))`, computed once.
fn abbrevs() -> &'static BTreeMap<String, String> {
    static ABBREVS: OnceLock<BTreeMap<String, String>> = OnceLock::new();
    ABBREVS.get_or_init(|| {
        let mut names: Vec<&str> = COMMANDS.to_vec();
        names.extend(ALIASES.iter().map(|(key, _)| *key));
        abbrev(&names)
    })
}

/// `deref(c)` — resolve an exact command, an alias, or an abbreviation.
///
/// Returns `None` where JS returns `undefined`.
pub fn deref(c: &str) -> Option<String> {
    if c.is_empty() {
        return None;
    }

    // Translate camelCase to snake-case (i.e. installTest to install-test)
    let mut c = c.to_string();
    if c.chars().any(|ch| ch.is_ascii_uppercase()) {
        let mut translated = String::with_capacity(c.len() + 4);
        for ch in c.chars() {
            if ch.is_ascii_uppercase() {
                translated.push('-');
                translated.push(ch.to_ascii_lowercase());
            } else {
                translated.push(ch);
            }
        }
        c = translated;
    }

    // if they asked for something exactly we are done
    if COMMANDS.contains(&c.as_str()) {
        return Some(c);
    }

    // if they asked for a direct alias
    if let Some(target) = alias(&c) {
        return Some(target.to_string());
    }

    // first deref the abbrev, then resolve any aliases so `npm install-cl`
    // resolves to `install-clean` and then to `ci`
    let mut a = abbrevs().get(&c).cloned();
    if let Some(mut current) = a.clone() {
        while let Some(target) = alias(&current) {
            current = target.to_string();
        }
        a = Some(current);
    }
    a
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exact_alias_and_abbrev() {
        assert_eq!(deref("install").as_deref(), Some("install"));
        assert_eq!(deref("i").as_deref(), Some("install"));
        assert_eq!(deref("install-t").as_deref(), Some("install-test"));
        assert_eq!(deref("installTest").as_deref(), Some("install-test"));
        // manually abbrev'd so install-test doesn't make insta stop working
        assert_eq!(deref("insta").as_deref(), Some("install"));
        // abbrev → alias chain
        assert_eq!(deref("install-cl").as_deref(), Some("ci"));
        assert_eq!(deref("nope"), None);
    }
}
