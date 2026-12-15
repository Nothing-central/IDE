use crate::classes::semver::SemVer;
use crate::internal::constants::RELEASE_TYPES;
use crate::internal::parse_options::Options;

pub fn truncate(version: &str, truncation: &str, options: impl Into<Options>) -> Option<String> {
    if !RELEASE_TYPES.contains(&truncation) {
        return None;
    }
    let mut version = SemVer::new(version, options).ok()?;
    if truncation.starts_with("pre") {
        return Some(version.version);
    }
    version.prerelease.clear();
    match truncation {
        "major" => {
            version.minor = 0;
            version.patch = 0;
        }
        "minor" => version.patch = 0,
        _ => {}
    }
    Some(version.format())
}
#[cfg(test)]
mod tests {
    #[test]
    fn truncates_components() {
        assert_eq!(
            super::truncate("1.2.3-beta", "minor", false).as_deref(),
            Some("1.2.0")
        );
    }
}
