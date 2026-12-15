//! Port of `lib/update-dependencies.js`.

use serde_json::{Map, Value};

pub const DEP_TYPES: [&str; 4] = [
    "dependencies",
    "optionalDependencies",
    "devDependencies",
    "peerDependencies",
];

fn order_deps(content: &mut Map<String, Value>) {
    for dep_type in DEP_TYPES {
        let Some(Value::Object(deps)) = content.get(dep_type).cloned() else {
            continue;
        };
        let mut keys: Vec<&String> = deps.keys().collect();
        // FLAG: JS sorts with `localeCompare('en')`; byte order matches for the
        // ASCII package names npm handles.
        keys.sort();
        let mut sorted = Map::new();
        for key in keys {
            sorted.insert(key.clone(), deps.get(key).cloned().unwrap_or(Value::Null));
        }
        content.insert(dep_type.to_string(), Value::Object(sorted));
    }
}

/// `updateDependencies({ content, originalContent })`
pub fn update_dependencies(
    content: &Map<String, Value>,
    original_content: &Map<String, Value>,
) -> Map<String, Value> {
    let mut pkg = content.clone();
    order_deps(&mut pkg);

    if let Some(Value::Object(original_deps)) = pkg.get("dependencies").cloned() {
        if let Some(Value::Object(optional)) = pkg.get("optionalDependencies").cloned() {
            let mut deps = original_deps;
            for name in optional.keys() {
                deps.shift_remove(name);
            }
            pkg.insert("dependencies".to_string(), Value::Object(deps));
        }
    }

    let mut result = original_content.clone();
    for dep_type in DEP_TYPES {
        if let Some(value) = pkg.get(dep_type) {
            result.insert(dep_type.to_string(), value.clone());
        }
        if let Some(Value::Object(deps)) = pkg.get(dep_type) {
            if deps.is_empty() {
                result.shift_remove(dep_type);
            }
        }
    }

    let orig_prod = original_content.get("dependencies").and_then(Value::as_object);
    let orig_peer = original_content
        .get("peerDependencies")
        .and_then(Value::as_object);
    if let (Some(orig_prod), Some(orig_peer)) = (orig_prod, orig_peer) {
        if let Some(Value::Object(new_peer)) = result.get("peerDependencies").cloned() {
            for name in orig_peer.keys() {
                if orig_prod.contains_key(name) && new_peer.contains_key(name) {
                    let deps = result
                        .entry("dependencies".to_string())
                        .or_insert_with(|| Value::Object(Map::new()));
                    if let Value::Object(deps) = deps {
                        deps.insert(name.clone(), new_peer.get(name).cloned().unwrap_or(Value::Null));
                    }
                }
            }
        }
    }

    result
}
