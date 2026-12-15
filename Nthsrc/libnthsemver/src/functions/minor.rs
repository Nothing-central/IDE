use crate::classes::semver::{SemVer, SemverError};
pub fn minor(version: &str, loose: bool) -> Result<u64, SemverError> {
    Ok(SemVer::new(version, loose)?.minor)
}
#[cfg(test)]
mod tests {
    #[test]
    fn extracts_minor() {
        assert_eq!(super::minor("1.2.3", false).unwrap(), 2);
    }
}
