use crate::classes::range::Range;
use crate::classes::semver::SemverError;
use crate::internal::parse_options::Options;
pub fn to_comparators(
    range: &str,
    options: impl Into<Options>,
) -> Result<Vec<Vec<String>>, SemverError> {
    Ok(Range::new(range, options)?
        .set
        .into_iter()
        .map(|set| set.into_iter().map(|c| c.value).collect())
        .collect())
}
#[cfg(test)]
mod tests {
    #[test]
    fn exports_each_disjunction_as_a_set() {
        assert_eq!(
            super::to_comparators("1.0.0 || 2.0.0", false)
                .unwrap()
                .len(),
            2
        );
    }
}
