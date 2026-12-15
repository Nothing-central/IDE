use crate::classes::range::Range;
use crate::classes::semver::SemVer;
use crate::internal::parse_options::Options;
pub fn max_satisfying(
    versions: &[String],
    range: &str,
    options: impl Into<Options>,
) -> Option<String> {
    let options = options.into();
    let range = Range::new(range, options).ok()?;
    let mut best: Option<(&String, SemVer)> = None;
    for version in versions {
        let Ok(parsed) = SemVer::new(version, options) else {
            continue;
        };
        if range.test(&parsed)
            && best
                .as_ref()
                .is_none_or(|(_, current)| parsed.compare(current) > 0)
        {
            best = Some((version, parsed));
        }
    }
    best.map(|(version, _)| version.clone())
}
#[cfg(test)]
mod tests {
    #[test]
    fn chooses_highest_satisfying_version() {
        let v = vec!["1.2.0".into(), "1.8.0".into()];
        assert_eq!(
            super::max_satisfying(&v, "^1.0.0", false).as_deref(),
            Some("1.8.0")
        );
    }
}
