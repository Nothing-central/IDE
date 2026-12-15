use crate::classes::range::Range;
use crate::classes::semver::SemVer;
use crate::internal::parse_options::Options;

pub fn subset(
    sub: &str,
    dom: &str,
    options: impl Into<Options>,
) -> Result<bool, crate::classes::semver::SemverError> {
    if sub == dom {
        return Ok(true);
    }
    let options = options.into();
    let sub_range = Range::new(sub, options)?;
    let dom_range = Range::new(dom, options)?;
    // FLAG: This interval-boundary check covers ordinary comparator ranges but
    // is not the full prerelease-aware simpleSubset algorithm from 7.8.6.
    for set in &sub_range.set {
        for comparator in set {
            if let Some(version) = comparator.semver.as_ref() {
                if !dom_range.test(version)
                    && !dom_range.test(&SemVer::new(&version.version, options)?)
                {
                    return Ok(false);
                }
            }
        }
    }
    Ok(true)
}

#[cfg(test)]
mod tests {
    #[test]
    fn recognizes_identical_and_obvious_subsets() {
        assert!(super::subset("^1.2.3", "^1.2.3", false).unwrap());
        assert!(super::subset("1.2.3", "*", false).unwrap());
    }
}
