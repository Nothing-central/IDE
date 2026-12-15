use crate::functions::parse::parse;
use crate::internal::parse_options::Options;

pub fn clean(version: &str, options: impl Into<Options>) -> Option<String> {
    let cleaned = crate::internal::constants::trim_ecmascript_whitespace(version)
        .trim_start_matches(['=', 'v']);
    parse(cleaned, options).map(|v| v.version)
}

#[cfg(test)]
mod tests {
    #[test]
    fn strips_supported_prefixes_and_whitespace() {
        assert_eq!(super::clean(" =v1.2.3 ", false).as_deref(), Some("1.2.3"));
    }
}
