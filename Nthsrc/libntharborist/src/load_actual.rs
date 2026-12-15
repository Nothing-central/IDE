//! Partial port of `@npmcli/arborist/lib/arborist/load-actual.js`.
//!
//! FLAG: this loader scans `node_modules` recursively, resolves symlinks, and
//! recalculates edges and dependency flags. Hidden lockfiles, workspaces,
//! package/ npm extensions, global mode, root transplantation, filters, and
//! missing-dependency ancestor scans are not implemented yet. Filesystem calls
//! are synchronous even though the entry point is async.

use crate::calc_dep_flags::calc_dep_flags;
use crate::node::{NodeData, NodeId};
use crate::tree::Tree;
use libnthpackagejson::{NormalizeOpts, PackageJson};
use serde_json::{Map, Value};
use std::collections::{HashMap, HashSet};
use std::fmt;
use std::fs;
use std::path::{Path, PathBuf};

#[derive(Debug)]
pub struct LoadActualError {
    path: PathBuf,
    source: std::io::Error,
}

impl fmt::Display for LoadActualError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "could not resolve project path {}: {}",
            self.path.display(),
            self.source
        )
    }
}

impl std::error::Error for LoadActualError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        Some(&self.source)
    }
}

/// Load a project's installed dependency tree from disk.
pub async fn load_actual(path: impl AsRef<Path>) -> Result<Tree, LoadActualError> {
    let path = path.as_ref().to_path_buf();
    let real = fs::canonicalize(&path).map_err(|source| LoadActualError {
        path: path.clone(),
        source,
    })?;
    let (package, error) = read_manifest(&real);
    // Arborist resolves its working path before scanning; storing the canonical
    // root here also keeps children beneath a symlinked cwd from looking like
    // symlinks themselves.
    let mut tree = Tree::new(&real, package);
    tree.node_mut(tree.root).error = error;

    let root = tree.root;
    let mut loader = ActualLoader {
        tree: &mut tree,
        root_real: real.clone(),
        cache: HashMap::from([(real, root)]),
        scanned: HashSet::new(),
    };
    loader.scan(root);
    loader.attach_fs_parents();
    loader.tree.resolve_all_edges();
    calc_dep_flags(loader.tree, true);
    Ok(tree)
}

struct ActualLoader<'a> {
    tree: &'a mut Tree,
    root_real: PathBuf,
    cache: HashMap<PathBuf, NodeId>,
    scanned: HashSet<PathBuf>,
}

impl ActualLoader<'_> {
    fn scan(&mut self, node_id: NodeId) {
        let real = self.tree.node(node_id).realpath.clone();
        if !self.scanned.insert(real.clone()) {
            return;
        }
        let modules = real.join("node_modules");
        let Ok(entries) = fs::read_dir(&modules) else {
            return;
        };
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            if name.starts_with('.') {
                continue;
            }
            let path = entry.path();
            if name.starts_with('@') && entry.file_type().is_ok_and(|t| t.is_dir()) {
                let Ok(scoped) = fs::read_dir(path) else {
                    continue;
                };
                for package in scoped.flatten() {
                    let package_name = package.file_name().to_string_lossy().into_owned();
                    if package_name.starts_with('.') {
                        continue;
                    }
                    self.load_entry(node_id, &format!("{name}/{package_name}"), package.path());
                }
            } else {
                self.load_entry(node_id, &name, path);
            }
        }
    }

    fn load_entry(&mut self, parent_id: NodeId, name: &str, path: PathBuf) {
        let real = match fs::canonicalize(&path) {
            Ok(real) => real,
            Err(err) => {
                let id = self.tree.add_child(parent_id, name, Map::new(), None, None);
                self.tree.node_mut(id).error = Some(err.to_string());
                return;
            }
        };

        let is_link = fs::symlink_metadata(&path)
            .is_ok_and(|metadata| metadata.file_type().is_symlink())
            || path != real;
        if is_link {
            let target_id = self.load_target(&real);
            self.tree.add_link(parent_id, name, target_id);
            return;
        }

        let (package, error) = read_manifest(&real);
        let resolved = package
            .get("_resolved")
            .and_then(Value::as_str)
            .map(str::to_owned);
        let integrity = package
            .get("_integrity")
            .and_then(Value::as_str)
            .map(str::to_owned);
        let node_id = self
            .tree
            .add_child(parent_id, name, package, resolved, integrity);
        self.tree.node_mut(node_id).error = error;
        self.cache.insert(real, node_id);
        self.scan(node_id);
    }

    fn load_target(&mut self, real: &Path) -> NodeId {
        if let Some(id) = self.cache.get(real) {
            return *id;
        }
        let (package, error) = read_manifest(real);
        let location = real
            .strip_prefix(&self.root_real)
            .map(|p| p.to_string_lossy().replace('\\', "/"))
            .unwrap_or_else(|_| relative_location(&self.root_real, real));
        let name = real
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("")
            .to_string();
        let mut node = NodeData::new(
            NodeId(0),
            name,
            location,
            real.to_path_buf(),
            real.to_path_buf(),
            package,
        );
        node.error = error;
        let id = self.tree.add_raw_node(node, None);
        self.cache.insert(real.to_path_buf(), id);
        self.scan(id);
        id
    }

    fn attach_fs_parents(&mut self) {
        let ids: Vec<_> = self
            .tree
            .nodes
            .iter()
            .filter(|node| !node.removed && node.id != self.tree.root && node.parent.is_none())
            .map(|node| node.id)
            .collect();
        for id in ids {
            let path = self.tree.node(id).realpath.clone();
            let mut ancestor = path.parent();
            let mut found = None;
            while let Some(dir) = ancestor {
                if let Ok(real_dir) = fs::canonicalize(dir) {
                    if let Some(parent_id) = self.cache.get(&real_dir) {
                        found = Some(*parent_id);
                        break;
                    }
                }
                ancestor = dir.parent();
            }
            if let Some(parent_id) = found {
                self.tree.node_mut(id).fs_parent = Some(parent_id);
                self.tree.node_mut(parent_id).fs_children.insert(id);
            }
        }
    }
}

fn read_manifest(path: &Path) -> (Map<String, Value>, Option<String>) {
    match PackageJson::normalize_file(path, NormalizeOpts::default()) {
        Ok(package) => (package.content().cloned().unwrap_or_default(), None),
        Err(error) => (Map::new(), Some(error.to_string())),
    }
}

fn relative_location(root: &Path, path: &Path) -> String {
    let relative = path
        .strip_prefix(root)
        .map(Path::to_path_buf)
        .unwrap_or_else(|_| {
            let mut result = PathBuf::new();
            let root_components: Vec<_> = root.components().collect();
            let path_components: Vec<_> = path.components().collect();
            let common = root_components
                .iter()
                .zip(&path_components)
                .take_while(|(a, b)| a == b)
                .count();
            for _ in &root_components[common..] {
                result.push("..");
            }
            for component in &path_components[common..] {
                result.push(component.as_os_str());
            }
            result
        });
    relative.to_string_lossy().replace('\\', "/")
}
