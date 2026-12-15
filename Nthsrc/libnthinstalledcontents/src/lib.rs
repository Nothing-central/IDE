//! Port of `@npmcli/installed-package-contents` (`lib/index.js`).
//!
//! FLAG: `npm-normalize-package-bin` is inlined; only `bin` and bundle fields
//! matter to this module, and those are the fields it normalizes.

use libnthbundled::bundled;
use serde_json::{Map, Value};
use std::collections::HashMap;
use std::path::{Path, PathBuf};

type Manifest = Map<String, Value>;

pub struct ContentsOpts {
    pub depth: usize,
}

impl Default for ContentsOpts {
    fn default() -> Self {
        Self { depth: 1 }
    }
}

struct Cache {
    packages: HashMap<PathBuf, Option<Manifest>>,
    bundled: HashMap<PathBuf, Manifest>,
}

fn normalize(pkg: &mut Manifest) {
    match pkg.get("bin").cloned() {
        Some(Value::String(path)) => {
            if let Some(name) = pkg.get("name").and_then(Value::as_str) {
                let mut obj = Map::new();
                obj.insert(name.to_string(), Value::String(path));
                pkg.insert("bin".to_string(), Value::Object(obj));
            }
        }
        Some(Value::Array(items)) => {
            let mut obj = Map::new();
            for item in items {
                if let Some(item) = item.as_str() {
                    obj.insert(
                        item.rsplit('/').next().unwrap_or(item).to_string(),
                        Value::String(item.to_string()),
                    );
                }
            }
            pkg.insert("bin".to_string(), Value::Object(obj));
        }
        _ => {}
    }

    if pkg.get("bundledDependencies").is_some() && pkg.get("bundleDependencies").is_none() {
        let value = pkg.shift_remove("bundledDependencies").unwrap();
        pkg.insert("bundleDependencies".to_string(), value);
    }
    match pkg.get("bundleDependencies").cloned() {
        Some(Value::Bool(true)) => {
            let mut names: Vec<Value> = pkg
                .get("dependencies")
                .and_then(Value::as_object)
                .map(|d| d.keys().map(|k| Value::String(k.clone())).collect())
                .unwrap_or_default();
            if let Some(optional) = pkg.get("optionalDependencies").and_then(Value::as_object) {
                names.extend(optional.keys().map(|k| Value::String(k.clone())));
            }
            pkg.insert("bundleDependencies".to_string(), Value::Array(names));
        }
        Some(Value::Object(obj)) => {
            pkg.insert(
                "bundleDependencies".to_string(),
                Value::Array(obj.keys().map(|k| Value::String(k.clone())).collect()),
            );
        }
        _ => {}
    }
}

fn read_package(path: &Path, cache: &mut Cache) -> Option<Manifest> {
    if let Some(pkg) = cache.packages.get(path) {
        return pkg.clone();
    }
    let pkg = std::fs::read_to_string(path)
        .ok()
        .and_then(|data| serde_json::from_str::<Manifest>(&data).ok())
        .map(|mut pkg| {
            normalize(&mut pkg);
            pkg
        });
    cache.packages.insert(path.to_path_buf(), pkg.clone());
    pkg
}

fn pkg_contents(
    path: &Path,
    depth: usize,
    current_depth: usize,
    pkg: Option<Manifest>,
    pkg_requested: bool,
    result: &mut Vec<PathBuf>,
    cache: &mut Cache,
) {
    let pkg = if pkg_requested {
        // JS `readPackage(...).catch(() => null)` — a folder without a
        // package.json is still walked.
        read_package(&path.join("package.json"), cache)
    } else {
        pkg
    };

    if let Some(pkg) = &pkg {
        if let Some(bin) = pkg.get("bin").and_then(Value::as_object) {
            let dir = path.parent().unwrap_or(path);
            let scope = dir
                .file_name()
                .map(|n| n.to_string_lossy().to_string())
                .unwrap_or_default();
            let nm = if scope.starts_with('@') {
                dir.parent().unwrap_or(dir)
            } else {
                dir
            };
            for name in bin.keys() {
                for candidate in [
                    nm.join(".bin").join(name),
                    nm.join(".bin").join(format!("{name}.cmd")),
                    nm.join(".bin").join(format!("{name}.ps1")),
                ] {
                    if candidate.exists() {
                        result.push(candidate);
                    }
                }
            }
        }
    }

    if current_depth >= depth {
        result.push(path.to_path_buf());
        return;
    }

    let Ok(entries) = std::fs::read_dir(path) else {
        return;
    };
    let entries: Vec<_> = entries.flatten().collect();

    let bundle_deps = if current_depth == 0 && pkg.is_some() {
        pkg.as_ref()
            .and_then(|p| p.get("bundleDependencies").map(|_| ()))
            .map(|_| bundled(path, &mut cache.bundled))
    } else {
        None
    };

    if entries.is_empty() && bundle_deps.is_none() && current_depth != 0 {
        result.push(path.to_path_buf());
        return;
    }

    for entry in &entries {
        let p = path.join(entry.file_name());
        if !entry.path().is_dir() {
            result.push(p);
            continue;
        }
        if current_depth != 0 || entry.file_name() != "node_modules" {
            if current_depth < depth.saturating_sub(1) {
                pkg_contents(&p, depth, current_depth + 1, None, false, result, cache);
            } else {
                result.push(p);
            }
        }
    }

    if let Some(bundle_deps) = bundle_deps {
        for dep in bundle_deps {
            let p = path.join("node_modules").join(&dep);
            pkg_contents(&p, depth, current_depth + 1, None, true, result, cache);
        }
    }
}

/// `installedPackageContents({ path, depth })`
pub fn installed_package_contents(path: &Path, opts: &ContentsOpts) -> Vec<PathBuf> {
    let path = std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf());
    let mut result = Vec::new();
    let mut cache = Cache {
        packages: HashMap::new(),
        bundled: HashMap::new(),
    };
    pkg_contents(&path, opts.depth, 0, None, true, &mut result, &mut cache);
    let mut seen = std::collections::HashSet::new();
    result
        .into_iter()
        .filter(|p| seen.insert(p.clone()))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn lists_top_level_files_and_dirs() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        fs::write(
            root.join("package.json"),
            r#"{"name":"pkg","version":"1.0.0"}"#,
        )
        .unwrap();
        fs::write(root.join("index.js"), "").unwrap();
        fs::create_dir(root.join("lib")).unwrap();
        fs::write(root.join("lib/a.js"), "").unwrap();
        let result = installed_package_contents(root, &ContentsOpts::default());
        assert!(result.contains(&root.join("index.js")));
        assert!(result.contains(&root.join("lib")));
    }

    #[test]
    fn includes_bundle_dependencies() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        fs::write(
            root.join("package.json"),
            r#"{"name":"pkg","bundleDependencies":["dep"]}"#,
        )
        .unwrap();
        let dep = root.join("node_modules/dep");
        fs::create_dir_all(&dep).unwrap();
        fs::write(dep.join("package.json"), r#"{"name":"dep"}"#).unwrap();
        fs::write(dep.join("index.js"), "").unwrap();
        // depth 1 stops at the bundled folder itself, as the JS does.
        let result = installed_package_contents(root, &ContentsOpts::default());
        assert!(result.contains(&dep));
    }
}
