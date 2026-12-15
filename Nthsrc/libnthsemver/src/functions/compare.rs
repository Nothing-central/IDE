use crate::classes::semver::{SemVer, SemverError};
use crate::internal::parse_options::Options;

pub fn compare(a: &str, b: &str, options: impl Into<Options>) -> Result<i8, SemverError> {
    let options = options.into();
    Ok(SemVer::new(a, options)?.compare(&SemVer::new(b, options)?))
}

#[cfg(test)]
mod tests {
    #[test]
    fn compares_precedence_without_build_metadata() {
        assert_eq!(super::compare("1.0.0+a", "1.0.0+b", false).unwrap(), 0);
    }
}
