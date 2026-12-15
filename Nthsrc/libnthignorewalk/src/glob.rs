//! The `minimatch` subset that `ignore-walk` uses.
//!
//! It supports `*`, `?`, `**`, character classes, brace expansion, leading `/`
//! anchoring, `matchBase`, `dot` and `nocase`.
//!
//! FLAG: extended globs (`+(a|b)`, `@(x)`), extglobs and negation beyond a
//! leading `!` are not supported. npm's ignore files and packlist rules do not
//! use them.

use regex::Regex;

#[derive(Debug, Clone)]
pub struct Rule {
    pub negate: bool,
    /// Glob parts after brace expansion are not stored; the original pattern
    /// is kept for the relative-rule check.
    pub pattern: String,
    alternatives: Vec<SegmentPattern>,
    match_base: bool,
    nocase: bool,
}

#[derive(Debug, Clone)]
struct SegmentPattern {
    anchored: bool,
    segments: Vec<Vec<String>>,
}

/// `new Minimatch(rule, { matchBase: true, dot: true, flipNegate: true, nocase: true })`
pub fn rule(input: &str) -> Rule {
    build(input, true)
}

/// A plain glob matcher for `npm-packlist`'s `files` field expansion:
/// `globSync(pattern, { dot: true })` has `matchBase: false`, so a pattern
/// without a `/` only matches at one level.
pub fn glob(input: &str) -> Rule {
    build(input, false)
}

fn build(input: &str, match_base: bool) -> Rule {
    let (negate, pattern) = match input.strip_prefix('!') {
        Some(rest) => (true, rest.to_string()),
        None => (false, input.to_string()),
    };
    let anchored = pattern.starts_with('/');
    let body = pattern.trim_start_matches('/').to_string();
    let alternatives = expand_braces(&body)
        .into_iter()
        .map(|expanded| SegmentPattern {
            anchored,
            segments: expanded
                .split('/')
                .filter(|s| !s.is_empty())
                .map(|s| vec![s.to_string()])
                .collect(),
        })
        .collect();
    Rule {
        negate,
        pattern,
        alternatives,
        match_base: match_base && !body.contains('/'),
        nocase: true,
    }
}

impl Rule {
    /// `rule.match(path)` / `rule.match(path, true)`.
    pub fn matches(&self, path: &str, partial: bool) -> bool {
        let path = path.trim_end_matches('/');
        let had_slash = path.starts_with('/');
        let path = path.strip_prefix('/').unwrap_or(path);
        let mut path = path.replace('\\', "/");
        if self.nocase {
            path = path.to_lowercase();
        }
        let parts: Vec<&str> = path.split('/').filter(|p| !p.is_empty()).collect();

        for alternative in &self.alternatives {
            if alternative.anchored && !had_slash {
                continue;
            }
            let candidates: Vec<Vec<String>> = if self.match_base && !alternative.anchored {
                let base = parts.last().copied().unwrap_or("");
                vec![vec![base.to_string()]]
            } else {
                vec![parts.iter().map(|p| p.to_string()).collect()]
            };
            for candidate in candidates {
                let segs: Vec<String> = alternative.segments.iter().map(|s| s[0].clone()).collect();
                if match_segments(&segs, &candidate, self.nocase) {
                    return true;
                }
                // minimatch in partial mode: only a leading `**` can absorb
                // the rest of the file path while pattern parts remain.
                if partial && segs.first().is_some_and(|s| s == "**") {
                    return true;
                }
            }
        }
        false
    }

    /// `rule.globParts.some(part => part.length <= 1)` from `filterEntry`.
    pub fn is_relative(&self) -> bool {
        self.pattern
            .trim_start_matches('!')
            .split('/')
            .any(|part| part.chars().count() <= 1)
    }
}

fn match_segments(pattern: &[String], path: &[String], nocase: bool) -> bool {
    if path.is_empty() {
        return pattern.is_empty();
    }
    if pattern.is_empty() {
        return false;
    }
    let segment = &pattern[0];
    if segment == "**" {
        if pattern.len() == 1 {
            return true;
        }
        return match_segments(&pattern[1..], path, nocase)
            || match_segments(pattern, &path[1..], nocase);
    }
    if segment_matches(segment, &path[0], nocase) {
        return match_segments(&pattern[1..], &path[1..], nocase);
    }
    false
}

fn segment_matches(pattern: &str, value: &str, nocase: bool) -> bool {
    let mut regex = String::from("^");
    let mut chars = pattern.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '*' => regex.push_str(".*"),
            '?' => regex.push('.'),
            '[' => {
                regex.push('[');
                if chars.peek() == Some(&'!') {
                    chars.next();
                    regex.push('^');
                } else if chars.peek() == Some(&'^') {
                    chars.next();
                    regex.push('^');
                }
                for c in chars.by_ref() {
                    if c == ']' {
                        break;
                    }
                    if "\\^$.|?*+()[]{}".contains(c) && c != '-' {
                        regex.push('\\');
                    }
                    regex.push(c);
                }
                regex.push(']');
            }
            _ => regex.push_str(&regex::escape(&c.to_string())),
        }
    }
    regex.push('$');
    let options = if nocase { "(?i)" } else { "" };
    Regex::new(&format!("{options}{regex}"))
        .map(|re| re.is_match(value))
        .unwrap_or(false)
}

fn expand_braces(pattern: &str) -> Vec<String> {
    let Some(open) = pattern.find('{') else {
        return vec![pattern.to_string()];
    };
    let mut depth = 0;
    let mut close = None;
    for (index, c) in pattern[open..].char_indices() {
        match c {
            '{' => depth += 1,
            '}' => {
                depth -= 1;
                if depth == 0 {
                    close = Some(open + index);
                    break;
                }
            }
            _ => {}
        }
    }
    let Some(close) = close else {
        return vec![pattern.to_string()];
    };
    let prefix = &pattern[..open];
    let body = &pattern[open + 1..close];
    let suffix = &pattern[close + 1..];

    let mut options = Vec::new();
    let mut depth = 0;
    let mut start = 0;
    for (index, c) in body.char_indices() {
        match c {
            '{' => depth += 1,
            '}' => depth -= 1,
            ',' if depth == 0 => {
                options.push(&body[start..index]);
                start = index + 1;
            }
            _ => {}
        }
    }
    options.push(&body[start..]);

    let mut out = Vec::new();
    for option in options {
        for expanded in expand_braces(&format!("{prefix}{option}{suffix}")) {
            out.push(expanded);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn basic_wildcards() {
        assert!(rule(".npmignore").matches(".npmignore", false));
        assert!(rule("*.orig").matches("dir/file.orig", false));
        assert!(!rule("*.orig").matches("dir/file.js", false));
        assert!(rule("**/.git").matches("a/b/.git", false));
        assert!(rule("/archived-packages/**").matches("/archived-packages/x/y", false));
        assert!(!rule("/archived-packages/**").matches("archived-packages/x", false));
    }

    #[test]
    fn braces_and_classes() {
        assert!(rule("/readme{,.*[^~$]}").matches("/readme", false));
        assert!(rule("/readme{,.*[^~$]}").matches("/readme.md", false));
        assert!(!rule("/readme{,.*[^~$]}").matches("/readme.md~", false));
    }

    #[test]
    fn negation_is_reported() {
        let r = rule("!lib");
        assert!(r.negate);
        assert!(r.matches("lib", false));
    }

    #[test]
    fn partial_matches_only_leading_globstar() {
        assert!(rule("**/CVS/**").matches("CVS/", true));
        assert!(rule("**/.git").matches("a/", true));
        // minimatch's partial mode does not treat a plain pattern prefix as a match.
        assert!(!rule("foo/**").matches("foo", true));
        assert!(!rule("sub/secret.js").matches("sub/", true));
    }
}
