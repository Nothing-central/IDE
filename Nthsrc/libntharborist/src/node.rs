//! Port of `@npmcli/arborist/lib/node.js` (arena-backed node model).

use crate::edge::EdgeId;
use serde_json::{Map, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct NodeId(pub usize);

#[derive(Debug, Clone)]
pub struct NodeData {
    pub id: NodeId,
    /// Folder name inside `node_modules` (or package name for root).
    pub name: String,
    /// `package.json` `name` field (may differ from `name` for aliases).
    pub pkg_name: String,
    /// Location relative to project root, e.g. `""`, `"node_modules/foo"`,
    /// `"node_modules/foo/node_modules/bar"`.
    pub location: String,
    pub path: PathBuf,
    pub realpath: PathBuf,
    pub resolved: Option<String>,
    pub integrity: Option<String>,
    pub package: Map<String, Value>,
    pub parent: Option<NodeId>,
    pub children: BTreeMap<String, NodeId>,
    pub fs_parent: Option<NodeId>,
    pub fs_children: BTreeSet<NodeId>,
    pub is_link: bool,
    pub target: Option<NodeId>,
    /// Links that point to this node.
    pub links_in: BTreeSet<NodeId>,
    pub edges_out: BTreeMap<String, EdgeId>,
    pub edges_in: Vec<EdgeId>,
    pub dev: bool,
    pub optional: bool,
    pub dev_optional: bool,
    pub peer: bool,
    pub extraneous: bool,
    pub in_bundle: bool,
    pub in_dep_bundle: bool,
    pub overridden: bool,
    pub error: Option<String>,
    /// True if this node has been detached/removed from the tree.
    pub removed: bool,
    /// Optional node that cannot be installed on this platform. It stays in
    /// the ideal tree (and lockfile) but reify does not extract it.
    pub inert: bool,
}

impl NodeData {
    pub fn new(
        id: NodeId,
        name: String,
        location: String,
        path: PathBuf,
        realpath: PathBuf,
        package: Map<String, Value>,
    ) -> Self {
        let pkg_name = package
            .get("name")
            .and_then(Value::as_str)
            .map(str::to_string)
            .unwrap_or_else(|| name.clone());
        let resolved = package
            .get("_resolved")
            .and_then(Value::as_str)
            .map(str::to_string);
        let integrity = package
            .get("_integrity")
            .and_then(Value::as_str)
            .map(str::to_string);

        Self {
            id,
            name,
            pkg_name,
            location,
            path,
            realpath,
            resolved,
            integrity,
            package,
            parent: None,
            children: BTreeMap::new(),
            fs_parent: None,
            fs_children: BTreeSet::new(),
            is_link: false,
            target: None,
            links_in: BTreeSet::new(),
            edges_out: BTreeMap::new(),
            edges_in: Vec::new(),
            dev: true,
            optional: true,
            dev_optional: true,
            peer: true,
            extraneous: true,
            in_bundle: false,
            in_dep_bundle: false,
            overridden: false,
            error: None,
            removed: false,
            inert: false,
        }
    }

    pub fn is_root(&self) -> bool {
        self.location.is_empty() && self.parent.is_none()
    }

    pub fn version(&self) -> Option<&str> {
        self.package.get("version").and_then(Value::as_str)
    }

    pub fn package_id(&self) -> String {
        match self.version() {
            Some(v) => format!("{}@{v}", self.pkg_name),
            None => self.pkg_name.clone(),
        }
    }

    pub fn has_shrinkwrap(&self) -> bool {
        self.package
            .get("_hasShrinkwrap")
            .and_then(Value::as_bool)
            .unwrap_or(false)
    }

    /// Extract `(bin_name, relative_script_path)` pairs from `package.bin`.
    pub fn bin_entries(&self) -> Vec<(String, String)> {
        match self.package.get("bin") {
            Some(Value::String(script)) => {
                let bin_name = self
                    .pkg_name
                    .rsplit('/')
                    .next()
                    .unwrap_or(&self.pkg_name)
                    .to_string();
                vec![(bin_name, script.clone())]
            }
            Some(Value::Object(map)) => map
                .iter()
                .filter_map(|(k, v)| v.as_str().map(|s| (k.clone(), s.to_string())))
                .collect(),
            _ => Vec::new(),
        }
    }
}
