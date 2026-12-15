use crate::classes::range::Range;
use crate::classes::semver::SemVer;
use crate::internal::parse_options::Options;

pub fn satisfies(version: &str, range: &str, options: impl Into<Options>) -> bool {
    let options = options.into();
    let (Ok(range), Ok(version)) = (Range::new(range, options), SemVer::new(version, options))
    else {
        return false;
    };
    range.test(&version)
}

#[cfg(test)]
mod tests {
    #[test]
    fn checks_a_version_against_a_range() {
        assert!(super::satisfies("1.5.0", "^1.2.3", false));
        assert!(!super::satisfies("2.0.0", "^1.2.3", false));
    }
}
