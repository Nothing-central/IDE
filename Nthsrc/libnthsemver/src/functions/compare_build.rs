use crate::classes::semver::{SemVer, SemverError};
use crate::internal::parse_options::Options;

pub fn compare_build(a: &str, b: &str, options: impl Into<Options>) -> Result<i8, SemverError> {
    let options = options.into();
    let a = SemVer::new(a, options)?;
    let b = SemVer::new(b, options)?;
    let result = a.compare(&b);
    Ok(if result == 0 {
        a.compare_build(&b)
    } else {
        result
    })
}

#[cfg(test)]
mod tests {
    #[test]
    fn compares_build_after_precedence() {
        assert_eq!(
            super::compare_build("1.0.0+1", "1.0.0+2", false).unwrap(),
            -1
        );
    }
}
