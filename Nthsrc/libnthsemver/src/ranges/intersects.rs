use crate::classes::range::Range;
use crate::internal::parse_options::Options;
pub fn intersects(
    a: &str,
    b: &str,
    options: impl Into<Options>,
) -> Result<bool, crate::classes::semver::SemverError> {
    let options = options.into();
    Ok(Range::new(a, options)?.intersects(&Range::new(b, options)?, options))
}
#[cfg(test)]
mod tests {
    #[test]
    fn detects_overlapping_ranges() {
        assert!(super::intersects("^1.0.0", ">=1.5.0 <2.0.0", false).unwrap());
    }
}
