pub const SEMVER_SPEC_VERSION: &str = "2.0.0";
pub const MAX_LENGTH: usize = 256;
pub const MAX_SAFE_INTEGER: u64 = 9_007_199_254_740_991;
pub const MAX_SAFE_COMPONENT_LENGTH: usize = 16;
pub const MAX_SAFE_BUILD_LENGTH: usize = MAX_LENGTH - 6;
pub const WHITESPACE_CHARACTERS: &[char] = &[
    '\t', '\n', '\u{000b}', '\u{000c}', '\r', ' ', '\u{00a0}', '\u{1680}', '\u{2000}', '\u{2001}',
    '\u{2002}', '\u{2003}', '\u{2004}', '\u{2005}', '\u{2006}', '\u{2007}', '\u{2008}', '\u{2009}',
    '\u{200a}', '\u{2028}', '\u{2029}', '\u{202f}', '\u{205f}', '\u{3000}', '\u{feff}',
];
pub const RELEASE_TYPES: &[&str] = &[
    "major",
    "premajor",
    "minor",
    "preminor",
    "patch",
    "prepatch",
    "prerelease",
];
pub const FLAG_INCLUDE_PRERELEASE: u8 = 0b001;
pub const FLAG_LOOSE: u8 = 0b010;

pub fn is_ecmascript_whitespace(c: char) -> bool {
    WHITESPACE_CHARACTERS.contains(&c)
}

pub fn trim_ecmascript_whitespace(value: &str) -> &str {
    value.trim_matches(is_ecmascript_whitespace)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn version_constants_match_upstream() {
        assert_eq!(SEMVER_SPEC_VERSION, "2.0.0");
        assert_eq!(MAX_LENGTH, 256);
        assert_eq!(MAX_SAFE_INTEGER, 9_007_199_254_740_991);
        assert_eq!(MAX_SAFE_COMPONENT_LENGTH, 16);
        assert_eq!(MAX_SAFE_BUILD_LENGTH, 250);
        assert_eq!(RELEASE_TYPES.len(), 7);
        assert!(is_ecmascript_whitespace('\u{feff}'));
        assert!(!is_ecmascript_whitespace('\u{0085}'));
    }
}
