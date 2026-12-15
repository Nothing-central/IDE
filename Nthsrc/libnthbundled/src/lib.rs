//! Port of `npm-bundled` (`lib/index.js`).
//!
//! FLAG: the event-emitter walkers are replaced by one recursive function. The
//! order of the result set and the upward `childDep` resolution are the same.

use serde_json::{Map, Value};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

type Manifest = Map<String, Value>;

/// `bundled({ path, packageJsonCache })` — bundled dependency names, in set order.
pub fn bundled(path: &Path, cache: &mut HashMap<PathBuf, Manifest>) -> Vec<String> {
    let mut result = Vec::new();
    let mut chain: Vec<(PathBuf, Vec<String>)> = Vec::new();
    walk(path, &mut chain, &mut result, cache);
    result
}

fn walk(
    path: &Path,
    chain: &mut Vec<(PathBuf, Vec<String>)>,
    result: &mut Vec<String>,
    cache: &mut HashMap<PathBuf, Manifest>,
) {
    let pkg = match read_package(path, cache) {
        Some(pkg) => pkg,
        None => return,
    };

    let depth = chain.len();
    let bundle = bundle_deps(&pkg, depth > 0);
    if bundle.is_empty() {
        return;
    }

    let dir = path.to_path_buf();
    let node_modules = read_node_modules(&dir.join("node_modules"));
    chain.push((dir.clone(), node_modules));

    let mut seen: HashSet<String> = HashSet::new();
    for dep in bundle {
        if seen.contains(&dep) {
            continue;
        }
        // childDep: this walker first, then each ancestor.
        let mut found = None;
        for (index, (ancestor, nm)) in chain.iter().enumerate().rev() {
            if nm.contains(&dep) {
                found = Some((index, ancestor.clone()));
                break;
            }
        }
        let Some((index, ancestor)) = found else {
            continue;
        };
        seen.insert(dep.clone());
        let child = ancestor.join("node_modules").join(&dep);

        // The result collects direct children of the root walker only.
        if index == 0 && depth == 0 {
            let base = child
                .file_name()
                .map(|n| n.to_string_lossy().to_string())
                .unwrap_or_default();
            let scope = child
                .parent()
                .and_then(Path::file_name)
                .map(|n| n.to_string_lossy().to_string())
                .unwrap_or_default();
            let name = if scope.starts_with('@') {
                format!("{scope}/{base}")
            } else {
                base
            };
            if !result.contains(&name) {
                result.push(name);
            }
        }

        walk(&child, chain, result, cache);
    }

    chain.pop();
}

fn read_package(path: &Path, cache: &mut HashMap<PathBuf, Manifest>) -> Option<Manifest> {
    let package_path = path.join("package.json");
    if let Some(pkg) = cache.get(&package_path) {
        return Some(pkg.clone());
    }
    let data = std::fs::read_to_string(&package_path).ok()?;
    let pkg: Manifest = serde_json::from_str(&data).ok()?;
    cache.insert(package_path, pkg.clone());
    Some(pkg)
}

fn deps_of(pkg: &Manifest, key: &str) -> Vec<String> {
    pkg.get(key)
        .and_then(Value::as_object)
        .map(|deps| deps.keys().cloned().collect())
        .unwrap_or_default()
}

fn all_deps_bundled(pkg: &Manifest) -> Vec<String> {
    let mut out = deps_of(pkg, "dependencies");
    out.extend(deps_of(pkg, "optionalDependencies"));
    out
}

fn bundle_deps(pkg: &Manifest, child: bool) -> Vec<String> {
    let raw = if child {
        Value::Array(
            all_deps_bundled(pkg)
                .into_iter()
                .map(Value::String)
                .collect(),
        )
    } else {
        pkg.get("bundleDependencies")
            .or_else(|| pkg.get("bundledDependencies"))
            .cloned()
            .unwrap_or(Value::Array(Vec::new()))
    };

    let list: Vec<String> = match raw {
        Value::Bool(true) => all_deps_bundled(pkg),
        Value::Array(items) => items
            .into_iter()
            .filter_map(|v| v.as_str().map(str::to_string))
            .collect(),
        Value::Object(obj) => obj.keys().cloned().collect(),
        _ => Vec::new(),
    };

    let mut seen = HashSet::new();
    list.into_iter().filter(|name| seen.insert(name.clone())).collect()
}

fn read_node_modules(dir: &Path) -> Vec<String> {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let names: Vec<String> = entries
        .flatten()
        .filter_map(|e| e.file_name().to_str().map(str::to_string))
        .collect();
    let mut unscoped: Vec<String> = names.iter().filter(|n| !n.starts_with('@')).cloned().collect();
    for scope in names.iter().filter(|n| n.starts_with('@')) {
        let scope_dir = dir.join(scope);
        match std::fs::read_dir(&scope_dir) {
            Ok(pkgs) => {
                let packages: Vec<String> = pkgs
                    .flatten()
                    .filter_map(|p| p.file_name().to_str().map(str::to_string))
                    .collect();
                if packages.is_empty() {
                    unscoped.push(scope.clone());
                } else {
                    for package in packages {
                        unscoped.push(format!("{scope}/{package}"));
                    }
                }
            }
            Err(_) => unscoped.push(scope.clone()),
        }
    }
    unscoped
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn write(path: &Path, value: Value) {
        fs::create_dir_all(path).unwrap();
        fs::write(path.join("package.json"), value.to_string()).unwrap();
    }

    #[test]
    fn follows_bundled_dependencies() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        write(
            &root,
            serde_json::json!({"name": "root", "bundleDependencies": ["a"]}),
        );
        write(
            &root.join("node_modules/a"),
            serde_json::json!({"name": "a", "dependencies": {"b": "1.0.0"}}),
        );
        write(
            &root.join("node_modules/b"),
            serde_json::json!({"name": "b"}),
        );
        let mut cache = HashMap::new();
        let names = bundled(root, &mut cache);
        assert_eq!(names, vec!["a"]);
    }

    #[test]
    fn object_bundle_list() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        write(
            &root,
            serde_json::json!({"name": "root", "bundleDependencies": {"a": true}}),
        );
        write(
            &root.join("node_modules/a"),
            serde_json::json!({"name": "a"}),
        );
        let mut cache = HashMap::new();
        assert_eq!(bundled(root, &mut cache), vec!["a"]);
    }
}
