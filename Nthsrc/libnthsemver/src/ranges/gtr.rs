pub fn gtr(
    version: &str,
    range: &str,
    options: impl Into<crate::internal::parse_options::Options>,
) -> Result<bool, crate::classes::semver::SemverError> {
    crate::ranges::outside::outside(version, range, ">", options)
}
#[cfg(test)]
mod tests {
    #[test]
    fn uses_greater_side() {
        assert!(super::gtr("3.0.0", "^1.0.0", false).unwrap());
    }
}
