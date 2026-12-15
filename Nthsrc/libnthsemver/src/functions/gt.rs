pub fn gt(
    a: &str,
    b: &str,
    options: impl Into<crate::internal::parse_options::Options>,
) -> Result<bool, crate::classes::semver::SemverError> {
    Ok(crate::functions::compare::compare(a, b, options)? > 0)
}
#[cfg(test)]
mod tests {
    #[test]
    fn compares_greater_than() {
        assert!(super::gt("2.0.0", "1.0.0", false).unwrap());
    }
}
