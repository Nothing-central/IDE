use crate::classes::semver::{SemVer, SemverError};
pub fn major(version: &str, loose: bool) -> Result<u64, SemverError> {
    Ok(SemVer::new(version, loose)?.major)
}
#[cfg(test)]
mod tests {
    #[test]
    fn extracts_major() {
        assert_eq!(super::major("1.2.3", false).unwrap(), 1);
    }
}
