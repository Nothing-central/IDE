use crate::functions::parse::parse;
use crate::internal::parse_options::Options;

pub fn valid(version: &str, options: impl Into<Options>) -> Option<String> {
    parse(version, options).map(|v| v.version)
}

#[cfg(test)]
mod tests {
    #[test]
    fn returns_normalized_version_or_none() {
        assert_eq!(super::valid("v1.2.3", false).as_deref(), Some("1.2.3"));
        assert_eq!(super::valid("x", false), None);
    }
}
