use crate::classes::range::Range;
use crate::classes::semver::SemVer;
use crate::internal::parse_options::Options;

pub fn min_version(range: &str, options: impl Into<Options>) -> Option<SemVer> {
    let options = options.into();
    let range = Range::new(range, options).ok()?;
    for candidate in ["0.0.0", "0.0.0-0"] {
        let v = SemVer::new(candidate, options).ok()?;
        if range.test(&v) {
            return Some(v);
        }
    }
    let mut min: Option<SemVer> = None;
    for set in &range.set {
        let mut set_min: Option<SemVer> = None;
        for comparator in set {
            let Some(bound) = comparator.semver.as_ref() else {
                continue;
            };
            let mut candidate = bound.clone();
            match comparator.operator.as_str() {
                ">" => {
                    if candidate.prerelease.is_empty() {
                        candidate.patch += 1;
                    } else {
                        candidate
                            .prerelease
                            .push(crate::classes::semver::Identifier::Number(0));
                    }
                    candidate.raw = candidate.format();
                }
                "" | ">=" => {}
                "<" | "<=" => continue,
                other => panic!("Unexpected operation: {other}"),
            }
            if set_min
                .as_ref()
                .is_none_or(|current| candidate.compare(current) > 0)
            {
                set_min = Some(candidate);
            }
        }
        if let Some(candidate) = set_min {
            if min
                .as_ref()
                .is_none_or(|current| candidate.compare(current) < 0)
            {
                min = Some(candidate);
            }
        }
    }
    min.filter(|v| range.test(v))
}

#[cfg(test)]
mod tests {
    #[test]
    fn returns_lowest_in_range() {
        assert_eq!(
            super::min_version(">=1.2.3", false).unwrap().version,
            "1.2.3"
        );
    }
}
