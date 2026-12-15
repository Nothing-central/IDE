//! Port of `lib/set-envs.js`.
//!
//! The JS function takes the whole `Config` object and reads
//! `env`/`defaults`/`definitions`/`list`. The Rust port takes `&mut Config` for
//! the same reason (it writes `config.env`).

use crate::value::{Map, Value};
use crate::Config;

/// `envKey(key, val)` — return the env key if this belongs in the env.
fn env_key(key: &str, value: &Value) -> Option<String> {
    let first = key.chars().next().unwrap_or('\0');
    if matches!(first, '/' | '@' | '_') {
        return None;
    }
    // `typeof envVal(val) === 'string'`
    env_val(value)?;
    Some(format!(
        "npm_config_{}",
        key.replace('-', "_").to_lowercase()
    ))
}

/// `envVal(val)`.
///
/// Returns `None` for the values JS renders as `null` (objects), so the caller
/// can tell "not a string" from the empty string.
fn env_val(value: &Value) -> Option<String> {
    match value {
        Value::List(items) => Some(
            items
                .iter()
                .map(|item| env_val(item).unwrap_or_default())
                .collect::<Vec<_>>()
                .join("\n\n"),
        ),
        Value::Null | Value::Undefined | Value::Bool(false) => Some(String::new()),
        Value::Object(_) => None,
        other => Some(other.js_string()),
    }
}

/// `sameConfigValue(def, val)`
fn same_config_value(default: Option<&Value>, value: &Value) -> bool {
    match (default, value) {
        (Some(Value::List(default_items)), Value::List(value_items)) => {
            default_items == value_items
        }
        (Some(default), value) => default == value,
        (None, _) => false,
    }
}

/// `setEnv(env, rawKey, rawVal)`
fn set_env(env: &mut Map<String>, raw_key: &str, raw_value: &Value) {
    let Some(value) = env_val(raw_value) else {
        return;
    };
    let Some(key) = env_key(raw_key, raw_value) else {
        return;
    };
    env.insert(key, value);
}

/// `setEnvs(config)`
pub fn set_envs(config: &mut Config) {
    let defaults = config.defaults().clone();
    let definitions = config.definitions();
    let (cli, env_conf) = config.cli_and_env_data();
    let keys: Vec<String> = cli.keys().cloned().collect();

    let cli_set: std::collections::HashSet<String> = cli.keys().cloned().collect();
    let env_set: std::collections::HashSet<String> = env_conf.keys().cloned().collect();
    let mut env = config.env().clone();

    env.insert(
        "INIT_CWD".to_string(),
        config.cwd().to_string_lossy().into_owned(),
    );

    for key in keys {
        let definition = definitions.get(&key);
        let deprecated = definition.map(|d| d.deprecated.is_some()).unwrap_or(false);
        let env_export = definition.map(|d| d.env_export).unwrap_or(true);
        if deprecated || !env_export {
            continue;
        }

        let cli_value = cli.get(&key).cloned().unwrap_or(Value::Undefined);
        if same_config_value(defaults.get(&key), &cli_value) {
            // config is the default: if the env thought different, set it BACK
            // to the default in the environment.
            let env_value = env_conf.get(&key).cloned().unwrap_or(Value::Undefined);
            if !same_config_value(Some(&env_value), &cli_value) {
                set_env(&mut env, &key, &cli_value);
            }
        } else if !(env_set.contains(&key) && !cli_set.contains(&key)) {
            set_env(&mut env, &key, &cli_value);
        }
    }

    // also set some other common nice envs that we want to rely on
    if let Some(home) = config.home() {
        env.insert(
            "HOME".to_string(),
            home.to_string_lossy().into_owned(),
        );
    }
    if let Some(prefix) = config.global_prefix() {
        env.insert(
            "npm_config_global_prefix".to_string(),
            prefix.to_string_lossy().into_owned(),
        );
    }
    if let Some(prefix) = config.local_prefix() {
        env.insert(
            "npm_config_local_prefix".to_string(),
            prefix.to_string_lossy().into_owned(),
        );
    }
    if let Some(editor) = cli.get("editor").filter(|value| value.truthy()) {
        env.insert("EDITOR".to_string(), editor.js_string());
    }
    if let Some(options) = cli.get("node-options").filter(|value| value.truthy()) {
        env.insert("NODE_OPTIONS".to_string(), options.js_string());
    }
    if let Some(node_gyp) = cli.get("node-gyp") {
        env.insert("npm_config_node_gyp".to_string(), node_gyp.js_string());
    }
    env.insert(
        "npm_config_npm_version".to_string(),
        cli.get("npm-version")
            .filter(|value| value.truthy())
            .map(Value::js_string)
            .unwrap_or_else(|| "unknown".to_string()),
    );
    env.insert("npm_execpath".to_string(), config.npm_bin().to_string_lossy().into_owned());
    let exec_path = config.exec_path().to_string_lossy().into_owned();
    env.insert("NODE".to_string(), exec_path.clone());
    env.insert("npm_node_execpath".to_string(), exec_path);

    config.replace_env(env);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn env_values_follow_js() {
        assert_eq!(env_val(&Value::Bool(false)), Some(String::new()));
        assert_eq!(env_val(&Value::Null), Some(String::new()));
        assert_eq!(env_val(&Value::Object(Map::new())), None);
        assert_eq!(
            env_val(&Value::List(vec![Value::str("a"), Value::str("b")])),
            Some("a\n\nb".to_string())
        );
    }

    #[test]
    fn keys_skip_private_scopes() {
        assert_eq!(env_key("//r/:_auth", &Value::str("x")), None);
        assert_eq!(env_key("@s:registry", &Value::str("x")), None);
        assert_eq!(env_key("_auth", &Value::str("x")), None);
        assert_eq!(
            env_key("save-dev", &Value::Bool(true)),
            Some("npm_config_save_dev".to_string())
        );
    }
}
