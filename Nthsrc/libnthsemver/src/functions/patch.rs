use crate::classes::semver::{SemVer, SemverError};
pub fn patch(version: &str, loose: bool) -> Result<u64, SemverError> {
    Ok(SemVer::new(version, loose)?.patch)
}
#[cfg(test)]
mod tests {
    #[test]
    fn extracts_patch() {
        assert_eq!(super::patch("1.2.3", false).unwrap(), 3);
    }
}
