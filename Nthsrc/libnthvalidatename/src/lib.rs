//! libnthvalidatename — port of validate-npm-package-name (index.js).
//!
//! NEW CRATE, not in the handoff structure. Name follows the locked
//! convention (npm package -> libnth<x>). Needs adding to the root workspace
//! `members`.
//!
//! DATA FILE: `builtin-modules.json` from the JS package is used as-is,
//! saved here as `src/builtin-modules.json` (hyphen -> underscore). Copy it
//! over unchanged:
//!   cp builtin-modules.json libnthvalidatename/src/builtin-modules.json
//! FLAG: it is Node's builtin module list. It is kept 1:1 because that is
//! what the JS does; Rust has no equivalent concept.
//!
//! Cargo deps:
//!   cargo add regex serde_json
//!
//! JS returns an object whose `warnings` / `errors` keys are DELETED when
//! empty. That is mirrored with `Option<Vec<String>>` (`None` == key absent).

use regex::Regex;
use std::sync::OnceLock;

// var scopedPackagePattern = new RegExp('^(?:@([^/]+?)[/])?([^/]+?)$')
fn scoped_package_pattern() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"^(?:@([^/]+?)[/])?([^/]+?)$").expect("static regex"))
}

// var exclusionList = ['node_modules', 'favicon.ico']
const EXCLUSION_LIST: [&str; 2] = ["node_modules", "favicon.ico"];

// const builtins = require('./builtin-modules.json')
fn builtins() -> &'static [String] {
    static B: OnceLock<Vec<String>> = OnceLock::new();
    B.get_or_init(|| {
        serde_json::from_str(include_str!("builtin-modules.json"))
            .expect("builtin-modules.json must be a JSON array of strings")
    })
    .as_slice()
}

/// JS accepts ANY value as `name`. The three non-string cases JS checks for
/// explicitly are modelled here.
#[derive(Debug, Clone, Copy)]
pub enum NameInput<'a> {
    /// JS `null`
    Null,
    /// JS `undefined`
    Undefined,
    /// Any other non-string JS value (number, object, ...)
    NotAString,
    Str(&'a str),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ValidationResult {
    pub valid_for_new_packages: bool,
    pub valid_for_old_packages: bool,
    /// `None` == the JS `warnings` key was deleted (no warnings).
    pub warnings: Option<Vec<String>>,
    /// `None` == the JS `errors` key was deleted (no errors).
    pub errors: Option<Vec<String>>,
}

/// JS `String.prototype.trim()` strips ECMAScript WhiteSpace + LineTerminator.
/// Rust's `str::trim` uses Unicode White_Space, which differs (it strips
/// U+0085, and does NOT strip U+FEFF). Spelled out to keep JS semantics.
fn is_js_whitespace(c: char) -> bool {
    matches!(
        c,
        '\u{0009}'
            | '\u{000A}'
            | '\u{000B}'
            | '\u{000C}'
            | '\u{000D}'
            | '\u{0020}'
            | '\u{00A0}'
            | '\u{1680}'
            | '\u{2000}'
            ..='\u{200A}'
                | '\u{2028}'
                | '\u{2029}'
                | '\u{202F}'
                | '\u{205F}'
                | '\u{3000}'
                | '\u{FEFF}'
    )
}

/// `encodeURIComponent(s) === s` is true exactly when every char is in
/// encodeURIComponent's unescaped set: A-Z a-z 0-9 - _ . ! ~ * ' ( )
fn is_uri_component_safe(s: &str) -> bool {
    s.chars().all(|c| {
        c.is_ascii_alphanumeric()
            || matches!(c, '-' | '_' | '.' | '!' | '~' | '*' | '\'' | '(' | ')')
    })
}

/// Convenience wrapper for the normal case of a string name.
pub fn validate(name: &str) -> ValidationResult {
    validate_input(NameInput::Str(name))
}

/// `function validate (name)`
pub fn validate_input(name: NameInput<'_>) -> ValidationResult {
    let mut warnings: Vec<String> = Vec::new();
    let mut errors: Vec<String> = Vec::new();

    let name = match name {
        NameInput::Null => {
            errors.push("name cannot be null".to_string());
            return done(warnings, errors);
        }
        NameInput::Undefined => {
            errors.push("name cannot be undefined".to_string());
            return done(warnings, errors);
        }
        NameInput::NotAString => {
            errors.push("name must be a string".to_string());
            return done(warnings, errors);
        }
        NameInput::Str(s) => s,
    };

    if name.is_empty() {
        errors.push("name length must be greater than zero".to_string());
    }

    if name.starts_with('.') {
        errors.push("name cannot start with a period".to_string());
    }

    if name.starts_with('-') {
        errors.push("name cannot start with a hyphen".to_string());
    }

    if name.starts_with('_') {
        errors.push("name cannot start with an underscore".to_string());
    }

    if name.trim_matches(is_js_whitespace) != name {
        errors.push("name cannot contain leading or trailing spaces".to_string());
    }

    // No funny business
    // FLAG: JS toLowerCase vs Rust to_lowercase are both full Unicode case
    // mapping, but are separate implementations; exotic inputs could differ.
    let lower = name.to_lowercase();
    for excluded in EXCLUSION_LIST {
        if lower == excluded {
            errors.push(format!("{excluded} is not a valid package name"));
        }
    }

    // Generate warnings for stuff that used to be allowed

    // core module names like http, events, util, etc
    if builtins().iter().any(|b| *b == lower) {
        warnings.push(format!("{name} is a core module name"));
    }

    // JS `name.length` counts UTF-16 code units, not chars or bytes.
    if name.encode_utf16().count() > 214 {
        warnings.push("name can no longer contain more than 214 characters".to_string());
    }

    // mIxeD CaSe nAMEs
    if lower != name {
        warnings.push("name can no longer contain capital letters".to_string());
    }

    // JS: /[~'!()*]/.test(name.split('/').slice(-1)[0])
    let last_segment = name.rsplit('/').next().unwrap_or("");
    if last_segment
        .chars()
        .any(|c| matches!(c, '~' | '\'' | '!' | '(' | ')' | '*'))
    {
        warnings.push("name can no longer contain special characters (\"~'!()*\")".to_string());
    }

    if !is_uri_component_safe(name) {
        // Maybe it's a scoped package name, like @user/package
        if let Some(caps) = scoped_package_pattern().captures(name) {
            let user = caps.get(1).map(|m| m.as_str());
            let pkg = caps.get(2).map(|m| m.as_str()).unwrap_or("");

            if pkg.starts_with('.') {
                errors.push("name cannot start with a period".to_string());
            }

            // JS: encodeURIComponent(user) === user. When there is no scope,
            // `user` is undefined, encodeURIComponent(undefined) is the string
            // "undefined", and "undefined" === undefined is false — so an
            // unscoped name never takes this early return.
            if let Some(user) = user {
                if is_uri_component_safe(user) && is_uri_component_safe(pkg) {
                    return done(warnings, errors);
                }
            }
        }

        errors.push("name can only contain URL-friendly characters".to_string());
    }

    done(warnings, errors)
}

fn done(warnings: Vec<String>, errors: Vec<String>) -> ValidationResult {
    ValidationResult {
        valid_for_new_packages: errors.is_empty() && warnings.is_empty(),
        valid_for_old_packages: errors.is_empty(),
        // JS: delete result.warnings / result.errors when empty
        warnings: if warnings.is_empty() {
            None
        } else {
            Some(warnings)
        },
        errors: if errors.is_empty() {
            None
        } else {
            Some(errors)
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn errs(r: &ValidationResult) -> Vec<&str> {
        r.errors.iter().flatten().map(|s| s.as_str()).collect()
    }
    fn warns(r: &ValidationResult) -> Vec<&str> {
        r.warnings.iter().flatten().map(|s| s.as_str()).collect()
    }

    #[test]
    fn plain_valid() {
        let r = validate("lodash");
        assert!(r.valid_for_new_packages && r.valid_for_old_packages);
        assert!(r.warnings.is_none() && r.errors.is_none());
    }

    #[test]
    fn scoped_valid() {
        let r = validate("@scope/pkg");
        assert!(r.valid_for_new_packages);
        assert!(r.errors.is_none());
    }

    #[test]
    fn non_string_inputs() {
        assert_eq!(
            errs(&validate_input(NameInput::Null)),
            ["name cannot be null"]
        );
        assert_eq!(
            errs(&validate_input(NameInput::Undefined)),
            ["name cannot be undefined"]
        );
        assert_eq!(
            errs(&validate_input(NameInput::NotAString)),
            ["name must be a string"]
        );
    }

    #[test]
    fn empty_name() {
        let r = validate("");
        assert_eq!(errs(&r), ["name length must be greater than zero"]);
        assert!(!r.valid_for_old_packages);
    }

    #[test]
    fn leading_chars() {
        assert!(errs(&validate(".foo")).contains(&"name cannot start with a period"));
        assert!(errs(&validate("-foo")).contains(&"name cannot start with a hyphen"));
        assert!(errs(&validate("_foo")).contains(&"name cannot start with an underscore"));
    }

    #[test]
    fn excluded_names() {
        assert!(
            errs(&validate("node_modules")).contains(&"node_modules is not a valid package name")
        );
        assert!(errs(&validate("Favicon.ico")).contains(&"favicon.ico is not a valid package name"));
    }

    #[test]
    fn warnings_dont_invalidate_old() {
        let r = validate("Foo");
        assert!(r.valid_for_old_packages && !r.valid_for_new_packages);
        assert_eq!(warns(&r), ["name can no longer contain capital letters"]);

        let r = validate("http");
        assert!(r.valid_for_old_packages && !r.valid_for_new_packages);
        assert_eq!(warns(&r), ["http is a core module name"]);

        let r = validate("a~b");
        assert!(warns(&r).iter().any(|w| w.contains("special characters")));
    }

    #[test]
    fn too_long() {
        let r = validate(&"a".repeat(215));
        assert_eq!(
            warns(&r),
            ["name can no longer contain more than 214 characters"]
        );
    }

    #[test]
    fn url_unfriendly() {
        let r = validate("foo bar");
        assert_eq!(errs(&r), ["name can only contain URL-friendly characters"]);
        // unscoped names never take the scoped early return
        let r = validate(" foo");
        assert_eq!(errs(&r).len(), 2);
    }

    #[test]
    fn js_trim_semantics() {
        // U+FEFF is trimmed by JS, not by Rust's str::trim
        assert!(errs(&validate("\u{FEFF}foo"))
            .contains(&"name cannot contain leading or trailing spaces"));
        // U+0085 is trimmed by Rust's str::trim, NOT by JS
        assert!(!errs(&validate("foo\u{0085}"))
            .contains(&"name cannot contain leading or trailing spaces"));
    }

    #[test]
    fn scoped_with_bad_pkg_period() {
        let r = validate("@scope/.pkg");
        assert!(errs(&r).contains(&"name cannot start with a period"));
    }
}
