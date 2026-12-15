//! Port of `lib/dev-engines.js`.

use libnthsemver::{satisfies, valid_range, Options};
use serde_json::{Map, Value};

const RECOGNIZED_ON_FAIL: [&str; 4] = ["ignore", "warn", "error", "download"];
const RECOGNIZED_PROPERTIES: [&str; 3] = ["name", "version", "onFail"];
const RECOGNIZED_ENGINES: [&str; 5] = ["packageManager", "runtime", "cpu", "libc", "os"];

#[derive(Debug, Clone)]
pub struct DevEnginesError {
    pub message: String,
    pub errors: Vec<String>,
    pub engine: String,
    pub is_warn: bool,
    pub is_error: bool,
    pub current: Value,
    pub required: Value,
}

enum DependencyCheck {
    Ok,
    Mismatch(String),
}

fn engine_error(engine: &str, message: impl Into<String>) -> crate::CheckError {
    let message = message.into();
    crate::CheckError {
        code: "EDEVENGINES".to_string(),
        message: format!("{message}"),
        pkgid: None,
        current: None,
        required: Some(serde_json::json!({ "devEngines": engine })),
    }
}

fn current_name<'a>(current: &'a Map<String, Value>) -> Option<&'a str> {
    current.get("name").and_then(Value::as_str)
}

fn check_dependency(
    wanted: &Value,
    current: &Map<String, Value>,
    engine: &str,
    opts: &Options,
) -> Result<DependencyCheck, crate::CheckError> {
    let Some(wanted) = wanted.as_object() else {
        return Err(engine_error(
            engine,
            format!("Invalid non-object value for \"{engine}\""),
        ));
    };

    for prop in wanted.keys() {
        if !RECOGNIZED_PROPERTIES.contains(&prop.as_str()) {
            return Err(engine_error(
                engine,
                format!("Invalid property \"{prop}\" for \"{engine}\""),
            ));
        }
    }

    if !wanted.contains_key("name") {
        return Err(engine_error(
            engine,
            format!("Missing \"name\" property for \"{engine}\""),
        ));
    }

    let wanted_name = wanted.get("name").and_then(Value::as_str);
    let Some(wanted_name) = wanted_name else {
        return Err(engine_error(
            engine,
            format!("Invalid non-string value for \"name\" within \"{engine}\""),
        ));
    };

    let Some(current_name) = current_name(current).filter(|n| !n.is_empty()) else {
        return Err(engine_error(
            engine,
            format!("Unable to determine \"name\" for \"{engine}\""),
        ));
    };

    if let Some(on_fail) = wanted.get("onFail") {
        let Some(on_fail) = on_fail.as_str() else {
            return Err(engine_error(
                engine,
                format!("Invalid non-string value for \"onFail\" within \"{engine}\""),
            ));
        };
        if !RECOGNIZED_ON_FAIL.contains(&on_fail) {
            return Err(engine_error(
                engine,
                format!("Invalid onFail value \"{on_fail}\" for \"{engine}\""),
            ));
        }
    }

    if wanted_name != current_name {
        return Ok(DependencyCheck::Mismatch(format!(
            "Invalid name \"{wanted_name}\" does not match \"{current_name}\" for \"{engine}\""
        )));
    }

    if let Some(wanted_version) = wanted.get("version") {
        let Some(wanted_version) = wanted_version.as_str() else {
            return Err(engine_error(
                engine,
                format!("Invalid non-string value for \"version\" within \"{engine}\""),
            ));
        };
        let current_version = current.get("version").and_then(Value::as_str);
        let Some(current_version) = current_version.filter(|v| !v.is_empty()) else {
            return Err(engine_error(
                engine,
                format!(
                    "Unable to determine \"version\" for \"{engine}\" \"{wanted_name}\""
                ),
            ));
        };
        if valid_range(wanted_version, *opts).is_some() {
            if !satisfies(current_version, wanted_version, *opts) {
                return Ok(DependencyCheck::Mismatch(format!(
                    "Invalid semver version \"{wanted_version}\" does not match \"{current_version}\" for \"{engine}\""
                )));
            }
        } else if wanted_version != current_version {
            return Ok(DependencyCheck::Mismatch(format!(
                "Invalid version \"{wanted_version}\" does not match \"{current_version}\" for \"{engine}\""
            )));
        }
    }

    Ok(DependencyCheck::Ok)
}

/// `checkDevEngines(wanted, current, opts)` — returns the per-engine errors.
pub fn check_dev_engines(
    wanted: &Value,
    current: &Map<String, Value>,
    opts: &Options,
) -> Result<Vec<DevEnginesError>, crate::CheckError> {
    let Some(wanted) = wanted.as_object() else {
        return Err(engine_error(
            "devEngines",
            "Invalid non-object value for \"devEngines\"",
        ));
    };

    let mut errors = Vec::new();
    for (engine, dependency_as_authored) in wanted {
        if !RECOGNIZED_ENGINES.contains(&engine.as_str()) {
            return Err(engine_error(
                engine,
                format!("Invalid property \"devEngines.{engine}\""),
            ));
        }

        let dependencies = match dependency_as_authored {
            Value::Array(items) => items.clone(),
            other => vec![other.clone()],
        };
        if dependencies.is_empty() {
            continue;
        }

        let empty = Map::new();
        let current_engine = current
            .get(engine)
            .and_then(Value::as_object)
            .unwrap_or(&empty);

        let mut dep_errors = Vec::new();
        for dep in &dependencies {
            match check_dependency(dep, current_engine, engine, opts)? {
                DependencyCheck::Ok => {}
                DependencyCheck::Mismatch(message) => dep_errors.push(message),
            }
        }

        let invalid = dep_errors.len() == dependencies.len();
        if invalid {
            let last = dependencies.last().unwrap();
            let on_fail = last
                .get("onFail")
                .and_then(Value::as_str)
                .unwrap_or("error");
            errors.push(DevEnginesError {
                message: format!("Invalid devEngines.{engine}"),
                errors: dep_errors,
                engine: engine.clone(),
                is_warn: on_fail == "warn",
                is_error: on_fail != "warn",
                current: Value::Object(current_engine.clone()),
                required: dependency_as_authored.clone(),
            });
        }
    }

    Ok(errors)
}
