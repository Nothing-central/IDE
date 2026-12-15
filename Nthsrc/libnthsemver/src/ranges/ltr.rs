pub fn ltr(
    version: &str,
    range: &str,
    options: impl Into<crate::internal::parse_options::Options>,
) -> Result<bool, crate::classes::semver::SemverError> {
    crate::ranges::outside::outside(version, range, "<", options)
}
#[cfg(test)]
mod tests {
    #[test]
    fn uses_lesser_side() {
        assert!(super::ltr("0.5.0", "^1.0.0", false).unwrap());
    }
}
