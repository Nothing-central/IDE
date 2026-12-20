//! Partial port of `@npmcli/arborist/lib/arborist/load-virtual.js`.
//!
//! FLAG: reads `package-lock.json` directly rather than using Shrinkwrap. It
//! supports v2/v3 `packages` data and basic v1 dependency flattening, but does
//! not migrate lockfiles, verify root edge consistency, map workspaces, load
//! package extensions, or preserve patch/provenance metadata.

use crate::calc_dep_flags::calc_dep_flags;
use crate::node::{NodeData, NodeId};
use crate::relpath::relpath;
use crate::reset_dep_flags::reset_dep_flags;
use crate::tree::Tree;
use libnthpackagejson::{NormalizeOpts, PackageJson};
use serde_json::{Map, Value};
use std::collections::BTreeMap;
use std::fmt;
use std::fs;
use std::path::{Path, PathBuf};

#[derive(Debug)]
pub enum LoadVirtualError {
    Io {
        path: PathBuf,
        source: std::io::Error,
    },
    InvalidLockfile(String),
    NoLockfile,
    MissingTarget {
        link: String,
        target: String,
    },
}

impl fmt::Display for LoadVirtualError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io { path, source } => write!(f, "{}: {source}", path.display()),
            Self::InvalidLockfile(message) => write!(f, "invalid package-lock.json: {message}"),
            Self::NoLockfile => write!(
                f,
                "loadVirtual requires existing package-lock.json file (ENOLOCK)"
            ),
            Self::MissingTarget { link, target } => write!(
                f,
                "missing lockfile target '{target}' referenced by '{link}' (EMISSINGTARGET)"
            ),
        }
    }
}

impl std::error::Error for LoadVirtualError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Io { source, .. } => Some(source),
            _ => None,
        }
    }
}

/// Load a dependency tree from the project's package lockfile.
pub async fn load_virtual(path: impl AsRef<Path>) -> Result<Tree, LoadVirtualError> {
    let root_path = path.as_ref().to_path_buf();
    let lock_path = root_path.join("package-lock.json");
    let bytes = match fs::read(&lock_path) {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return Err(LoadVirtualError::NoLockfile)
        }
        Err(source) => {
            return Err(LoadVirtualError::Io {
                path: lock_path,
                source,
            })
        }
    };
    load_virtual_inner(&root_path, &bytes, false).await
}

/// Load a dependency tree from lockfile JSON bytes (for the ideal tree cache).
pub async fn load_virtual_from_bytes(
    root_path: impl AsRef<Path>,
    bytes: &[u8],
) -> Result<Tree, LoadVirtualError> {
    load_virtual_inner(root_path.as_ref(), bytes, false).await
}

/// Load a cached ideal lockfile preserving its package key order, so a WARM
/// install rewrites the same lockfile bytes a fresh resolution produced.
pub async fn load_virtual_from_bytes_ordered(
    root_path: impl AsRef<Path>,
    bytes: &[u8],
) -> Result<Tree, LoadVirtualError> {
    load_virtual_inner(root_path.as_ref(), bytes, true).await
}

async fn load_virtual_inner(
    root_path: &Path,
    bytes: &[u8],
    preserve_order: bool,
) -> Result<Tree, LoadVirtualError> {
    let root_path = root_path.to_path_buf();
    let data = serde_json::from_slice::<Value>(bytes)
        .map_err(|error| LoadVirtualError::InvalidLockfile(error.to_string()))?;
    let lock = data.as_object().ok_or_else(|| {
        LoadVirtualError::InvalidLockfile("top-level value must be an object".into())
    })?;
    let package_map = lock.get("packages").and_then(Value::as_object);
    let lock_root = package_map
        .and_then(|packages| packages.get(""))
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();

    let package = PackageJson::normalize_file(&root_path, NormalizeOpts::default())
        .ok()
        .and_then(|pkg| pkg.content().cloned())
        .or_else(|| Some(lock_root.clone()))
        .unwrap_or_default();
    let root_real = fs::canonicalize(&root_path).unwrap_or_else(|_| root_path.clone());
    let mut tree = Tree::new(&root_real, package);
    let mut packages = if let Some(packages) = package_map {
        packages
            .iter()
            .filter_map(|(location, meta)| {
                meta.as_object()
                    .cloned()
                    .map(|meta| (location.clone(), meta))
            })
            .collect::<BTreeMap<_, _>>()
    } else {
        BTreeMap::new()
    };
    let ordered_keys: Vec<String> = if preserve_order {
        package_map
            .map(|packages| packages.keys().cloned().collect())
            .unwrap_or_default()
    } else {
        Vec::new()
    };
    let mut packages_by_key: std::collections::HashMap<String, Map<String, Value>> =
        std::mem::take(&mut packages).into_iter().collect();

    if package_map.is_none() {
        let legacy = lock.get("dependencies").and_then(Value::as_object);
        if let Some(legacy) = legacy {
            flatten_legacy(legacy, "", &mut packages);
            packages_by_key = packages.into_iter().collect();
        } else if packages_by_key.is_empty() {
            return Err(LoadVirtualError::InvalidLockfile(
                "lockfile has neither packages nor dependencies".into(),
            ));
        }
    }
    packages_by_key.remove("");

    let mut node_ids = BTreeMap::from([(String::new(), tree.root)]);
    let mut locations: Vec<_> = if preserve_order {
        let mut ordered: Vec<String> = ordered_keys
            .into_iter()
            .filter(|key| key != "" && packages_by_key.contains_key(key))
            .collect();
        // Parents must exist before children; the fresh-resolution order
        // already satisfies this, but keep a stable fallback if a lockfile is
        // hand-edited.
        let mut seen = std::collections::HashSet::new();
        let mut result = Vec::with_capacity(ordered.len());
        let mut push_location = |location: &str,
                                  result: &mut Vec<String>,
                                  seen: &mut std::collections::HashSet<String>| {
            if !seen.insert(location.to_string()) {
                return;
            }
            if let Some(parent) = logical_parent(location) {
                if !parent.is_empty() && packages_by_key.contains_key(parent) && !seen.contains(parent) {
                    return;
                }
            }
            result.push(location.to_string());
        };
        for location in &ordered {
            push_location(location, &mut result, &mut seen);
        }
        for location in packages_by_key.keys() {
            if !seen.contains(location) {
                result.push(location.clone());
            }
        }
        ordered.clear();
        result
    } else {
        let mut all: Vec<_> = packages_by_key.keys().cloned().collect();
        all.sort_by_key(|location| (location.matches('/').count(), location.clone()));
        all
    };

    // Create non-link nodes first so all link targets can be resolved.
    for location in locations
        .iter()
        .filter(|location| !is_link(&packages_by_key[*location]))
    {
        let meta = &packages_by_key[location];
        let name = meta
            .get("name")
            .and_then(Value::as_str)
            .map(str::to_owned)
            .unwrap_or_else(|| name_from_location(location));
        let path = root_real.join(location);
        let parent_id = logical_parent(location).and_then(|parent| node_ids.get(parent).copied());
        let mut node = NodeData::new(
            NodeId(0),
            name,
            location.clone(),
            path.clone(),
            path,
            meta.clone(),
        );
        node.resolved = meta
            .get("resolved")
            .and_then(Value::as_str)
            .map(str::to_owned);
        node.integrity = meta
            .get("integrity")
            .and_then(Value::as_str)
            .map(str::to_owned);
        node.dev = bool_field(meta, "dev");
        node.optional = bool_field(meta, "optional");
        node.peer = bool_field(meta, "peer");
        node.extraneous = bool_field(meta, "extraneous");
        node.dev_optional = bool_field(meta, "devOptional") || node.dev || node.optional;
        node.in_bundle = bool_field(meta, "inBundle");
        let id = tree.add_raw_node(node, parent_id);
        node_ids.insert(location.clone(), id);
    }

    // Link entries point to another package location using a root-relative path.
    for location in locations
        .iter()
        .filter(|location| is_link(&packages_by_key[*location]))
    {
        let meta = &packages_by_key[location];
        let resolved = meta.get("resolved").and_then(Value::as_str).unwrap_or("");
        let target_location = resolve_lock_target(&root_real, resolved);
        let Some(target_id) = node_ids.get(&target_location).copied() else {
            return Err(LoadVirtualError::MissingTarget {
                link: location.clone(),
                target: target_location,
            });
        };
        let parent_id = logical_parent(location)
            .and_then(|parent| node_ids.get(parent).copied())
            .unwrap_or(tree.root);
        let name = name_from_location(location);
        let link_id = tree.add_link(parent_id, &name, target_id);
        tree.node_mut(link_id).dev = bool_field(meta, "dev");
        tree.node_mut(link_id).optional = bool_field(meta, "optional");
        tree.node_mut(link_id).peer = bool_field(meta, "peer");
        tree.node_mut(link_id).extraneous = bool_field(meta, "extraneous");
        tree.node_mut(link_id).dev_optional = bool_field(meta, "devOptional")
            || bool_field(meta, "dev")
            || bool_field(meta, "optional");
        node_ids.insert(location.clone(), link_id);
    }

    attach_fs_parents(&mut tree, &root_real);
    tree.resolve_all_edges();
    // Root manifest edges are authoritative. Recalculate flags so stale lock
    // metadata cannot make packages incorrectly appear non-extraneous.
    reset_dep_flags(&mut tree);
    calc_dep_flags(&mut tree, true);
    Ok(tree)
}

fn is_link(meta: &Map<String, Value>) -> bool {
    bool_field(meta, "link")
}

fn bool_field(meta: &Map<String, Value>, key: &str) -> bool {
    meta.get(key).and_then(Value::as_bool).unwrap_or(false)
}

fn logical_parent(location: &str) -> Option<&str> {
    if let Some(index) = location.rfind("/node_modules/") {
        Some(&location[..index])
    } else if location.starts_with("node_modules/") {
        Some("")
    } else {
        None
    }
}

fn name_from_location(location: &str) -> String {
    let mut parts = location.rsplit('/');
    let last = parts.next().unwrap_or(location);
    if let Some(scope) = parts.next().filter(|part| part.starts_with('@')) {
        format!("{scope}/{last}")
    } else {
        last.to_owned()
    }
}

fn resolve_lock_target(root: &Path, target: &str) -> String {
    let absolute = fs::canonicalize(root.join(target)).unwrap_or_else(|_| root.join(target));
    relpath(root, &absolute).unwrap_or_default()
}

fn attach_fs_parents(tree: &mut Tree, root: &Path) {
    let by_path: BTreeMap<_, _> = tree
        .nodes
        .iter()
        .filter(|node| !node.removed)
        .map(|node| (node.path.clone(), node.id))
        .collect();
    let candidates: Vec<_> = tree
        .nodes
        .iter()
        .filter(|node| !node.removed && node.id != tree.root && node.parent.is_none())
        .map(|node| (node.id, node.path.clone()))
        .collect();
    for (id, path) in candidates {
        let mut ancestor = path.parent();
        let mut parent_id = None;
        while let Some(dir) = ancestor {
            if let Some(found) = by_path.get(dir) {
                parent_id = Some(*found);
                break;
            }
            ancestor = dir.parent();
        }
        if parent_id.is_none() && path.starts_with(root) {
            parent_id = Some(tree.root);
        }
        if let Some(parent_id) = parent_id {
            tree.node_mut(id).fs_parent = Some(parent_id);
            tree.node_mut(parent_id).fs_children.insert(id);
        }
    }
}

fn flatten_legacy(
    dependencies: &Map<String, Value>,
    parent: &str,
    output: &mut BTreeMap<String, Map<String, Value>>,
) {
    for (name, value) in dependencies {
        let Some(source) = value.as_object() else {
            continue;
        };
        let location = if parent.is_empty() {
            format!("node_modules/{name}")
        } else {
            format!("{parent}/node_modules/{name}")
        };
        let mut meta = source.clone();
        if !meta.contains_key("name") {
            meta.insert("name".into(), Value::String(name.clone()));
        }
        let nested = source
            .get("dependencies")
            .and_then(Value::as_object)
            .cloned();
        if let Some(requires) = source.get("requires").cloned() {
            meta.insert("dependencies".into(), requires);
        } else {
            meta.remove("dependencies");
        }
        output.insert(location.clone(), meta);
        if let Some(nested) = nested {
            flatten_legacy(&nested, &location, output);
        }
    }
}
