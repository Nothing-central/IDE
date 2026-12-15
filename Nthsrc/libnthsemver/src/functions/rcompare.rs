pub fn rcompare(
    a: &str,
    b: &str,
    options: impl Into<crate::internal::parse_options::Options>,
) -> Result<i8, crate::classes::semver::SemverError> {
    crate::functions::compare::compare(b, a, options)
}

#[cfg(test)]
mod tests {
    #[test]
    fn reverses_order() {
        assert_eq!(super::rcompare("1.0.0", "2.0.0", false).unwrap(), 1);
    }
}
