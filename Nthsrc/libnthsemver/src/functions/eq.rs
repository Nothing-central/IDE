pub fn eq(
    a: &str,
    b: &str,
    options: impl Into<crate::internal::parse_options::Options>,
) -> Result<bool, crate::classes::semver::SemverError> {
    Ok(crate::functions::compare::compare(a, b, options)? == 0)
}
#[cfg(test)]
mod tests {
    #[test]
    fn matches_equal_precedence() {
        assert!(super::eq("1.0.0+a", "1.0.0+b", false).unwrap());
    }
}
