//! Port of `lib/sort.js`.

use serde_json::{Map, Value};

const ORDER: [&str; 43] = [
    "name",
    "version",
    "private",
    "description",
    "keywords",
    "homepage",
    "bugs",
    "repository",
    "funding",
    "license",
    "author",
    "maintainers",
    "contributors",
    "type",
    "imports",
    "exports",
    "main",
    "browser",
    "types",
    "bin",
    "man",
    "directories",
    "files",
    "workspaces",
    "scripts",
    "config",
    "dependencies",
    "devDependencies",
    "peerDependencies",
    "peerDependenciesMeta",
    "optionalDependencies",
    "bundledDependencies",
    "bundleDependencies",
    "engines",
    "os",
    "cpu",
    "publishConfig",
    "devEngines",
    "licenses",
    "overrides",
    "// handled below",
    "",
    "",
];

/// `packageSort(json)` — the known keys in order, then the rest unchanged.
pub fn package_sort(json: &Map<String, Value>) -> Map<String, Value> {
    let mut out = Map::new();
    for key in ORDER {
        if key.is_empty() || key.starts_with("//") {
            continue;
        }
        if let Some(value) = json.get(key) {
            out.insert(key.to_string(), value.clone());
        }
    }
    for (key, value) in json {
        if !out.contains_key(key) {
            out.insert(key.clone(), value.clone());
        }
    }
    out
}
