//! Port of `lib/definitions/definition.js`.

use crate::type_defs::ConfigType;
use crate::value::{Map, Value};

/// The `flatten` behaviour attached to a definition.
///
/// JS stores a function; Rust stores which kind it is and dispatches by key in
/// `definitions::definitions` (a `Vec<Definition>` cannot hold closures without
/// boxing, and the key is unique). FLAG: the dispatch is by key rather than by
/// stored function object, so a definition whose key changed without updating
/// the dispatch table would silently flatten generically.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Flatten {
    /// No `flatten` property: the value is not exported to flat options.
    None,
    /// The shared `flatten` that camel-cases the key.
    Generic,
    /// A definition-specific flattener in `definitions::definitions`.
    Custom,
}

/// The object handed to `new Definition(key, { ... })`, with the same field
/// names.
///
/// The JS `validate()` rejects missing `type`/`description`/`default`/`key` and
/// unknown fields. Rust cannot have a missing struct field and has no unknown
/// fields by construction, so those checks are structural here. FLAG: the
/// runtime messages (`config lacks ${req}: ${key}`,
/// `config defines unknown field ...`) therefore have no Rust counterpart.
#[derive(Clone, Debug)]
pub struct Def {
    pub key: String,
    pub default: Value,
    pub types: Vec<ConfigType>,
    pub description: String,
    pub default_description: Option<String>,
    pub type_description: Option<String>,
    pub deprecated: Option<String>,
    pub exclusive: Vec<String>,
    pub short: Vec<String>,
    pub hint: Option<String>,
    pub usage: Option<String>,
    pub env_export: bool,
    pub flatten: Flatten,
}

impl Default for Def {
    fn default() -> Self {
        Def {
            key: String::new(),
            default: Value::Undefined,
            types: Vec::new(),
            description: String::new(),
            default_description: None,
            type_description: None,
            deprecated: None,
            exclusive: Vec::new(),
            short: Vec::new(),
            hint: None,
            usage: None,
            env_export: true,
            flatten: Flatten::None,
        }
    }
}

/// A validated config definition.
#[derive(Clone, Debug)]
pub struct Definition {
    pub key: String,
    pub default: Value,
    pub types: Vec<ConfigType>,
    pub description: String,
    pub default_description: String,
    pub type_description: String,
    pub deprecated: Option<String>,
    pub exclusive: Vec<String>,
    pub short: Vec<String>,
    pub hint: String,
    pub usage: String,
    pub env_export: bool,
    pub flatten: Flatten,
}

impl Definition {
    /// `new Definition(key, def)`
    pub fn new(key: &str, def: Def) -> Definition {
        // `this.envExport = true; Object.assign(this, def)`
        let env_export = def.env_export;
        // `if (!this.key) throw new Error(...)`; an empty key also means the
        // required `key`/`description` fields were not provided.
        debug_assert!(!key.is_empty(), "config lacks key");
        debug_assert!(!def.description.is_empty(), "config lacks description: {key}");

        let default_description = def
            .default_description
            .unwrap_or_else(|| describe_value(&def.default));
        let type_description = def
            .type_description
            .unwrap_or_else(|| describe_type(&def.types));
        let hint = def.hint.unwrap_or_else(|| {
            if def.types.len() == 1 && def.types[0] == ConfigType::Number {
                "<number>".to_string()
            } else {
                format!("<{key}>")
            }
        });

        let mut definition = Definition {
            key: key.to_string(),
            default: def.default,
            types: def.types,
            description: def.description,
            default_description,
            type_description,
            deprecated: def.deprecated,
            exclusive: def.exclusive,
            short: def.short,
            hint,
            usage: String::new(),
            env_export,
            flatten: def.flatten,
        };
        if let Some(usage) = def.usage {
            definition.usage = usage;
        } else {
            definition.usage = describe_usage(&definition);
        }
        definition
    }

    /// Recompute the derived description fields after a runtime default or
    /// type list changed (`definitions()` does this for env-derived defaults).
    pub fn recompute_descriptions(&mut self) {
        self.default_description = describe_value(&self.default);
        self.type_description = describe_type(&self.types);
    }

    /// `describe()` — the Markdown help block.
    ///
    /// FLAG: `wrap()` clamps to the terminal width through
    /// `process.stdout.columns`. There is no terminal-size dependency in the
    /// workspace, so the width is fixed at the JS fallback of 80 columns
    /// (`Math.min(Math.max(20, undefined) || 80, 80) - 5 == 75`).
    pub fn describe(&self) -> String {
        let description = unindent(&self.description);
        let no_env_export = if self.env_export {
            String::new()
        } else {
            "\nThis value is not exported to the environment for child processes.\n".to_string()
        };
        let deprecated = match &self.deprecated {
            None => String::new(),
            Some(deprecated) => format!("* DEPRECATED: {}\n", unindent(deprecated)),
        };
        let exclusive = if self.exclusive.is_empty() {
            String::new()
        } else {
            format!(
                "\nThis config cannot be used with: `{}`",
                self.exclusive.join("`, `")
            )
        };
        wrap_all(&format!(
            "#### `{}`\n\n* Default: {}\n* Type: {}\n{}\n{}\n{}\n{}",
            self.key,
            unindent(&self.default_description),
            unindent(&self.type_description),
            deprecated,
            description,
            exclusive,
            no_env_export
        ))
    }
}

/// `describeUsage(def)`
fn describe_usage(def: &Definition) -> String {
    let mut key = String::new();
    let short = def.short.first();

    // Single type (`def.type` was not an array). In the Rust model a single
    // type is a one-element list; no JS definition has a literal one-element
    // array as its `type`, so `len == 1` is the equivalent test.
    if def.types.len() == 1 {
        if let Some(short) = short {
            key = format!("-{short}|");
        }
        let single = def.types.first().cloned().unwrap_or(ConfigType::String);
        if single == ConfigType::Boolean && def.default != Value::Bool(false) {
            key = format!("{key}--no-{}", def.key);
        } else {
            key = format!("{key}--{}", def.key);
        }
        if single != ConfigType::Boolean {
            key = format!("{key} {}", def.hint);
        }
        return key;
    }

    key = format!("--{}", def.key);
    if let Some(short) = short {
        key = format!("-{short}|--{}", def.key);
    }

    // Multiple types
    let types = &def.types;
    let multiple = types.contains(&ConfigType::Array);
    let boolean = types.contains(&ConfigType::Boolean);

    // null type means optional; Array/Boolean are not described here
    let described: Vec<&ConfigType> = types
        .iter()
        .filter(|t| !matches!(t, ConfigType::Null | ConfigType::Array | ConfigType::Boolean))
        .collect();

    if described.is_empty() {
        return key;
    }

    let description = if described
        .iter()
        .all(|t| matches!(t, ConfigType::Literal(_)))
    {
        let values: Vec<String> = described
            .iter()
            .filter_map(|t| match t {
                ConfigType::Literal(value) => Some(value.clone()),
                _ => None,
            })
            .filter(|value| !value.is_empty())
            .collect();
        format!("<{}>", values.join("|"))
    } else {
        def.hint.clone()
    };

    if boolean {
        key = format!("--no-{}|{key}", def.key);
    }

    let usage = format!("{key} {description}");
    if multiple {
        format!("{usage} [{usage} ...]")
    } else {
        usage
    }
}

/// `Array.isArray(def.type)` reduced to the Rust model: more than one type.
/// FLAG: a JS definition written as `type: [x]` would be indistinguishable
/// from `type: x` here; the generated table contains neither form.
fn is_multi_type(types: &[ConfigType]) -> bool {
    types.len() > 1
}

/// `describeType(type)`
fn describe_type(types: &[ConfigType]) -> String {
    if is_multi_type(types) {
        let descriptions: Vec<String> = types
            .iter()
            .filter(|t| **t != ConfigType::Array)
            .map(|t| describe_single_type(t))
            .collect();

        // [a] => "a"; [a, b] => "a or b"; [a, b, c] => "a, b, or c"
        let mut descriptions = descriptions;
        let last = if descriptions.len() > 1 {
            vec![descriptions.pop().unwrap()]
        } else {
            Vec::new()
        };
        let oxford = if descriptions.len() > 1 { ", or " } else { " or " };
        let head = descriptions.join(", ");
        let words = [head].into_iter().chain(last).collect::<Vec<_>>().join(oxford);
        let multiple = if types.contains(&ConfigType::Array) {
            " (can be set multiple times)"
        } else {
            ""
        };
        return format!("{words}{multiple}");
    }

    describe_single_type(&types[0])
}

fn describe_single_type(config_type: &ConfigType) -> String {
    match config_type {
        ConfigType::String => "String".to_string(),
        ConfigType::Number => "Number".to_string(),
        ConfigType::Umask => "Octal numeric string in range 0000..0777 (0..511)".to_string(),
        ConfigType::Boolean => "Boolean".to_string(),
        ConfigType::Date => "Date".to_string(),
        ConfigType::Path => "Path".to_string(),
        ConfigType::Semver => "SemVer string".to_string(),
        ConfigType::Url => "URL".to_string(),
        // `switch (type) { ... default: describeValue(type) }`
        ConfigType::Null => "null".to_string(),
        ConfigType::Literal(value) => {
            serde_json::to_string(value).unwrap_or_else(|_| format!("\"{value}\""))
        }
        ConfigType::LiteralNumber(number) => crate::value::js_number(*number),
        ConfigType::LiteralBool(boolean) => boolean.to_string(),
        ConfigType::Array => "Array".to_string(),
    }
}

/// `describeValue(val)` — strings are JSON-quoted, everything else is
/// `String(val)`.
fn describe_value(value: &Value) -> String {
    match value {
        Value::String(_) => value.json_string(),
        other => other.js_string(),
    }
}

/// `unindent(s)`
fn unindent(text: &str) -> String {
    // `s.match(/\n +/)` — the first newline followed by spaces.
    let mut found: Option<String> = None;
    let mut chars = text.char_indices().peekable();
    while let Some((index, ch)) = chars.next() {
        if ch != '\n' {
            continue;
        }
        let mut spaces = String::from("\n");
        while let Some((_, next)) = chars.peek() {
            if *next == ' ' {
                spaces.push(' ');
                chars.next();
            } else {
                break;
            }
        }
        if spaces.len() > 1 {
            found = Some(spaces);
            let _ = index;
            break;
        }
    }
    match found {
        None => text.trim().to_string(),
        Some(pattern) => text.split(&pattern).collect::<Vec<_>>().join("\n").trim().to_string(),
    }
}

/// `wrap(s)` — fixed 75-column inner width, see [`Definition::describe`].
fn wrap(text: &str) -> String {
    const COLS: usize = 75;
    let joined = unindent(text)
        .split([' ', '\n'])
        .filter(|part| !part.is_empty())
        .fold(String::new(), |left, right| {
            let last = left.split('\n').next_back().unwrap_or("");
            let join = if !last.is_empty() && last.len() + right.len() > COLS {
                "\n"
            } else {
                " "
            };
            format!("{left}{join}{right}")
        });
    joined
}

/// `wrapAll(s)` — code blocks and bullet lists are wrapped line by line.
fn wrap_all(text: &str) -> String {
    let mut in_code_block = false;
    text.split("\n\n")
        .map(|block| {
            if in_code_block || block.starts_with("```") {
                in_code_block = !block.ends_with("```");
                return block.to_string();
            }
            if block.starts_with('*') {
                let rest = block[1..].trim();
                let items = rest
                    .split("\n* ")
                    .map(|item| wrap(item).replace('\n', "\n  "))
                    .collect::<Vec<_>>()
                    .join("\n* ");
                format!("* {items}")
            } else {
                wrap(block)
            }
        })
        .collect::<Vec<_>>()
        .join("\n\n")
}

/// `getTypesFromDefinitions` lives on `Config` in JS; the map it builds is also
/// needed by `definitions/index.js`, so the helper is public here.
pub fn types_from_definitions(definitions: &[Definition]) -> (Map, Map) {
    let mut defaults = Map::new();
    let mut deprecated = Map::new();
    for definition in definitions {
        defaults.insert(definition.key.clone(), definition.default.clone());
        if let Some(message) = &definition.deprecated {
            // `def.deprecated.trim().replace(/\n +/, '\n')` — first newline
            // followed by spaces only.
            let trimmed = message.trim();
            let normalized = match trimmed.find('\n') {
                Some(index) => {
                    let mut end = index + 1;
                    for byte in trimmed[index + 1..].bytes() {
                        if byte == b' ' {
                            end += 1;
                        } else {
                            break;
                        }
                    }
                    format!("{}\n{}", &trimmed[..index], &trimmed[end..])
                }
                None => trimmed.to_string(),
            };
            deprecated.insert(definition.key.clone(), Value::String(normalized));
        }
    }
    (defaults, deprecated)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn definition(types: Vec<ConfigType>, default: Value) -> Definition {
        Definition::new(
            "foo",
            Def {
                types,
                default,
                description: "desc".to_string(),
                ..Def::default()
            },
        )
    }

    #[test]
    fn usage_matches_single_and_multi_types() {
        assert_eq!(
            definition(vec![ConfigType::String], Value::str("")).usage,
            "--foo <foo>"
        );
        assert_eq!(
            definition(vec![ConfigType::Boolean], Value::Bool(true)).usage,
            "--no-foo"
        );
        assert_eq!(
            definition(vec![ConfigType::Number], Value::Number(0.0)).hint,
            "<number>"
        );
        assert_eq!(
            definition(
                vec![ConfigType::String, ConfigType::Array],
                Value::List(vec![])
            )
            .usage,
            "--foo <foo> [--foo <foo> ...]"
        );
    }

    #[test]
    fn type_descriptions_read_like_js() {
        assert_eq!(
            definition(vec![ConfigType::Boolean], Value::Bool(false)).type_description,
            "Boolean"
        );
        assert_eq!(
            definition(vec![ConfigType::Null, ConfigType::String], Value::Null)
                .type_description,
            "null or String"
        );
        assert_eq!(
            definition(
                vec![ConfigType::Array, ConfigType::Literal("dev".into())],
                Value::List(vec![])
            )
            .type_description,
            // `describeValue('dev')` JSON-quotes the literal
            "\"dev\" (can be set multiple times)"
        );
    }
}
