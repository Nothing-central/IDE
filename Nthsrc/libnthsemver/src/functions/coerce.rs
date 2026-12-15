use crate::classes::semver::SemVer;
use crate::internal::parse_options::Options;
use regex::Regex;

pub fn coerce(input: &str, options: impl Into<Options>) -> Option<SemVer> {
    let options = options.into();
    if options.rtl {
        rtl_match(input, options.include_prerelease).and_then(|v| SemVer::new(&v, options).ok())
    } else {
        left_match(input, options.include_prerelease).and_then(|v| SemVer::new(&v, options).ok())
    }
}

pub fn coerce_number(input: f64, options: impl Into<Options>) -> Option<SemVer> {
    let options = options.into();
    if !input.is_finite() {
        return None;
    }
    coerce(&input.to_string(), options)
}

fn plain_regex(include_pre: bool) -> Regex {
    let plain = r"(^|[^0-9])([0-9]{1,16})(?:\.([0-9]{1,16}))?(?:\.([0-9]{1,16}))?";
    if include_pre {
        Regex::new(&format!(
            r"{plain}(?:-([0-9A-Za-z-]+(?:\.[0-9A-Za-z-]+)*))?(?:\+([0-9A-Za-z-]+(?:\.[0-9A-Za-z-]+)*))?(?:$|[^0-9])"
        ))
        .unwrap()
    } else {
        Regex::new(&format!(r"{plain}(?:$|[^0-9])")).unwrap()
    }
}

fn match_version(_input: &str, captures: &regex::Captures<'_>, include_pre: bool) -> String {
    let major = captures.get(2).map(|m| m.as_str()).unwrap_or("0");
    let minor = captures.get(3).map(|m| m.as_str()).unwrap_or("0");
    let patch = captures.get(4).map(|m| m.as_str()).unwrap_or("0");
    let mut version = format!("{major}.{minor}.{patch}");
    if include_pre {
        if let Some(pre) = captures.get(5) {
            version.push('-');
            version.push_str(pre.as_str());
        }
        if let Some(build) = captures.get(6) {
            version.push('+');
            version.push_str(build.as_str());
        }
    }
    version
}

fn left_match(input: &str, include_pre: bool) -> Option<String> {
    let regex = plain_regex(include_pre);
    let captures = regex.captures(input)?;
    Some(match_version(input, &captures, include_pre))
}

fn rtl_match(input: &str, include_pre: bool) -> Option<String> {
    let regex = plain_regex(include_pre);
    let mut offset = 0usize;
    let mut selected: Option<(usize, usize, String)> = None;
    while offset <= input.len() {
        let tail = &input[offset..];
        let Some(captures) = regex.captures(tail) else {
            break;
        };
        let Some(first) = captures.get(0) else {
            break;
        };
        let absolute_index = offset + first.start();
        let absolute_end = offset + first.end();
        let boundary_len = captures.get(1).map(|m| m.len()).unwrap_or(0);
        let major_len = captures.get(2).map(|m| m.len()).unwrap_or(0);
        if selected
            .as_ref()
            .is_none_or(|(_, end, _)| absolute_end != *end)
        {
            selected = Some((
                absolute_index,
                absolute_end,
                match_version(input, &captures, include_pre),
            ));
        }
        if absolute_end == input.len() {
            break;
        }
        let next_offset = absolute_index + boundary_len + major_len;
        if next_offset <= offset {
            break;
        }
        offset = next_offset;
    }
    selected.map(|(_, _, version)| version)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn coerces_leftmost_and_rightmost_candidates() {
        assert_eq!(
            coerce("v1.2.3.4", Options::default()).unwrap().version,
            "1.2.3"
        );
        assert_eq!(
            coerce(
                "v1.2.3.4",
                Options {
                    rtl: true,
                    ..Options::default()
                }
            )
            .unwrap()
            .version,
            "2.3.4"
        );
        assert_eq!(
            coerce(
                "1.2.3-alpha+build",
                Options {
                    rtl: true,
                    include_prerelease: true,
                    ..Options::default()
                }
            )
            .unwrap()
            .version,
            "1.2.3-alpha"
        );
        assert_eq!(
            coerce(
                "foo 2.3.4 bar",
                Options {
                    rtl: true,
                    ..Options::default()
                }
            )
            .unwrap()
            .version,
            "2.3.4"
        );
    }
}
