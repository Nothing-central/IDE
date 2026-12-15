use crate::classes::semver::SemverError;
use crate::functions::compare_build::compare_build;
use crate::internal::parse_options::Options;

// FLAG: Rust mutates a slice and returns Result; JavaScript returns the same array.
pub fn rsort(versions: &mut [String], options: impl Into<Options>) -> Result<(), SemverError> {
    let options = options.into();
    let mut result = Ok(());
    versions.sort_by(|a, b| match compare_build(b, a, options) {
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
    fn sorts_descending() {
        let mut v = vec!["1.0.0".into(), "2.0.0".into()];
        super::rsort(&mut v, false).unwrap();
        assert_eq!(v[0], "2.0.0");
    }
}
