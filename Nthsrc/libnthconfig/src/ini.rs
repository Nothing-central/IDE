//! Port of `ini@7.0.0` (`lib/ini.js`), used by `Config#loadFile`/`save`.
//!
//! FLAG: `encode` only implements the option set npm uses
//! (`ini.stringify(obj)` with no options): no alignment, no sorting, `=`
//! separator, `\n` EOL, bracketed arrays. The option plumbing is otherwise
//! ported where it affects output. `decode` is a full port.

use crate::value::{Map, Value};

/// `decode(str, opt = {})`
pub fn parse(input: &str) -> Map {
    let mut out = Map::new();
    // `p` is the current section object; top-level and sections are objects.
    let mut section: Option<String> = None;
    let mut duplicates: std::collections::HashMap<String, usize> =
        std::collections::HashMap::new();

    for line in input.split(['\r', '\n']) {
        let trimmed = line.trim_start();
        if line.is_empty() || trimmed.starts_with(['#', ';']) || trimmed.is_empty() {
            continue;
        }
        if let Some(match_section) = parse_section_line(line) {
            if match_section == "__proto__" {
                // keep parsing the section, but don't attach it
                section = Some("__proto__".to_string());
                continue;
            }
            if !out.contains_key(&match_section) {
                out.insert(match_section.clone(), Value::Object(Map::new()));
            }
            section = Some(match_section);
            continue;
        }

        let Some((raw_key, raw_value)) = parse_key_value(line) else {
            continue;
        };
        let key_raw = unsafe_value(&raw_key);

        // `bracketedArray` defaults to true
        let is_array = key_raw.len() > 2 && key_raw.ends_with("[]");
        let key = if is_array {
            key_raw[..key_raw.len() - 2].to_string()
        } else {
            key_raw.clone()
        };

        if key == "__proto__" {
            continue;
        }

        let value = match raw_value {
            Some(raw) => {
                let unsafe_value = unsafe_value(&raw);
                match unsafe_value.as_str() {
                    "true" => Value::Bool(true),
                    "false" => Value::Bool(false),
                    "null" => Value::Null,
                    _ => Value::String(unsafe_value),
                }
            }
            None => Value::Bool(true),
        };

        let target = match &section {
            Some(section) if section != "__proto__" => match out.get_mut(section) {
                Some(Value::Object(map)) => map,
                _ => continue,
            },
            _ => &mut out,
        };

        if is_array {
            match target.get_mut(&key) {
                None => {
                    target.insert(key.clone(), Value::List(Vec::new()));
                }
                Some(slot) => {
                    if !matches!(slot, Value::List(_)) {
                        let previous = slot.clone();
                        *slot = Value::List(vec![previous]);
                    }
                }
            }
        }

        match target.get_mut(&key) {
            Some(Value::List(items)) => items.push(value),
            _ => {
                target.insert(key, value);
            }
        }
        let _ = &mut duplicates;
    }

    // `{a:{y:1},"a.b":{x:2}}` --> `{a:{y:1,b:{x:2}}}`
    merge_dotted_sections(&mut out);
    out
}

/// `^\[([^\]]*)\]\s*$`
fn parse_section_line(line: &str) -> Option<String> {
    let trimmed = line.trim();
    if trimmed.starts_with('[') && trimmed.ends_with(']') && trimmed.len() >= 2 {
        let inner = &trimmed[1..trimmed.len() - 1];
        if !inner.contains(']') {
            return Some(unsafe_value(inner));
        }
    }
    None
}

/// `^([^=]+)(=(.*))?$`
fn parse_key_value(line: &str) -> Option<(String, Option<String>)> {
    match line.split_once('=') {
        // `^([^=]+)` needs at least one non-`=` character
        Some((key, _)) if key.is_empty() => None,
        Some((key, value)) => Some((key.to_string(), Some(value.to_string()))),
        None => {
            if line.trim().is_empty() {
                None
            } else {
                Some((line.to_string(), None))
            }
        }
    }
}

fn merge_dotted_sections(out: &mut Map) {
    let keys: Vec<String> = out.keys().cloned().collect();
    let mut remove = Vec::new();
    for key in keys {
        let is_object = matches!(out.get(&key), Some(Value::Object(_)));
        if !is_object {
            continue;
        }
        let parts = split_sections(&key, '.');
        if parts.len() <= 1 {
            continue;
        }
        let last = parts[parts.len() - 1].replace("\\.", ".");
        let value = out.get(&key).cloned().unwrap_or(Value::Undefined);
        let mut path: Vec<String> = parts[..parts.len() - 1].to_vec();
        path.push(last);
        insert_nested(out, &path, value);
        remove.push(key);
    }
    for key in remove {
        out.shift_remove(&key);
    }
}

/// `p[part] = Object.create(null)` then descend, writing the leaf value.
fn insert_nested(target: &mut Map, path: &[String], value: Value) {
    let Some((head, rest)) = path.split_first() else {
        return;
    };
    if rest.is_empty() {
        target.insert(head.clone(), value);
        return;
    }
    if head == "__proto__" {
        return;
    }
    if !matches!(target.get(head), Some(Value::Object(_))) {
        target.insert(head.clone(), Value::Object(Map::new()));
    }
    if let Some(Value::Object(child)) = target.get_mut(head) {
        insert_nested(child, rest, value);
    }
}

/// `splitSections(str, separator)`
fn split_sections(text: &str, separator: char) -> Vec<String> {
    let mut sections = Vec::new();
    let mut last_separator = 0;
    let mut last_match = 0;
    let bytes = text.as_bytes();
    let sep = separator as u8;
    loop {
        let mut next = None;
        let mut index = last_match;
        while index < bytes.len() {
            if bytes[index] == sep {
                next = Some(index);
                break;
            }
            index += 1;
        }
        match next {
            Some(next_index) => {
                last_match = next_index + 1;
                if next_index > 0 && bytes[next_index - 1] == b'\\' {
                    continue;
                }
                sections.push(text[last_separator..next_index].to_string());
                last_separator = next_index + 1;
            }
            None => break,
        }
    }
    sections.push(text[last_separator..].to_string());
    sections
}

/// `encode(obj)` — `ini.stringify(obj)` with npm's default options.
pub fn stringify(object: &Map) -> String {
    encode(object, None, false)
}

fn encode(object: &Map, section: Option<&str>, _is_child: bool) -> String {
    let mut out = String::new();
    let mut children: Vec<String> = Vec::new();

    for (key, value) in object {
        match value {
            Value::List(items) => {
                for item in items {
                    out.push_str(&format!("{}[]={}\n", safe_str(key), safe(item)));
                }
            }
            Value::Object(_) => children.push(key.clone()),
            other => {
                out.push_str(&format!("{}={}\n", safe_str(key), safe(other)));
            }
        }
    }

    if let Some(section) = section {
        if !out.is_empty() {
            out = format!("[{}]\n{}", safe_str(section), out);
        }
    }

    for child in children {
        let joined = split_sections(&child, '.')
            .iter()
            .map(|part| part.replace('.', "\\."))
            .collect::<Vec<_>>()
            .join("\\.");
        let section_name = match section {
            Some(parent) => format!("{parent}.{joined}"),
            None => joined,
        };
        let value = match object.get(&child) {
            Some(Value::Object(map)) => map,
            _ => continue,
        };
        let encoded = encode(value, Some(&section_name), true);
        if !out.is_empty() && !encoded.is_empty() {
            out.push('\n');
        }
        out.push_str(&encoded);
    }

    out
}

fn safe(value: &Value) -> String {
    match value {
        Value::String(text) => safe_str(text),
        Value::Undefined => "undefined".to_string(),
        Value::Null => "null".to_string(),
        Value::Bool(boolean) => boolean.to_string(),
        Value::Number(number) => crate::value::js_number(*number),
        Value::Date(ms) => crate::value::js_number(*ms),
        Value::List(_) | Value::Object(_) => "null".to_string(),
    }
}

fn safe_str(text: &str) -> String {
    let quoted = (text.starts_with('"') && text.ends_with('"') && text.len() > 1)
        || (text.starts_with('\'') && text.ends_with('\'') && text.len() > 1);
    if text.contains(['=', '\r', '\n'])
        || text.starts_with('[')
        || quoted
        || text != text.trim()
        || text.contains([';', '#'])
    {
        // `safe` first escapes `;`/`#` for unquoted values; quoted input goes
        // through JSON.stringify, which also escapes those characters only
        // when needed. JSON.stringify is the branch taken for characters that
        // would otherwise break the line format.
        if text.contains([';', '#']) && !text.contains(['"', '\n', '\r']) {
            return text.replace(';', "\\;").replace('#', "\\#");
        }
        return serde_json::to_string(text).unwrap_or_else(|_| text.to_string());
    }
    text.to_string()
}

/// `unsafe(val)` — strip quotes/escapes and inline comments.
fn unsafe_value(value: &str) -> String {
    let mut value = value.trim().to_string();
    if (value.starts_with('"') && value.ends_with('"') && value.len() >= 2)
        || (value.starts_with('\'') && value.ends_with('\'') && value.len() >= 2)
    {
        if value.starts_with('\'') {
            value = value[1..value.len() - 1].to_string();
        }
        if let Ok(parsed) = serde_json::from_str::<serde_json::Value>(&value) {
            return match parsed {
                serde_json::Value::String(text) => text,
                other => other.to_string(),
            };
        }
        return value;
    }

    let mut escapes = false;
    let mut unescaped = String::new();
    for character in value.chars() {
        if escapes {
            if "\\;#".contains(character) {
                unescaped.push(character);
            } else {
                unescaped.push('\\');
                unescaped.push(character);
            }
            escapes = false;
        } else if ";#".contains(character) {
            break;
        } else if character == '\\' {
            escapes = true;
        } else {
            unescaped.push(character);
        }
    }
    if escapes {
        unescaped.push('\\');
    }
    unescaped.trim().to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_basic_ini() {
        let parsed = parse("a=1\nb[]=x\nb[]=y\n[s]\nc\n");
        assert_eq!(parsed.get("a"), Some(&Value::str("1")));
        assert_eq!(
            parsed.get("b"),
            Some(&Value::List(vec![Value::str("x"), Value::str("y")]))
        );
        assert_eq!(
            parsed.get("s").and_then(Value::as_object).and_then(|map| map.get("c")),
            Some(&Value::Bool(true))
        );
    }

    #[test]
    fn parses_booleans_and_comments() {
        let parsed = parse("x=true\ny=false\nz=null\nk=v ; comment\n# c\n");
        assert_eq!(parsed.get("x"), Some(&Value::Bool(true)));
        assert_eq!(parsed.get("y"), Some(&Value::Bool(false)));
        assert_eq!(parsed.get("z"), Some(&Value::Null));
        assert_eq!(parsed.get("k"), Some(&Value::str("v")));
    }

    #[test]
    fn stringify_round_trips() {
        let mut object = Map::new();
        object.insert("a".to_string(), Value::Bool(true));
        object.insert("b".to_string(), Value::List(vec![Value::str("x")]));
        object.insert("c".to_string(), Value::str("hello world"));
        let text = stringify(&object);
        assert_eq!(text, "a=true\nb[]=x\nc=hello world\n");
        let parsed = parse(&text);
        assert_eq!(parsed.get("c"), Some(&Value::str("hello world")));
    }
}
