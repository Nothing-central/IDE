use crate::classes::semver::SemverError;
use crate::functions::compare_build::compare_build;
use crate::internal::parse_options::Options;

// FLAG: Rust mutates a slice and returns Result; JavaScript returns the same array.
pub fn sort(versions: &mut [String], options: impl Into<Options>) -> Result<(), SemverError> {
    let options = options.into();
    let mut result = Ok(());
    versions.sort_by(|a, b| match compare_build(a, b, options) {
        Ok(order) => order.cmp(&0),
        Err(e) => {
            result = Err(e);
            std::cmp::Ordering::Equal
        }
    });
    result
}

#[cfg(test)]
mod tests {
    #[test]
    fn stable_sort_includes_build_metadata() {
        let mut v = vec!["1.0.0+b".into(), "1.0.0+a".into()];
        super::sort(&mut v, false).unwrap();
        assert_eq!(v, ["1.0.0+a", "1.0.0+b"]);
    }
}
