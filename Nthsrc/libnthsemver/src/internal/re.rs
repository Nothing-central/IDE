use crate::internal::constants::{MAX_LENGTH, MAX_SAFE_BUILD_LENGTH, MAX_SAFE_COMPONENT_LENGTH};
use std::collections::BTreeMap;

pub const LETTERDASHNUMBER: &str = "[a-zA-Z0-9-]";

// FLAG: Upstream compiles these sources into JavaScript RegExp instances at
// module load. This port exposes token strings and parses versions manually.
const TOKEN_NAMES: &[&str] = &[
    "NUMERICIDENTIFIER",
    "NUMERICIDENTIFIERLOOSE",
    "NONNUMERICIDENTIFIER",
    "MAINVERSION",
    "MAINVERSIONLOOSE",
    "PRERELEASEIDENTIFIER",
    "PRERELEASEIDENTIFIERLOOSE",
    "PRERELEASE",
    "PRERELEASELOOSE",
    "BUILDIDENTIFIER",
    "BUILD",
    "FULLPLAIN",
    "FULL",
    "LOOSEPLAIN",
    "LOOSE",
    "GTLT",
    "XRANGEIDENTIFIERLOOSE",
    "XRANGEIDENTIFIER",
    "XRANGEPLAIN",
    "XRANGEPLAINLOOSE",
    "XRANGE",
    "XRANGELOOSE",
    "COERCEPLAIN",
    "COERCE",
    "COERCEFULL",
    "COERCERTL",
    "COERCERTLFULL",
    "LONETILDE",
    "TILDETRIM",
    "TILDE",
    "TILDELOOSE",
    "LONECARET",
    "CARETTRIM",
    "CARET",
    "CARETLOOSE",
    "COMPARATORLOOSE",
    "COMPARATOR",
    "COMPARATORTRIM",
    "HYPHENRANGE",
    "HYPHENRANGELOOSE",
    "STAR",
    "GTE0",
    "GTE0PRE",
];

pub fn tokens() -> BTreeMap<&'static str, usize> {
    TOKEN_NAMES
        .iter()
        .enumerate()
        .map(|(i, name)| (*name, i))
        .collect()
}

pub fn token_sources() -> BTreeMap<&'static str, String> {
    let mut t = Vec::new();
    let mut put = |name, value: String| t.push((name, value));
    let numeric = "0|[1-9]\\d*".to_owned();
    let numeric_loose = "\\d+".to_owned();
    let nonnumeric = format!("\\d*[a-zA-Z-]{LETTERDASHNUMBER}*");
    put("NUMERICIDENTIFIER", numeric.clone());
    put("NUMERICIDENTIFIERLOOSE", numeric_loose.clone());
    put("NONNUMERICIDENTIFIER", nonnumeric.clone());
    let main = format!("({numeric})\\.({numeric})\\.({numeric})");
    let main_loose = format!("({numeric_loose})\\.({numeric_loose})\\.({numeric_loose})");
    put("MAINVERSION", main.clone());
    put("MAINVERSIONLOOSE", main_loose.clone());
    let pre_id = format!("(?:{nonnumeric}|{numeric})");
    let pre_id_loose = format!("(?:{nonnumeric}|{numeric_loose})");
    put("PRERELEASEIDENTIFIER", pre_id.clone());
    put("PRERELEASEIDENTIFIERLOOSE", pre_id_loose.clone());
    let pre = format!("(?:-({pre_id}(?:\\.{pre_id})*))");
    let pre_loose = format!("(?:-?({pre_id_loose}(?:\\.{pre_id_loose})*))");
    put("PRERELEASE", pre.clone());
    put("PRERELEASELOOSE", pre_loose.clone());
    let build_id = format!("{LETTERDASHNUMBER}+");
    put("BUILDIDENTIFIER", build_id.clone());
    let build = format!("(?:\\+({build_id}(?:\\.{build_id})*))");
    put("BUILD", build.clone());
    let full_plain = format!("v?{main}{pre}?{build}?");
    let full = format!("^{full_plain}$");
    let loose_plain = format!("[v=\\s]*{main_loose}{pre_loose}?{build}?");
    let loose = format!("^{loose_plain}$");
    put("FULLPLAIN", full_plain.clone());
    put("FULL", full);
    put("LOOSEPLAIN", loose_plain.clone());
    put("LOOSE", loose);
    let gtlt = "((?:<|>)?=?)".to_owned();
    put("GTLT", gtlt.clone());
    let xrange_id_loose = format!("{numeric_loose}|x|X|\\*");
    let xrange_id = format!("{numeric}|x|X|\\*");
    put("XRANGEIDENTIFIERLOOSE", xrange_id_loose.clone());
    put("XRANGEIDENTIFIER", xrange_id.clone());
    let xrange_plain = format!(
        "[v=\\s]*({xrange_id})(?:\\.({xrange_id})(?:\\.({xrange_id})(?:{pre})?{build}?)?)?"
    );
    let xrange_plain_loose = format!("[v=\\s]*({xrange_id_loose})(?:\\.({xrange_id_loose})(?:\\.({xrange_id_loose})(?:{pre_loose})?{build}?)?)?");
    put("XRANGEPLAIN", xrange_plain.clone());
    put("XRANGEPLAINLOOSE", xrange_plain_loose.clone());
    put("XRANGE", format!("^{gtlt}\\s*{xrange_plain}$"));
    put("XRANGELOOSE", format!("^{gtlt}\\s*{xrange_plain_loose}$"));
    let coerce_plain = format!(
        "(^|[^\\d])(\\d{{1,{MAX_SAFE_COMPONENT_LENGTH}}})(?:\\.(\\d{{1,{MAX_SAFE_COMPONENT_LENGTH}}}))?(?:\\.(\\d{{1,{MAX_SAFE_COMPONENT_LENGTH}}}))?"
    );
    let coerce = format!("{coerce_plain}(?:$|[^\\d])");
    let coerce_full = format!("{coerce_plain}(?:{pre})?(?:{build})?(?:$|[^\\d])");
    put("COERCEPLAIN", coerce_plain.clone());
    put("COERCE", coerce.clone());
    put("COERCEFULL", coerce_full.clone());
    put("COERCERTL", coerce.clone());
    put("COERCERTLFULL", coerce_full);
    let lone_tilde = "(?:~>?)".to_owned();
    put("LONETILDE", lone_tilde.clone());
    put("TILDETRIM", format!("(\\s*){lone_tilde}\\s+"));
    put("TILDE", format!("^{lone_tilde}{xrange_plain}$"));
    put("TILDELOOSE", format!("^{lone_tilde}{xrange_plain_loose}$"));
    let lone_caret = "(?:\\^)".to_owned();
    put("LONECARET", lone_caret.clone());
    put("CARETTRIM", format!("(\\s*){lone_caret}\\s+"));
    put("CARET", format!("^{lone_caret}{xrange_plain}$"));
    put("CARETLOOSE", format!("^{lone_caret}{xrange_plain_loose}$"));
    put("COMPARATORLOOSE", format!("^{gtlt}\\s*({loose_plain})$|^$"));
    put("COMPARATOR", format!("^{gtlt}\\s*({full_plain})$|^$"));
    put(
        "COMPARATORTRIM",
        format!("(\\s*){gtlt}\\s*({loose_plain}|{xrange_plain})"),
    );
    let hyphen = format!("^\\s*({xrange_plain})\\s+-\\s+({xrange_plain})\\s*$");
    let hyphen_loose = format!("^\\s*({xrange_plain_loose})\\s+-\\s+({xrange_plain_loose})\\s*$");
    put("HYPHENRANGE", hyphen);
    put("HYPHENRANGELOOSE", hyphen_loose);
    put("STAR", "(<|>)?=?\\s*\\*".to_owned());
    put("GTE0", "^\\s*>=\\s*0\\.0\\.0\\s*$".to_owned());
    put("GTE0PRE", "^\\s*>=\\s*0\\.0\\.0-0\\s*$".to_owned());
    t.into_iter().collect()
}

pub fn source_list() -> Vec<String> {
    let sources = token_sources();
    TOKEN_NAMES
        .iter()
        .map(|name| sources[*name].clone())
        .collect()
}

pub fn safe_token_sources() -> BTreeMap<&'static str, String> {
    token_sources()
        .into_iter()
        .map(|(name, mut source)| {
            for (token, max) in [
                ("\\s", 1usize),
                ("\\d", MAX_LENGTH),
                (LETTERDASHNUMBER, MAX_SAFE_BUILD_LENGTH),
            ] {
                source = source.replace(&format!("{token}*"), &format!("{token}{{0,{max}}}"));
                source = source.replace(&format!("{token}+"), &format!("{token}{{1,{max}}}"));
            }
            (name, source)
        })
        .collect()
}

pub fn safe_source_list() -> Vec<String> {
    let sources = safe_token_sources();
    TOKEN_NAMES
        .iter()
        .map(|name| sources[*name].clone())
        .collect()
}

#[cfg(test)]
mod tests {
    #[test]
    fn token_table_matches_upstream_shape_and_safe_expansions() {
        assert_eq!(super::tokens()["NUMERICIDENTIFIER"], 0);
        assert_eq!(super::tokens().len(), 43);
        assert_eq!(super::token_sources().len(), 43);
        assert!(super::safe_token_sources()["FULL"].contains("{0,256}"));
    }
}
