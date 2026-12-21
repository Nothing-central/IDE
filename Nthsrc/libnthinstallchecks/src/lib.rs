//! Port of `npm-install-checks` (`lib/index.js`, `lib/current-env.js`,
//! `lib/dev-engines.js`).

pub mod current_env;
pub mod dev_engines;
pub mod node_version;

pub use current_env::{cpu, dev_engines as current_dev_engines, libc, os, DevEnginesEnv};
pub use dev_engines::{check_dev_engines, DevEnginesError};
pub use node_version::node_version;

use libnthsemver::{satisfies, Options};
use serde_json::{Map, Value};

#[derive(Debug, Clone)]
pub struct CheckError {
    pub code: String,
    pub message: String,
    pub pkgid: Option<String>,
    pub current: Option<Value>,
    pub required: Option<Value>,
}

impl std::fmt::Display for CheckError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.message)
    }
}

impl std::error::Error for CheckError {}

fn include_prerelease() -> Options {
    Options {
        include_prerelease: true,
        ..Default::default()
    }
}

fn field<'a>(target: &'a Map<String, Value>, key: &str) -> Option<&'a Value> {
    target.get(key)
}

/// `checkEngine(target, npmVer, nodeVer, force)`
pub fn check_engine(
    target: &Map<String, Value>,
    npm_ver: Option<&str>,
    node_ver: Option<&str>,
    force: bool,
) -> Result<(), CheckError> {
    let node_v = if force { None } else { node_ver };
    let Some(Value::Object(eng)) = field(target, "engines") else {
        return Ok(());
    };

    let node_rule = eng.get("node").and_then(Value::as_str);
    let npm_rule = eng.get("npm").and_then(Value::as_str);

    let node_fail = node_v
        .zip(node_rule)
        .is_some_and(|(v, rule)| !satisfies(v, rule, include_prerelease()));
    let npm_fail = npm_ver
        .zip(npm_rule)
        .is_some_and(|(v, rule)| !satisfies(v, rule, include_prerelease()));

    if node_fail || npm_fail {
        return Err(CheckError {
            code: "EBADENGINE".to_string(),
            message: "Unsupported engine".to_string(),
            pkgid: target.get("_id").and_then(Value::as_str).map(str::to_string),
            current: Some(serde_json::json!({
                "node": node_ver,
                "npm": npm_ver,
            })),
            required: Some(Value::Object(eng.clone())),
        });
    }
    Ok(())
}

/// `checkList(value, list)`
pub fn check_list(value: &str, list: &Value) -> bool {
    let list: Vec<&str> = match list {
        Value::String(s) => vec![s.as_str()],
        Value::Array(items) => items.iter().filter_map(Value::as_str).collect(),
        _ => return false,
    };
    if list.len() == 1 && list[0] == "any" {
        return true;
    }
    let mut negated = 0;
    let mut matched = false;
    for entry in &list {
        let negate = entry.starts_with('!');
        let test = if negate { &entry[1..] } else { *entry };
        if negate {
            negated += 1;
            if value == test {
                return false;
            }
        } else if value == test {
            matched = true;
        }
    }
    matched || negated == list.len()
}

#[derive(Debug, Clone, Default)]
pub struct PlatformEnv {
    pub os: Option<String>,
    pub cpu: Option<String>,
    pub libc: Option<String>,
}

/// `checkPlatform(target, force, environment)`
pub fn check_platform(
    target: &Map<String, Value>,
    force: bool,
    environment: &PlatformEnv,
) -> Result<(), CheckError> {
    if force {
        return Ok(());
    }

    let os_name = environment.os.clone().unwrap_or_else(current_env::os);
    let cpu_name = environment.cpu.clone().unwrap_or_else(current_env::cpu);
    let libc_name = environment
        .libc
        .clone()
        .or_else(|| current_env::libc(&os_name));

    let os_ok = target.get("os").is_none_or(|list| check_list(&os_name, list));
    let cpu_ok = target
        .get("cpu")
        .is_none_or(|list| check_list(&cpu_name, list));
    let mut libc_ok = target
        .get("libc")
        .is_none_or(|list| check_list(libc_name.as_deref().unwrap_or(""), list));
    if target.get("libc").is_some() && libc_name.is_none() {
        libc_ok = false;
    }

    if !os_ok || !cpu_ok || !libc_ok {
        return Err(CheckError {
            code: "EBADPLATFORM".to_string(),
            message: "Unsupported platform".to_string(),
            pkgid: target.get("_id").and_then(Value::as_str).map(str::to_string),
            current: Some(serde_json::json!({
                "os": os_name,
                "cpu": cpu_name,
                "libc": libc_name,
            })),
            required: Some(serde_json::json!({
                "os": target.get("os"),
                "cpu": target.get("cpu"),
                "libc": target.get("libc"),
            })),
        });
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn manifest(value: Value) -> Map<String, Value> {
        value.as_object().unwrap().clone()
    }

    #[test]
    fn engine_pass_and_fail() {
        let target = manifest(json!({"engines": {"node": ">=18"}}));
        assert!(check_engine(&target, None, Some("v20.1.0"), false).is_ok());
        let err = check_engine(&target, None, Some("v16.1.0"), false).unwrap_err();
        assert_eq!(err.code, "EBADENGINE");
        assert!(check_engine(&target, None, Some("v16.1.0"), true).is_ok());
    }

    #[test]
    fn list_semantics() {
        assert!(check_list("linux", &json!(["any"])));
        assert!(check_list("linux", &json!(["linux", "darwin"])));
        assert!(!check_list("win32", &json!(["linux"])));
        assert!(!check_list("linux", &json!(["!linux"])));
        assert!(check_list("linux", &json!(["!win32"])));
    }

    #[test]
    fn platform_checks() {
        let target = manifest(json!({"os": ["linux"], "cpu": ["x64"]}));
        let env = PlatformEnv {
            os: Some("linux".into()),
            cpu: Some("x64".into()),
            libc: None,
        };
        assert!(check_platform(&target, false, &env).is_ok());
        let wrong = PlatformEnv {
            os: Some("win32".into()),
            cpu: Some("x64".into()),
            libc: None,
        };
        let err = check_platform(&target, false, &wrong).unwrap_err();
        assert_eq!(err.code, "EBADPLATFORM");
    }

    #[test]
    fn platform_checks_with_fake_linux_darwin_win32_packages() {
        let linux = manifest(json!({"name":"tool-linux","os":["linux"],"cpu":["x64"],"libc":["glibc"]}));
        let darwin = manifest(json!({"name":"tool-darwin","os":["darwin"],"cpu":["arm64"]}));
        let win32 = manifest(json!({"name":"tool-win32","os":["win32"],"cpu":["x64"]}));
        let linux_env = PlatformEnv {
            os: Some("linux".into()),
            cpu: Some("x64".into()),
            libc: Some("glibc".into()),
        };
        let darwin_env = PlatformEnv {
            os: Some("darwin".into()),
            cpu: Some("arm64".into()),
            libc: None,
        };
        let win_env = PlatformEnv {
            os: Some("win32".into()),
            cpu: Some("x64".into()),
            libc: None,
        };

        assert!(check_platform(&linux, false, &linux_env).is_ok());
        assert_eq!(
            check_platform(&darwin, false, &linux_env).unwrap_err().code,
            "EBADPLATFORM"
        );
        assert_eq!(
            check_platform(&win32, false, &linux_env).unwrap_err().code,
            "EBADPLATFORM"
        );
        assert!(check_platform(&darwin, false, &darwin_env).is_ok());
        assert_eq!(
            check_platform(&linux, false, &darwin_env).unwrap_err().code,
            "EBADPLATFORM"
        );
        assert!(check_platform(&win32, false, &win_env).is_ok());
        assert_eq!(
            check_platform(&linux, false, &win_env).unwrap_err().code,
            "EBADPLATFORM"
        );
    }

    #[test]
    fn dev_engines_reports_mismatch() {
        let wanted = json!({"runtime": {"name": "node", "version": ">=20"}});
        let current = json!({"runtime": {"name": "node", "version": "18.0.0"}});
        let current: Map<String, Value> = current.as_object().unwrap().clone();
        let errors = check_dev_engines(&wanted, &current, &Options::default()).unwrap();
        assert_eq!(errors.len(), 1);
        assert_eq!(errors[0].engine, "runtime");
        assert!(errors[0].is_error);
    }
}
