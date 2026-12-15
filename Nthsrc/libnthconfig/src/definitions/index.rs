//! Port of `lib/definitions/index.js`.
//!
//! `flatten` copies every definition's flattened value into `flatOptions` and
//! passes scoped registries / registry-specific nerf-darted keys through
//! verbatim.

use super::definition::Flatten;
use super::definitions::{definitions, Definitions};
use crate::value::{Map, Value};

/// `module.exports = { defaults, definitions, flatten, nerfDarts, proxyEnv, shorthands }`
pub struct DefinitionSet;

impl DefinitionSet {
    pub fn defaults() -> Map {
        let mut defaults = Map::new();
        for definition in definitions().iter() {
            defaults.insert(definition.key.clone(), definition.default.clone());
        }
        defaults
    }

    pub fn definitions() -> &'static Definitions {
        definitions()
    }

    /// `flatten(obj, flat = {})`
    ///
    /// FLAG: `obj` is `&mut Map` because several flatteners write derived keys
    /// back onto the source object (`otp` → `auth-type`, `save-prefix`,
    /// `quad`-state aliases), which the JS flattener also does.
    pub fn flatten(object: &mut Map, flat: &mut Map) {
        flatten(object, flat)
    }

    /// `nerfDarts`
    pub fn nerf_darts() -> Vec<&'static str> {
        vec![
            "_auth",
            "_authToken",
            "_password",
            "certfile",
            "email",
            "keyfile",
            "username",
        ]
    }

    /// `proxyEnv`
    pub fn proxy_env() -> Vec<&'static str> {
        vec!["http_proxy", "https_proxy", "proxy", "no_proxy"]
    }

    /// `shorthands`
    ///
    /// FLAG: the JS values are `string | string[]`; nopt splits strings on
    /// whitespace lazily. The Rust port stores the already-split form, so the
    /// lazily-mutated `shorthands[arg]` property in `resolveShort` has no
    /// counterpart.
    pub fn shorthands() -> Map<Vec<String>> {
        let mut shorthands: Map<Vec<String>> = Map::new();
        let entries: [(&str, &[&str]); 19] = [
            ("enjoy-by", &["--before"]),
            ("d", &["--loglevel", "info"]),
            ("dd", &["--loglevel", "verbose"]),
            ("ddd", &["--loglevel", "silly"]),
            ("quiet", &["--loglevel", "warn"]),
            ("q", &["--loglevel", "warn"]),
            ("s", &["--loglevel", "silent"]),
            ("silent", &["--loglevel", "silent"]),
            ("verbose", &["--loglevel", "verbose"]),
            ("desc", &["--description"]),
            ("help", &["--usage"]),
            ("local", &["--no-global"]),
            ("n", &["--no-yes"]),
            ("no", &["--no-yes"]),
            ("porcelain", &["--parseable"]),
            ("readonly", &["--read-only"]),
            ("reg", &["--registry"]),
            ("iwr", &["--include-workspace-root"]),
            ("ws", &["--workspaces"]),
        ];
        for (name, expansion) in entries {
            shorthands.insert(
                name.to_string(),
                expansion.iter().map(|item| item.to_string()).collect(),
            );
        }

        // `...definitionProps.shorthands` comes last, so definition shorthands
        // win over the static aliases above.
        for definition in definitions().iter() {
            for short in &definition.short {
                shorthands.insert(short.clone(), vec![format!("--{}", definition.key)]);
            }
        }
        shorthands
    }
}

/// `flatten(obj, flat = {})`
pub fn flatten(object: &mut Map, flat: &mut Map) {
    let definitions = definitions();
    let keys: Vec<String> = object.keys().cloned().collect();
    for key in keys {
        match definitions.get(&key) {
            Some(definition) if definition.flatten != Flatten::None => {
                super::definitions::flatten_definition(definition, object, flat);
            }
            _ if is_registry_key(&key) => {
                if let Some(value) = object.get(&key) {
                    flat.insert(key.clone(), value.clone());
                }
            }
            _ => {}
        }
    }
}

/// `/@.*:registry$/i || /^\/\//`
fn is_registry_key(key: &str) -> bool {
    key.starts_with("//")
        || (key.starts_with('@')
            && key
                .to_lowercase()
                .ends_with(":registry"))
}

/// Exposed for callers that build a plain map (`Config::flat`).
pub fn default_flat_value() -> Value {
    Value::Object(Map::new())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shorthands_include_definition_letters() {
        let shorthands = DefinitionSet::shorthands();
        assert_eq!(shorthands.get("g"), Some(&vec!["--global".to_string()]));
        // the static alias is overridden/extended by the definition entry
        assert_eq!(shorthands.get("reg"), Some(&vec!["--registry".to_string()]));
        assert_eq!(shorthands.get("d"), Some(&vec!["--loglevel".to_string(), "info".to_string()]));
    }

    #[test]
    fn flatten_copies_scoped_registries() {
        let mut object = Map::new();
        object.insert("@scope:registry".to_string(), Value::str("https://r.example/"));
        object.insert("//r.example/:_auth".to_string(), Value::str("x"));
        let mut flat = Map::new();
        flatten(&mut object, &mut flat);
        assert!(flat.contains_key("@scope:registry"));
        assert!(flat.contains_key("//r.example/:_auth"));
    }
}
