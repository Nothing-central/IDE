use crate::classes::semver::{IdentifierBase, SemVer, SemverError};
use crate::internal::parse_options::Options;

pub fn inc(
    version: &str,
    release: &str,
    options: impl Into<Options>,
    identifier: Option<&str>,
    identifier_base: Option<IdentifierBase>,
) -> Option<String> {
    let mut parsed = SemVer::new(version, options).ok()?;
    parsed.inc(release, identifier, identifier_base).ok()?;
    Some(parsed.version)
}

pub fn inc_result(
    version: &str,
    release: &str,
    options: impl Into<Options>,
    identifier: Option<&str>,
    identifier_base: Option<IdentifierBase>,
) -> Result<String, SemverError> {
    let mut parsed = SemVer::new(version, options)?;
    parsed.inc(release, identifier, identifier_base)?;
    Ok(parsed.version)
}

#[cfg(test)]
mod tests {
    #[test]
    fn wraps_invalid_inputs_as_none() {
        assert_eq!(
            super::inc("1.2.3", "minor", false, None, None).as_deref(),
            Some("1.3.0")
        );
        assert_eq!(super::inc("bad", "patch", false, None, None), None);
    }
}
