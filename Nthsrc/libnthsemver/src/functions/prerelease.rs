use crate::classes::semver::{Identifier, SemVer};
use crate::internal::parse_options::Options;
pub fn prerelease(version: &str, options: impl Into<Options>) -> Option<Vec<Identifier>> {
    let parsed = SemVer::new(version, options).ok()?;
    (!parsed.prerelease.is_empty()).then_some(parsed.prerelease)
}
#[cfg(test)]
mod tests {
    #[test]
    fn returns_prerelease_identifiers() {
        assert_eq!(super::prerelease("1.0.0-beta.2", false).unwrap().len(), 2);
    }
}
