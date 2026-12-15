//! Port of `lib/utils/key-values.js`.
//!
//! `logObject` iterates an object's entries in insertion order, so the port uses
//! `serde_json::Map` with the `preserve_order` feature (already enabled for this
//! crate) rather than a `HashMap`.

use libnthchalk::Chalk;
use libnthproclog::{output, Meta};
use serde_json::Value;

/// `(key, value, chalk) => string | null` — returning `None` skips the line.
pub type Predicate<'a> = dyn Fn(&str, &Value, &Chalk) -> Option<String> + 'a;

/// `defaultPredicate`: `null`/`undefined` skip the line, everything else is
/// green.
pub fn default_predicate(_key: &str, value: &Value, chalk: &Chalk) -> Option<String> {
    if value.is_null() {
        return None;
    }
    Some(chalk.green(&js_string(value)))
}

/// `String(value)` for the value shapes these tables hold.
fn js_string(value: &Value) -> String {
    match value {
        Value::String(s) => s.clone(),
        Value::Null => "null".to_string(),
        Value::Bool(b) => b.to_string(),
        Value::Number(n) => n.to_string(),
        other => other.to_string(),
    }
}

/// The `{ chalk, json, predicate }` options object.
pub struct LogObjectOptions<'a> {
    pub chalk: &'a Chalk,
    pub json: bool,
    pub predicate: Option<&'a Predicate<'a>>,
}

impl<'a> LogObjectOptions<'a> {
    pub fn new(chalk: &'a Chalk) -> Self {
        LogObjectOptions {
            chalk,
            json: false,
            predicate: None,
        }
    }

    fn predicate_for(&self, key: &str, value: &Value) -> Option<String> {
        match self.predicate {
            Some(predicate) => predicate(key, value, self.chalk),
            None => default_predicate(key, value, self.chalk),
        }
    }
}

/// `logObject(values, { chalk, json, predicate })`
pub fn log_object(values: &serde_json::Map<String, Value>, options: &LogObjectOptions<'_>) {
    if options.json {
        output::standard_with(
            serde_json::to_string_pretty(&Value::Object(values.clone())).unwrap_or_default(),
            Meta::redact_false(),
        );
        return;
    }

    let mut lines: Vec<String> = Vec::new();
    for (key, value) in values {
        let formatted = options.predicate_for(key, value);
        if let Some(formatted) = formatted {
            lines.push(format!("{}: {formatted}", options.chalk.cyan(key)));
        }
    }
    if !lines.is_empty() {
        output::standard_with(lines.join("\n"), Meta::redact_false());
    }
}

/// `logStageItem(item, { chalk })`
pub fn log_stage_item(item: &serde_json::Map<String, Value>, options: &LogObjectOptions<'_>) {
    let get = |key: &str| item.get(key).cloned();
    let id = get("id");
    let package_name = get("packageName");
    let version = get("version");
    let tag = get("tag");
    let created_at = get("createdAt");
    let actor = get("actor");
    let actor_type = get("actorType");
    let shasum = get("shasum");
    let status = get("status");

    let staged_by = match (actor, actor_type) {
        (Some(actor), Some(Value::String(actor_type))) => Some(Value::String(format!(
            "{} ({actor_type})",
            js_string(&actor)
        ))),
        (actor, _) => actor,
    };

    // Key order matters: it is the order of the object literal in the JS.
    let mut values = serde_json::Map::new();
    let ordered: [(&str, Option<Value>); 9] = [
        ("id", id),
        ("package name", package_name),
        ("version", version),
        ("status", status),
        ("tag", tag),
        ("date staged", created_at),
        ("staged by", staged_by),
        ("shasum", shasum),
        ("", None),
    ];
    for (key, value) in ordered {
        if key.is_empty() {
            continue;
        }
        if let Some(value) = value {
            values.insert(key.to_string(), value);
        }
    }

    // `...rest` — every key not destructured above.
    const CONSUMED: [&str; 9] = [
        "id",
        "packageName",
        "version",
        "tag",
        "createdAt",
        "actor",
        "actorType",
        "shasum",
        "status",
    ];
    for (key, value) in item {
        if !CONSUMED.contains(&key.as_str()) {
            values.insert(key.clone(), value.clone());
        }
    }

    log_object(
        &values,
        &LogObjectOptions {
            json: options.json,
            predicate: options.predicate,
            chalk: options.chalk,
        },
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn null_values_are_skipped_by_default() {
        let plain = Chalk::new(0);
        assert_eq!(default_predicate("k", &Value::Null, &plain), None);
        assert_eq!(
            default_predicate("k", &json!("v"), &plain),
            Some("v".to_string())
        );
    }
}
