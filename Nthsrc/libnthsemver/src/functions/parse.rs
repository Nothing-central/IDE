use crate::classes::semver::{SemVer, SemverError};
use crate::internal::parse_options::Options;

pub fn parse(version: &str, options: impl Into<Options>) -> Option<SemVer> {
    SemVer::new(version, options).ok()
}

// FLAG: JS parse returns an existing SemVer instance unchanged. The typed Rust
// API accepts only source text and cannot preserve JS object identity.
pub fn parse_throw(version: &str, options: impl Into<Options>) -> Result<SemVer, SemverError> {
    SemVer::new(version, options)
}

#[cfg(test)]
mod tests {
    #[test]
    fn invalid_version_is_null_unless_throwing_variant_is_used() {
        assert!(super::parse("nope", false).is_none());
        assert!(super::parse_throw("nope", false).is_err());
    }
}
