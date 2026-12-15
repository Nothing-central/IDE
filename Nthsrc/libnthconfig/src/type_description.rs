//! Port of `lib/type-description.js`.
//!
//! JS walks `typeDefs` and compares `type === t` (constructor identity). The
//! Rust port reads the same descriptions straight off [`ConfigType`] because
//! the identity *is* the enum. The JS fallthrough returns the type itself for
//! values with no description; those become the type's name here (see the flag
//! on [`ConfigType::name`]).

use crate::type_defs::ConfigType;

/// `typeDescription(t)`
pub fn type_description(config_type: &ConfigType) -> Vec<String> {
    vec![match config_type.description() {
        Some(description) => description.to_string(),
        None => config_type.name(),
    }]
}

/// `module.exports = t => [].concat(typeDescription(t)).filter(t => t !== undefined)`
///
/// `undefined` never appears in the Rust model (every `ConfigType` maps to a
/// string), so the filter is a no-op and is kept only as documentation.
pub fn type_descriptions(types: &[ConfigType]) -> Vec<String> {
    let mut out = Vec::new();
    for config_type in types {
        out.extend(type_description(config_type));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn descriptions_match_type_defs() {
        assert_eq!(
            type_descriptions(&[ConfigType::Semver]),
            ["full valid SemVer string"]
        );
        assert_eq!(
            type_descriptions(&[ConfigType::Literal("public".to_string())]),
            ["public"]
        );
    }
}
