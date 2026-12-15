pub fn gte(
    a: &str,
    b: &str,
    options: impl Into<crate::internal::parse_options::Options>,
) -> Result<bool, crate::classes::semver::SemverError> {
    Ok(crate::functions::compare::compare(a, b, options)? >= 0)
}
#[cfg(test)]
mod tests {
    #[test]
    fn compares_greater_or_equal() {
        assert!(super::gte("1.0.0", "1.0.0", false).unwrap());
    }
}
