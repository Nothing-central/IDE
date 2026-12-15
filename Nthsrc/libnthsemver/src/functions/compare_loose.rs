pub fn compare_loose(a: &str, b: &str) -> Result<i8, crate::classes::semver::SemverError> {
    crate::functions::compare::compare(a, b, true)
}

#[cfg(test)]
mod tests {
    #[test]
    fn accepts_loose_versions() {
        assert_eq!(super::compare_loose("01.0.0", "1.0.0").unwrap(), 0);
    }
}
