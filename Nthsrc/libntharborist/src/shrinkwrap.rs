//! Port of the save half of `@npmcli/arborist/lib/shrinkwrap.js`.
//!
//! FLAG: yarn.lock merging, hidden lockfiles, and `consistent-resolve` path
//! rewriting are not ported. `resolved` values are written as they appear on
//! the node. `override-resolves` (registry rewrite) is not ported either.
//! Lockfile versions 1, 2 and 3 are written; versions above 3 fall back to 3.

use crate::node::{NodeData, NodeId};
use crate::relpath::relpath;
use crate::tree::Tree;
use serde_json::{Map, Value};
use std::fmt;
use std::path::{Path, PathBuf};

/// `Shrinkwrap.defaultLockfileVersion`
pub const DEFAULT_LOCKFILE_VERSION: u64 = 3;

/// `Shrinkwrap.pkgMetaKeys`
const PKG_META_KEYS: [&str; 18] = [
    "version",
    "dependencies",
    "peerDependencies",
    "peerDependenciesMeta",
    "optionalDependencies",
    "bundleDependencies",
    "acceptDependencies",
    "funding",
    "engines",
    "os",
    "cpu",
    "libc",
    "_integrity",
    "license",
    "hasInstallScript",
    "bin",
    "deprecated",
    "workspaces",
];

#[derive(Debug)]
pub enum ShrinkwrapError {
    Io {
        path: PathBuf,
        message: String,
    },
    Json(String),
}

impl fmt::Display for ShrinkwrapError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io { path, message } => write!(f, "{}: {message}", path.display()),
            Self::Json(message) => f.write_str(message),
        }
    }
}

impl std::error::Error for ShrinkwrapError {}

/// `Shrinkwrap.metaFromNode(node, path)` for lockfile v2/v3 `packages` data.
pub fn meta_from_node(node: &NodeData, root_path: &Path) -> Map<String, Value> {
    let mut meta = Map::new();
    if node.is_link {
        meta.insert(
            "resolved".into(),
            Value::String(relpath(root_path, &node.realpath).unwrap_or_default()),
        );
        meta.insert("link".into(), Value::Bool(true));
        return meta;
    }

    // The root entry leads with its name, like npm writes it.
    if node.is_root() && !node.pkg_name.is_empty() {
        meta.insert("name".into(), Value::String(node.pkg_name.clone()));
    }

    for key in PKG_META_KEYS {
        if let Some(value) = meta_field_from_pkg(&node.package, key) {
            meta.insert(key.trim_start_matches('_').to_string(), value);
        }
    }

    // Elsewhere the name is only written when it adds information: aliases,
    // and directories whose name differs from the package name.
    let folder = name_from_folder(&node.realpath);
    if !node.is_root()
        && !node.pkg_name.is_empty()
        && (node.pkg_name != node.name || folder != node.pkg_name)
    {
        meta.insert("name".into(), Value::String(node.pkg_name.clone()));
    }

    if node.is_root() {
        if let Some(dev) = node.package.get("devDependencies").filter(|v| truthy(v)) {
            meta.insert("devDependencies".into(), dev.clone());
        }
    }

    if let Some(integrity) = node.integrity.as_ref().filter(|i| !i.is_empty()) {
        meta.insert("integrity".into(), Value::String(integrity.clone()));
    }
    if node.in_bundle {
        meta.insert("inBundle".into(), Value::Bool(true));
    }
    if node
        .package
        .get("hasInstallScript")
        .and_then(Value::as_bool)
        .unwrap_or(false)
    {
        meta.insert("hasInstallScript".into(), Value::Bool(true));
    }

    if let Some(resolved) = node.resolved.as_ref().filter(|r| !r.is_empty()) {
        meta.insert(
            "resolved".into(),
            Value::String(relative_file_spec(root_path, resolved)),
        );
    }

    if node.extraneous {
        meta.insert("extraneous".into(), Value::Bool(true));
    } else {
        if node.peer {
            meta.insert("peer".into(), Value::Bool(true));
        }
        if node.dev {
            meta.insert("dev".into(), Value::Bool(true));
        }
        if node.optional {
            meta.insert("optional".into(), Value::Bool(true));
        }
        if node.dev_optional && !node.dev && !node.optional {
            meta.insert("devOptional".into(), Value::Bool(true));
        }
    }

    meta
}

/// `consistent-resolve`: npm writes a local tarball as `file:<path relative to
/// the project>`. The node keeps the absolute path it fetched from.
fn relative_file_spec(root_path: &Path, resolved: &str) -> String {
    // Remote and git resolves keep their URL form.
    if resolved.contains("://") {
        return resolved.to_string();
    }
    let path = Path::new(resolved.strip_prefix("file:").unwrap_or(resolved));
    if path.is_absolute() && path.is_file() {
        if let Some(relative) = relpath(root_path, path) {
            return format!("file:{relative}");
        }
    }
    resolved.to_string()
}

/// Build the lockfile object for `tree`. `version` is the `lockfileVersion`
/// to write; values above 3 are written as 3.
pub fn lockfile_from_tree(tree: &Tree, version: u64) -> Map<String, Value> {
    let root_path = tree.root_path().clone();
    let version = version.clamp(1, 3);
    let root = tree.node(tree.root);

    let mut packages = Map::new();
    packages.insert(String::new(), Value::Object(meta_from_node(root, &root_path)));
    for node in &tree.nodes {
        if node.removed || node.id == tree.root || node.location.is_empty() {
            continue;
        }
        packages.insert(
            node.location.replace('\\', "/"),
            Value::Object(meta_from_node(node, &root_path)),
        );
    }

    let mut data = Map::new();
    if !root.pkg_name.is_empty() {
        data.insert("name".into(), Value::String(root.pkg_name.clone()));
    }
    if let Some(version) = root.version() {
        data.insert("version".into(), Value::String(version.to_string()));
    }
    data.insert("lockfileVersion".into(), Value::from(version));
    data.insert("requires".into(), Value::Bool(true));
    if version >= 2 {
        data.insert("packages".into(), Value::Object(packages));
    }
    if version <= 2 {
        let mut legacy = Map::new();
        legacy_lockfile(tree, tree.root, &mut Vec::new(), &mut legacy);
        let dependencies = legacy.remove("dependencies");
        if let Some(Value::Object(deps)) = dependencies {
            data.insert("dependencies".into(), Value::Object(deps));
        }
    }
    data
}

/// `#saveIdealTree()` options for rewriting root dependency specs.
#[derive(Debug, Clone)]
pub struct SaveSpecOptions {
    /// `save-prefix` config, default `^`.
    pub prefix: String,
    /// `save-exact` config.
    pub exact: bool,
}

impl Default for SaveSpecOptions {
    fn default() -> Self {
        Self {
            prefix: "^".to_string(),
            exact: false,
        }
    }
}

/// The spec written to `package.json` for a newly installed dependency.
pub fn saved_spec(raw: &str, version: Option<&str>, options: &SaveSpecOptions) -> String {
    let Some(version) = version.filter(|v| !v.is_empty()) else {
        return raw.to_string();
    };
    let lower = raw.to_lowercase();
    if [
        "file:",
        "git+",
        "git:",
        "http:",
        "https:",
        "github:",
        "gitlab:",
        "bitbucket:",
    ]
    .iter()
    .any(|start| lower.starts_with(start))
    {
        return raw.to_string();
    }
    let prefix_range = if options.exact {
        version.to_string()
    } else {
        format!("{}{version}", options.prefix)
    };
    // A bare version is a `version` spec, not a range: it saves with the
    // prefix. Resolve with a name so the spec kind is detected like npm does.
    let is_range = libnthnpkgarg::resolve(Some("spec"), Some(raw), None, None)
        .is_ok_and(|parsed| parsed.type_ == Some(libnthnpkgarg::SpecType::Range));
    if !is_range || raw == "*" || raw.is_empty() {
        return prefix_range;
    }
    if libnthsemver::subset(&prefix_range, raw, true).unwrap_or(false) {
        return prefix_range;
    }
    raw.to_string()
}

/// Rewrite the root manifest specs for freshly installed `names`.
pub fn update_root_specs(tree: &mut Tree, names: &[String], options: &SaveSpecOptions) {
    let root = tree.root;
    for name in names {
        let Some(edge_id) = tree.node(root).edges_out.get(name).copied() else {
            continue;
        };
        let edge = tree.edge(edge_id).clone();
        let version = edge
            .to
            .and_then(|id| tree.node(id).version())
            .map(str::to_owned);
        let spec = saved_spec(&edge.spec, version.as_deref(), options);
        let package = &mut tree.node_mut(root).package;
        for key in [
            "devDependencies",
            "optionalDependencies",
            "peerDependencies",
            "dependencies",
        ] {
            if let Some(deps) = package.get_mut(key).and_then(Value::as_object_mut) {
                if deps.contains_key(name) {
                    deps.insert(name.clone(), Value::String(spec.clone()));
                    break;
                }
            }
        }
    }
}

/// Write `package-lock.json` for `tree` into the project root.
pub fn save_lockfile(tree: &Tree, version: u64) -> Result<PathBuf, ShrinkwrapError> {
    let path = tree.root_path().join("package-lock.json");
    let data = lockfile_from_tree(tree, version);
    let mut text = serde_json::to_string_pretty(&Value::Object(data))
        .map_err(|error| ShrinkwrapError::Json(error.to_string()))?;
    text.push('\n');
    std::fs::write(&path, text).map_err(|error| ShrinkwrapError::Io {
        path: path.clone(),
        message: error.to_string(),
    })?;
    Ok(path)
}

/// `#buildLegacyLockfile(node, lock, path)` — the v1 `dependencies` tree.
fn legacy_lockfile(
    tree: &Tree,
    id: NodeId,
    descent: &mut Vec<PathBuf>,
    lock: &mut Map<String, Value>,
) {
    let node = tree.node(id);
    if node.id == tree.root {
        lock.insert(
            "name".into(),
            Value::String(if node.pkg_name.is_empty() {
                node.name.clone()
            } else {
                node.pkg_name.clone()
            }),
        );
        if let Some(version) = node.version() {
            lock.insert("version".into(), Value::String(version.to_string()));
        }
    }

    if node.is_link {
        lock.insert(
            "version".into(),
            Value::String(format!(
                "file:{}",
                relpath(tree.root_path(), &node.realpath).unwrap_or_default()
            )),
        );
    } else if node.pkg_name != node.name {
        if let Some(version) = node.version() {
            lock.insert(
                "version".into(),
                Value::String(format!("npm:{}@{version}", node.pkg_name)),
            );
        }
    } else if let Some(version) = node.version() {
        lock.insert("version".into(), Value::String(version.to_string()));
    }

    if node.in_dep_bundle {
        lock.insert("bundled".into(), Value::Bool(true));
    }
    if !node.is_link {
        if let Some(resolved) = node.resolved.as_ref().filter(|r| !r.is_empty()) {
            lock.insert(
                "resolved".into(),
                Value::String(relative_file_spec(tree.root_path(), resolved)),
            );
        }
    }
    if let Some(integrity) = node.integrity.as_ref().filter(|i| !i.is_empty()) {
        lock.insert("integrity".into(), Value::String(integrity.clone()));
    }

    if node.extraneous {
        lock.insert("extraneous".into(), Value::Bool(true));
    } else if !node.is_link {
        if node.peer {
            lock.insert("peer".into(), Value::Bool(true));
        }
        if node.dev_optional && !node.dev && !node.optional {
            lock.insert("devOptional".into(), Value::Bool(true));
        }
        if node.dev {
            lock.insert("dev".into(), Value::Bool(true));
        }
        if node.optional {
            lock.insert("optional".into(), Value::Bool(true));
        }
    }

    if node.id == tree.root {
        lock.insert("requires".into(), Value::Bool(true));
    } else {
        let mut requires = Map::new();
        for edge_id in node.edges_out.values() {
            let edge = tree.edge(*edge_id);
            if !edge.active || edge.edge_type.is_peer() {
                continue;
            }
            requires.insert(edge.name.clone(), Value::String(edge.spec.clone()));
        }
        if !requires.is_empty() {
            lock.insert("requires".into(), Value::Object(requires));
        }
    }

    if node.children.is_empty() {
        return;
    }
    let mut kids = Map::new();
    let realpath = node.realpath.clone();
    descent.push(realpath.clone());
    for (name, child_id) in &node.children {
        let child_real = tree.node(*child_id).realpath.clone();
        if descent.contains(&child_real) {
            continue;
        }
        let mut child = Map::new();
        legacy_lockfile(tree, *child_id, descent, &mut child);
        kids.insert(name.clone(), Value::Object(child));
    }
    descent.pop();
    if !kids.is_empty() {
        lock.insert("dependencies".into(), Value::Object(kids));
    }
}

fn meta_field_from_pkg(package: &Map<String, Value>, key: &str) -> Option<Value> {
    let value = package.get(key)?;
    if !truthy(value) {
        return None;
    }
    if key == "license" {
        if let Some(object) = value.as_object() {
            if let Some(kind) = object.get("type") {
                return truthy(kind).then(|| kind.clone());
            }
        }
    }
    match value {
        Value::Object(map) if map.is_empty() => None,
        Value::Array(items) if items.is_empty() => None,
        other => Some(other.clone()),
    }
}

fn truthy(value: &Value) -> bool {
    match value {
        Value::Null => false,
        Value::Bool(value) => *value,
        Value::Number(number) => number.as_f64().is_some_and(|n| n != 0.0),
        Value::String(value) => !value.is_empty(),
        Value::Array(_) | Value::Object(_) => true,
    }
}

fn name_from_folder(path: &Path) -> String {
    // `@npmcli/name-from-folder`: scoped packages include the parent `@scope`.
    let Some(base) = path.file_name().and_then(|name| name.to_str()) else {
        return String::new();
    };
    let parent = path
        .parent()
        .and_then(|parent| parent.file_name())
        .and_then(|name| name.to_str())
        .unwrap_or("");
    if parent.starts_with('@') {
        format!("{parent}/{base}")
    } else {
        base.to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tree::Tree;
    use serde_json::json;

    fn project() -> (tempfile::TempDir, Tree) {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join("package.json"),
            r#"{"name":"root","version":"1.0.0","dependencies":{"foo":"^1.0.0"}}"#,
        )
        .unwrap();
        let mut package = Map::new();
        package.insert("name".into(), json!("root"));
        package.insert("version".into(), json!("1.0.0"));
        package.insert("dependencies".into(), json!({"foo": "^1.0.0"}));
        let mut tree = Tree::new(dir.path(), package);
        tree.add_child(
            tree.root,
            "foo",
            match json!({"name":"foo","version":"1.2.3","license":{"type":"MIT"}}).as_object() {
                Some(map) => map.clone(),
                None => unreachable!(),
            },
            Some("https://registry.npmjs.org/foo/-/foo-1.2.3.tgz".into()),
            Some("sha512-abc".into()),
        );
        (dir, tree)
    }

    #[test]
    fn writes_v3_packages_and_root_entry() {
        let (dir, mut tree) = project();
        // Flags are only final after edges resolve and dep flags run.
        tree.resolve_all_edges();
        crate::calc_dep_flags::calc_dep_flags(&mut tree, true);
        let lock = lockfile_from_tree(&tree, 3);
        assert_eq!(lock["name"], "root");
        assert_eq!(lock["version"], "1.0.0");
        assert_eq!(lock["lockfileVersion"], 3);
        assert_eq!(lock["requires"], true);
        assert!(lock.get("dependencies").is_none());
        let packages = lock["packages"].as_object().unwrap();
        assert_eq!(packages[""]["dependencies"]["foo"], "^1.0.0");
        let foo = packages["node_modules/foo"].as_object().unwrap();
        assert_eq!(foo["version"], "1.2.3");
        assert_eq!(foo["license"], "MIT");
        assert_eq!(foo["resolved"], "https://registry.npmjs.org/foo/-/foo-1.2.3.tgz");
        assert_eq!(foo["integrity"], "sha512-abc");
        // A production dependency of the root: no dev, optional or
        // extraneous flags in the lockfile.
        assert!(foo.get("dev").is_none());
        assert!(foo.get("optional").is_none());
        assert!(foo.get("extraneous").is_none());
        assert!(dir.path().join("package.json").exists());
    }

    #[test]
    fn scoped_folder_name_includes_scope() {
        assert_eq!(
            name_from_folder(Path::new("/p/node_modules/@scope/pkg")),
            "@scope/pkg"
        );
        assert_eq!(name_from_folder(Path::new("/p/node_modules/foo")), "foo");
    }

    #[test]
    fn save_lockfile_writes_json_file() {
        let (dir, tree) = project();
        let path = save_lockfile(&tree, 3).unwrap();
        assert_eq!(path, dir.path().join("package-lock.json"));
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(text.ends_with('\n'));
        let parsed: Value = serde_json::from_str(&text).unwrap();
        assert_eq!(parsed["packages"]["node_modules/foo"]["version"], "1.2.3");
    }

    #[test]
    fn v1_lockfile_uses_dependencies_only() {
        let (_dir, tree) = project();
        let lock = lockfile_from_tree(&tree, 1);
        assert!(lock.get("packages").is_none());
        assert_eq!(lock["dependencies"]["foo"]["version"], "1.2.3");
        assert_eq!(lock["dependencies"]["foo"]["integrity"], "sha512-abc");
    }
}
