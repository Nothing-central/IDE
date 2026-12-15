use crate::classes::comparator::{split_operator, Comparator};
use crate::classes::semver::{SemVer, SemverError};
use crate::internal::constants::{FLAG_INCLUDE_PRERELEASE, FLAG_LOOSE};
use crate::internal::lrucache::LruCache;
use crate::internal::parse_options::Options;
use std::cell::RefCell;
use std::fmt;

thread_local! {
    // FLAG: Upstream cache is shared process-wide; Rust isolates this cache per thread.
    static RANGE_CACHE: RefCell<LruCache<String, Vec<Comparator>>> = RefCell::new(LruCache::new());
}

fn is_x(value: &str) -> bool {
    value.is_empty() || value == "*" || value.eq_ignore_ascii_case("x")
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Range {
    pub raw: String,
    pub set: Vec<Vec<Comparator>>,
    pub loose: bool,
    pub include_prerelease: bool,
    pub options: Options,
}

impl Range {
    pub fn new(input: &str, options: impl Into<Options>) -> Result<Self, SemverError> {
        let options = options.into();
        let mut raw = String::new();
        let mut prior_space = false;
        for c in crate::internal::constants::trim_ecmascript_whitespace(input).chars() {
            if crate::internal::constants::is_ecmascript_whitespace(c) {
                if !prior_space {
                    raw.push(' ');
                }
                prior_space = true;
            } else {
                raw.push(c);
                prior_space = false;
            }
        }
        let mut set = Vec::new();
        for simple in raw.split("||") {
            let parsed = parse_simple(simple.trim(), options)?;
            if !parsed.is_empty() {
                set.push(parsed);
            }
        }
        if set.is_empty() {
            return Err(SemverError(format!("Invalid SemVer Range: {raw}")));
        }
        if set.len() > 1 {
            let first = set[0].clone();
            set.retain(|list| !is_null_set(list));
            if set.is_empty() {
                set.push(first);
            } else if set.len() > 1 && set.iter().any(|c| c.len() == 1 && c[0].semver.is_none()) {
                set = vec![vec![Comparator::new("", options)?]];
            }
        }
        Ok(Self {
            raw,
            set,
            loose: options.loose,
            include_prerelease: options.include_prerelease,
            options,
        })
    }

    pub fn from_comparator(comp: Comparator) -> Self {
        Self {
            raw: comp.value.clone(),
            set: vec![vec![comp.clone()]],
            loose: comp.loose,
            include_prerelease: comp.options.include_prerelease,
            options: comp.options,
        }
    }

    pub fn range(&self) -> String {
        self.set
            .iter()
            .map(|list| {
                list.iter()
                    .map(|c| c.value.trim().to_owned())
                    .collect::<Vec<_>>()
                    .join(" ")
            })
            .collect::<Vec<_>>()
            .join("||")
    }

    pub fn format(&self) -> String {
        self.range()
    }

    pub fn test(&self, version: &SemVer) -> bool {
        self.set
            .iter()
            .any(|list| test_set(list, version, self.options))
    }

    pub fn intersects(&self, other: &Range, options: impl Into<Options>) -> bool {
        let options = options.into();
        self.set.iter().any(|a| {
            is_satisfiable(a, options)
                && other.set.iter().any(|b| {
                    is_satisfiable(b, options)
                        && a.iter().all(|x| b.iter().all(|y| x.intersects(y, options)))
                })
        })
    }
}

impl fmt::Display for Range {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.range())
    }
}

fn parse_simple(range: &str, options: Options) -> Result<Vec<Comparator>, SemverError> {
    let flags = (if options.include_prerelease {
        FLAG_INCLUDE_PRERELEASE
    } else {
        0
    }) | (if options.loose { FLAG_LOOSE } else { 0 });
    let key = format!("{flags}:{range}");
    if let Some(cached) = RANGE_CACHE.with(|cache| cache.borrow_mut().get(&key)) {
        return Ok(cached);
    }
    let mut source = range.to_owned();
    source = strip_build(&source);
    if let Some((from, to)) = split_hyphen_range(&source) {
        let mut comps = Vec::new();
        if !from.is_empty() {
            comps.extend(expand_hyphen_lower(from, options)?);
        }
        if !to.is_empty() {
            comps.extend(expand_hyphen_upper(to, options)?);
        }
        if comps.is_empty() {
            comps.push(Comparator::new("", options)?);
        }
        RANGE_CACHE.with(|cache| cache.borrow_mut().set(key, comps.clone()));
        return Ok(comps);
    }
    let normalized =
        crate::internal::trim_comparator_whitespace::trim_comparator_whitespace(&source);
    let tokens: Vec<_> = normalized.split_whitespace().collect();
    let mut joined = Vec::new();
    let mut i = 0;
    while i < tokens.len() {
        if matches!(tokens[i], "~" | "~>" | "^") && i + 1 < tokens.len() {
            joined.push(format!("{}{}", tokens[i], tokens[i + 1]));
            i += 2;
        } else {
            joined.push(tokens[i].to_owned());
            i += 1;
        }
    }
    let mut result = Vec::new();
    for token in joined {
        match expand_token(&token, options) {
            Ok(mut expanded) => result.append(&mut expanded),
            Err(_) if options.loose => {
                // FLAG: node-semver filters tokens by COMPARATORLOOSE after
                // its regex expansion. This path currently filters all expansion
                // errors, which is broader than that exact comparator check.
            }
            Err(error) => return Err(error),
        }
    }
    if result.is_empty() {
        if source.trim().is_empty() {
            result.push(Comparator::new("", options)?);
        } else {
            // Loose mode filters tokens that do not match COMPARATORLOOSE.
            // If every token was filtered out, the subrange is invalid and the
            // caller skips it (node-semver: "foo || 1.2.3" -> "1.2.3").
            return Ok(Vec::new());
        }
    }
    if result.iter().any(is_null_comp) {
        result = vec![Comparator::new("<0.0.0-0", options)?];
    } else if result.len() > 1 {
        result.retain(|c| !c.value.is_empty());
        let mut seen = std::collections::HashSet::new();
        result.retain(|c| seen.insert(c.value.clone()));
    }
    if result.iter().any(|c| {
        c.value == ">=0.0.0" && !options.include_prerelease
            || c.value == ">=0.0.0-0" && options.include_prerelease
    }) {
        result.retain(|c| c.value != ">=0.0.0" && c.value != ">=0.0.0-0");
        if result.is_empty() {
            result.push(Comparator::new("", options)?);
        }
    }
    RANGE_CACHE.with(|cache| cache.borrow_mut().set(key, result.clone()));
    Ok(result)
}

fn expand_token(token: &str, options: Options) -> Result<Vec<Comparator>, SemverError> {
    let token = token.trim();
    if token.is_empty() || token == "*" || token.eq_ignore_ascii_case("x") {
        return Ok(vec![Comparator::new("", options)?]);
    }
    if let Some(rest) = token.strip_prefix('~') {
        return expand_tilde(rest.trim_start_matches('>'), options);
    }
    if let Some(rest) = token.strip_prefix('^') {
        return expand_caret(rest, options);
    }
    expand_xrange(token, options)
}

fn expand_tilde(input: &str, options: Options) -> Result<Vec<Comparator>, SemverError> {
    let (nums, pre) = split_version_parts(input, options)?;
    let (major, minor, patch) = nums;
    if major.is_none() {
        return Ok(vec![Comparator::new("", options)?]);
    }
    let major = major.unwrap();
    let lower = format!(
        ">={major}.{}.{}{}",
        minor.unwrap_or(0),
        patch.unwrap_or(0),
        if options.include_prerelease { "-0" } else { "" }
    );
    let upper = if minor.is_none() {
        format!("<{}.0.0-0", major + 1)
    } else {
        format!("<{major}.{}.0-0", minor.unwrap() + 1)
    };
    let mut result = vec![
        Comparator::new(&lower, options)?,
        Comparator::new(&upper, options)?,
    ];
    if let Some(pre) = pre {
        result[0] = Comparator::new(
            &format!(
                ">={major}.{}.{}-{pre}",
                minor.unwrap_or(0),
                patch.unwrap_or(0)
            ),
            options,
        )?;
    }
    Ok(result)
}

fn expand_caret(input: &str, options: Options) -> Result<Vec<Comparator>, SemverError> {
    let (nums, pre) = split_version_parts(input, options)?;
    let (Some(major), minor, patch) = nums else {
        return Ok(vec![Comparator::new("", options)?]);
    };
    let minor_v = minor.unwrap_or(0);
    let patch_v = patch.unwrap_or(0);
    let lower = format!(
        ">={major}.{minor_v}.{patch_v}{}",
        if let Some(pre) = pre.as_ref() {
            format!("-{pre}")
        } else if options.include_prerelease {
            "-0".into()
        } else {
            String::new()
        }
    );
    let upper = if major > 0 {
        format!("<{}.0.0-0", major + 1)
    } else if minor.is_none() {
        "<1.0.0-0".to_owned()
    } else if minor_v > 0 {
        format!("<0.{}.0-0", minor_v + 1)
    } else if patch.is_none() {
        "<0.1.0-0".to_owned()
    } else {
        format!("<0.0.{}-0", patch_v + 1)
    };
    Ok(vec![
        Comparator::new(&lower, options)?,
        Comparator::new(&upper, options)?,
    ])
}

fn expand_xrange(input: &str, options: Options) -> Result<Vec<Comparator>, SemverError> {
    let (operator, version) = split_operator(input.trim());
    if version.is_empty() {
        return Err(SemverError(format!("Invalid comparator: {}", input.trim())));
    }
    let (nums, pre) = split_version_parts(version, options)?;
    let (major, minor, patch) = nums;
    let include_pre = if options.include_prerelease { "-0" } else { "" };
    if major.is_none() {
        if operator == ">" || operator == "<" {
            return Ok(vec![Comparator::new("<0.0.0-0", options)?]);
        }
        return Ok(vec![Comparator::new("", options)?]);
    }
    let major = major.unwrap();
    if minor.is_none() {
        if operator.is_empty() || operator == "=" {
            return Ok(vec![
                Comparator::new(&format!(">={major}.0.0{include_pre}"), options)?,
                Comparator::new(&format!("<{}.0.0-0", major + 1), options)?,
            ]);
        }
        if operator == ">" {
            return Ok(vec![Comparator::new(
                &format!(">={}.0.0", major + 1),
                options,
            )?]);
        }
        if operator == "<=" {
            return Ok(vec![Comparator::new(
                &format!("<{}.0.0", major + 1),
                options,
            )?]);
        }
        let boundary = format!(
            "{major}.0.0{}",
            if options.include_prerelease && operator == ">=" {
                "-0"
            } else {
                ""
            }
        );
        return Ok(vec![Comparator::new(
            &format!(
                "{operator}{boundary}{}",
                if operator == "<" { "-0" } else { "" }
            ),
            options,
        )?]);
    }
    let minor = minor.unwrap();
    if patch.is_none() {
        if operator.is_empty() || operator == "=" {
            return Ok(vec![
                Comparator::new(&format!(">={major}.{minor}.0{include_pre}"), options)?,
                Comparator::new(&format!("<{major}.{}.0-0", minor + 1), options)?,
            ]);
        }
        if operator == ">" {
            return Ok(vec![Comparator::new(
                &format!(">={major}.{}.0", minor + 1),
                options,
            )?]);
        }
        if operator == "<=" {
            return Ok(vec![Comparator::new(
                &format!("<{major}.{}.0", minor + 1),
                options,
            )?]);
        }
        let boundary = format!(
            "{major}.{minor}.0{}",
            if options.include_prerelease && operator == ">=" {
                "-0"
            } else {
                ""
            }
        );
        return Ok(vec![Comparator::new(
            &format!(
                "{operator}{boundary}{}",
                if operator == "<" { "-0" } else { "" }
            ),
            options,
        )?]);
    }
    let patch = patch.unwrap();
    let exact = format!(
        "{major}.{minor}.{patch}{}",
        pre.map(|s| format!("-{s}")).unwrap_or_default()
    );
    let cmp = if operator.is_empty() || operator == "=" {
        String::new()
    } else {
        operator.to_owned()
    };
    Ok(vec![Comparator::new(&format!("{cmp}{exact}"), options)?])
}

fn split_version_parts(
    input: &str,
    options: Options,
) -> Result<((Option<u64>, Option<u64>, Option<u64>), Option<String>), SemverError> {
    let mut text = crate::internal::constants::trim_ecmascript_whitespace(input);
    if options.loose {
        text = text.trim_start_matches(|c: char| {
            c == 'v' || c == '=' || crate::internal::constants::is_ecmascript_whitespace(c)
        });
    }
    if text.starts_with('v') {
        text = &text[1..];
    }
    let (core, pre) = text
        .split_once('-')
        .map_or((text, None), |(a, b)| (a, Some(b.to_owned())));
    let parts: Vec<_> = core.split('.').collect();
    if parts.len() > 3 {
        return Err(SemverError(format!("Invalid comparator: {input}")));
    }
    if parts.len() > 1 && is_x(parts[0]) && !is_x(parts[1])
        || parts.len() > 2 && is_x(parts[1]) && !is_x(parts[2])
    {
        return Err(SemverError(format!("Invalid comparator: {input}")));
    }
    let mut values = [None; 3];
    for (i, p) in parts.iter().enumerate() {
        if p.is_empty() || p.eq_ignore_ascii_case("x") || *p == "*" {
            break;
        }
        if !p.bytes().all(|b| b.is_ascii_digit())
            || (!options.loose && p.len() > 1 && p.starts_with('0'))
        {
            return Err(SemverError(format!("Invalid comparator: {input}")));
        }
        let n = p
            .parse::<u64>()
            .map_err(|_| SemverError(format!("Invalid comparator: {input}")))?;
        values[i] = Some(n);
    }
    Ok(((values[0], values[1], values[2]), pre))
}

fn split_hyphen_range(input: &str) -> Option<(&str, &str)> {
    let bytes = input.as_bytes();
    bytes
        .windows(3)
        .position(|w| w == b" - ")
        .map(|i| (input[..i].trim(), input[i + 3..].trim()))
}

fn expand_hyphen_upper(input: &str, options: Options) -> Result<Vec<Comparator>, SemverError> {
    let (nums, pre) = split_version_parts(input, options)?;
    let (major, minor, patch) = nums;
    let Some(major) = major else {
        return Ok(vec![]);
    };
    if minor.is_none() {
        return Ok(vec![Comparator::new(
            &format!("<{}.0.0-0", major + 1),
            options,
        )?]);
    }
    let minor = minor.unwrap();
    if patch.is_none() {
        return Ok(vec![Comparator::new(
            &format!("<{major}.{}.0-0", minor + 1),
            options,
        )?]);
    }
    let patch = patch.unwrap();
    if let Some(pre) = pre {
        return Ok(vec![Comparator::new(
            &format!("<={major}.{minor}.{patch}-{pre}"),
            options,
        )?]);
    }
    if options.include_prerelease {
        return Ok(vec![Comparator::new(
            &format!("<{major}.{minor}.{}-0", patch + 1),
            options,
        )?]);
    }
    Ok(vec![Comparator::new(
        &format!("<={major}.{minor}.{patch}"),
        options,
    )?])
}

fn expand_hyphen_lower(input: &str, options: Options) -> Result<Vec<Comparator>, SemverError> {
    let (nums, pre) = split_version_parts(input, options)?;
    let (major, minor, patch) = nums;
    let Some(major) = major else {
        return Ok(vec![]);
    };
    let minor = minor.unwrap_or(0);
    let patch = patch.unwrap_or(0);
    let mut lower = format!(">={major}.{minor}.{patch}");
    if let Some(pre) = pre {
        lower.push('-');
        lower.push_str(&pre);
    } else if options.include_prerelease {
        lower.push_str("-0");
    }
    Ok(vec![Comparator::new(&lower, options)?])
}

fn strip_build(input: &str) -> String {
    input
        .split_whitespace()
        .map(|s| s.split_once('+').map_or(s, |(a, _)| a))
        .collect::<Vec<_>>()
        .join(" ")
}

fn test_set(set: &[Comparator], version: &SemVer, options: Options) -> bool {
    if !set.iter().all(|comp| comp.test(version)) {
        return false;
    }
    if !version.prerelease.is_empty() && !options.include_prerelease {
        return set.iter().any(|comp| {
            comp.semver.as_ref().is_some_and(|v| {
                !v.prerelease.is_empty()
                    && (v.major, v.minor, v.patch) == (version.major, version.minor, version.patch)
            })
        });
    }
    true
}

fn is_satisfiable(comps: &[Comparator], options: Options) -> bool {
    for (i, a) in comps.iter().enumerate() {
        for b in &comps[i + 1..] {
            if !a.intersects(b, options) {
                return false;
            }
        }
    }
    true
}

fn is_null_comp(c: &Comparator) -> bool {
    c.value == "<0.0.0-0"
}
fn is_null_set(c: &[Comparator]) -> bool {
    c.first().is_some_and(is_null_comp)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn expands_ranges_and_tests_or_sets() {
        let r = Range::new("^1.2.3 || ~2.0", false).unwrap();
        assert_eq!(r.range(), ">=1.2.3 <2.0.0-0||>=2.0.0 <2.1.0-0");
        assert!(r.test(&SemVer::new("1.9.9", false).unwrap()));
        assert!(!r.test(&SemVer::new("2.1.0", false).unwrap()));
    }
    #[test]
    fn wildcard_and_hyphen_ranges() {
        assert!(Range::new("1.2.x", false)
            .unwrap()
            .test(&SemVer::new("1.2.9", false).unwrap()));
        assert!(Range::new("1.2 - 2.0", false)
            .unwrap()
            .test(&SemVer::new("2.0.0", false).unwrap()));
    }

    #[test]
    fn normalizes_common_upstream_ranges() {
        assert_eq!(Range::new("^0.0.0", false).unwrap().range(), "<0.0.1-0");
        assert_eq!(Range::new(">=0.0.0", false).unwrap().range(), "");
        assert_eq!(
            Range::new("1.2 - 2.0", false).unwrap().range(),
            ">=1.2.0 <2.1.0-0"
        );
        assert_eq!(Range::new(">1.x", false).unwrap().range(), ">=2.0.0");
        assert_eq!(Range::new("<1.x", false).unwrap().range(), "<1.0.0-0");
        assert_eq!(
            Range::new("~ 1.2.3", false).unwrap().range(),
            ">=1.2.3 <1.3.0-0"
        );
        assert_eq!(
            Range::new("^ 1.2.3", false).unwrap().range(),
            ">=1.2.3 <2.0.0-0"
        );
        assert!(Range::new(">", false).is_err());
        assert!(Range::new("1.x.2", false).is_err());
    }

    #[test]
    fn prereleases_need_an_explicit_matching_tuple_by_default() {
        assert!(!Range::new("*", false)
            .unwrap()
            .test(&SemVer::new("1.2.3-alpha", false).unwrap()));
        assert!(Range::new(">=1.2.3-alpha", false)
            .unwrap()
            .test(&SemVer::new("1.2.3-beta", false).unwrap()));
    }
}
