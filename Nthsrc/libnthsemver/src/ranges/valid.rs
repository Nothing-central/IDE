use crate::classes::range::Range;
use crate::internal::parse_options::Options;
pub fn valid_range(range: &str, options: impl Into<Options>) -> Option<String> {
    Range::new(range, options).ok().map(|r| {
        let value = r.range();
        if value.is_empty() {
            "*".into()
        } else {
            value
        }
    })
}
#[cfg(test)]
mod tests {
    #[test]
    fn normalizes_any_to_star() {
        assert_eq!(super::valid_range("*", false).as_deref(), Some("*"));
    }
}
