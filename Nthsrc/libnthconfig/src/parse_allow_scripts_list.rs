//! Port of `lib/parse-allow-scripts-list.js`.

use crate::value::Value;

/// Parse an `allow-scripts` raw config value (string or array of strings) into
/// a flat list of trimmed entries.
pub fn parse_allow_scripts_list(raw: &Value) -> Vec<String> {
    let entries: Vec<&Value> = match raw {
        Value::List(items) => items.iter().collect(),
        Value::String(_) => vec![raw],
        _ => Vec::new(),
    };

    let mut parts = Vec::new();
    for entry in entries {
        let Value::String(text) = entry else {
            continue;
        };
        for part in text.split(',') {
            let trimmed = part.trim();
            if !trimmed.is_empty() {
                parts.push(trimmed.to_string());
            }
        }
    }
    parts
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splits_and_trims() {
        assert_eq!(
            parse_allow_scripts_list(&Value::str("a, b,,c ")),
            ["a", "b", "c"]
        );
        assert_eq!(
            parse_allow_scripts_list(&Value::List(vec![
                Value::str("x,y"),
                Value::Number(1.0),
                Value::str(" z ")
            ])),
            ["x", "y", "z"]
        );
        assert!(parse_allow_scripts_list(&Value::Null).is_empty());
    }
}
