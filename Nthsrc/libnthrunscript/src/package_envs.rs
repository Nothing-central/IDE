// package_envs.rs
// (was package-envs.js)

use serde_json::Value;
use std::collections::HashMap;

// CHANGED from JS: JS uses recursive calls with a mutable `env` object passed
// by reference. Rust does the same — mutable HashMap passed down through recursion.

fn package_envs_inner(vals: &Value, prefix: &str, env: &mut HashMap<String, String>) {
    let obj = match vals.as_object() {
        Some(o) => o,
        None => return,
    };

    for (key, val) in obj {
        let full_key = format!("{}{}", prefix, key);
        if val.is_null() {
            // JS: val === null || val === false -> set to ""
            env.insert(full_key, String::new());
        } else if val.as_bool() == Some(false) {
            env.insert(full_key, String::new());
        } else if val.is_array() {
            // JS: val.forEach((item, index) => packageEnvs({ [`${key}_${index}`]: item }, prefix, env))
            for (i, item) in val.as_array().unwrap().iter().enumerate() {
                let indexed_key = format!("{}_{}", key, i);
                let wrapped = serde_json::json!({ indexed_key: item });
                package_envs_inner(&wrapped, prefix, env);
            }
        } else if val.is_object() {
            package_envs_inner(val, &format!("{}_", full_key), env);
        } else {
            // string, number, bool(true) — stringify
            let s = match val {
                Value::String(s) => s.clone(),
                Value::Bool(b) => b.to_string(),
                Value::Number(n) => n.to_string(),
                _ => continue, // null/false already handled above
            };
            env.insert(full_key, s);
        }
    }
}

// https://github.com/npm/rfcs/pull/183 — only these fields go into the env
pub fn package_envs(pkg: &Value) -> HashMap<String, String> {
    let subset = serde_json::json!({
        "name":    pkg.get("name"),
        "version": pkg.get("version"),
        "config":  pkg.get("config"),
        "engines": pkg.get("engines"),
        "bin":     pkg.get("bin"),
    });

    let mut env = HashMap::new();
    package_envs_inner(&subset, "npm_package_", &mut env);
    env
}
