//! Partial port of `@npmcli/arborist/lib/place-dep.js`.
//!
//! FLAG: placement walks requester ancestry and applies the direct decision
//! from `can-place-dep`. Peer-set placement, conflict warnings, replacement
//! subtree pruning, and deduplication passes are not implemented.

use crate::can_place_dep::{can_place_dep, PlacementState};
use crate::edge::{EdgeData, EdgeId};
use crate::node::{NodeData, NodeId};
use crate::tree::Tree;
use libnthpackagejson::{NormalizeOpts, PackageJson};
use serde_json::{Map, Value};
use std::path::{Component, Path, PathBuf};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlacementResult {
    Kept(NodeId),
    Placed(NodeId),
    Replaced(NodeId),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlacementConflict {
    pub name: String,
    pub spec: String,
}

/// Place a fetched package at the shallowest compatible point in the
/// requester's ancestry.
pub fn place_dep(
    tree: &mut Tree,
    edge_id: EdgeId,
    package: Map<String, Value>,
    resolved: Option<String>,
    integrity: Option<String>,
    prefer_dedupe: bool,
    explicit_request: bool,
) -> Result<PlacementResult, PlacementConflict> {
    let edge = tree.edge(edge_id).clone();
    // A `file:` spec for a directory installs as a link, not a copy.
    if edge.spec.starts_with("file:") {
        if let Some(result) = place_directory(tree, &edge) {
            return result;
        }
    }
    let requester = edge.from;
    let candidate = candidate_node(
        tree,
        requester,
        &edge.name,
        package.clone(),
        resolved.clone(),
        integrity.clone(),
    );
    let mut target = deepest_target(tree, requester, &edge.name);
    let mut best = None;

    while let Some(target_id) = target {
        let state = can_place_dep(
            tree,
            &candidate,
            target_id,
            edge_id,
            prefer_dedupe,
            explicit_request,
        );
        if state == PlacementState::Conflict {
            break;
        }
        best = Some((target_id, state));
        target = tree
            .node(target_id)
            .parent
            .or(tree.node(target_id).fs_parent);
    }

    let Some((target_id, state)) = best else {
        return Err(PlacementConflict {
            name: edge.name,
            spec: edge.spec,
        });
    };
    if state == PlacementState::Keep {
        if let Some(current) = tree.node(target_id).children.get(&edge.name) {
            return Ok(PlacementResult::Kept(*current));
        }
    }

    let replaced = tree.node(target_id).children.contains_key(&edge.name);
    let id = tree.add_child(target_id, &edge.name, package, resolved, integrity);
    tree.resolve_after_placement(target_id, &edge.name, id);
    if replaced {
        Ok(PlacementResult::Replaced(id))
    } else {
        Ok(PlacementResult::Placed(id))
    }
}

/// Place a directory-valued `file:` spec as a link plus a target node, like
/// Arborist's link installs. Returns `None` when the spec is not a directory.
fn place_directory(
    tree: &mut Tree,
    edge: &EdgeData,
) -> Option<Result<PlacementResult, PlacementConflict>> {
    let rel = edge.spec.strip_prefix("file:")?;
    let root = tree.root_path().clone();
    let target = Path::new(rel);
    let abs = if target.is_absolute() {
        target.to_path_buf()
    } else {
        root.join(target)
    };
    let real = std::fs::canonicalize(&abs).ok()?;
    if !real.is_dir() {
        return None;
    }

    let existing = tree
        .nodes
        .iter()
        .find(|node| !node.removed && !node.location.is_empty() && node.realpath == real)
        .map(|node| node.id);
    let target_id = match existing {
        Some(id) => id,
        None => {
            let package = PackageJson::normalize_file(&real, NormalizeOpts::default())
                .ok()
                .and_then(|package| package.content().cloned())
                .unwrap_or_default();
            let name = real
                .file_name()
                .and_then(|name| name.to_str())
                .unwrap_or("")
                .to_string();
            let location = relative_location(&root, &real);
            let node = NodeData::new(
                NodeId(0),
                name,
                location,
                real.clone(),
                real.clone(),
                package,
            );
            tree.add_raw_node(node, None)
        }
    };

    let link = tree.add_link(edge.from, &edge.name, target_id);
    tree.resolve_all_edges();
    Some(Ok(PlacementResult::Placed(link)))
}

fn relative_location(root: &Path, path: &Path) -> String {
    let root_components: Vec<_> = root.components().collect();
    let path_components: Vec<_> = path.components().collect();
    let common = root_components
        .iter()
        .zip(&path_components)
        .take_while(|(a, b)| a == b)
        .count();
    let mut result = PathBuf::new();
    for _ in &root_components[common..] {
        result.push("..");
    }
    for component in &path_components[common..] {
        if !matches!(component, Component::CurDir) {
            result.push(component.as_os_str());
        }
    }
    result.to_string_lossy().replace('\\', "/")
}

fn candidate_node(
    tree: &Tree,
    requester: NodeId,
    name: &str,
    package: Map<String, Value>,
    resolved: Option<String>,
    integrity: Option<String>,
) -> NodeData {
    let path: PathBuf = tree.node(requester).path.clone();
    let mut node = NodeData::new(
        NodeId(usize::MAX),
        name.to_owned(),
        String::new(),
        path.clone(),
        path,
        package,
    );
    node.resolved = resolved;
    node.integrity = integrity;
    node
}

fn deepest_target(tree: &Tree, requester: NodeId, name: &str) -> Option<NodeId> {
    let mut current = Some(requester);
    while let Some(id) = current {
        let node = tree.node(id);
        if id == tree.root
            || node.parent.is_none()
            || !node
                .edges_out
                .get(name)
                .is_some_and(|edge| tree.edge(*edge).edge_type.is_peer())
        {
            return Some(id);
        }
        current = node.parent.or(node.fs_parent);
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::can_place_dep::PlacementState;
    use serde_json::json;

    fn pkg(name: &str, version: &str, deps: Value) -> Map<String, Value> {
        json!({"name": name, "version": version, "dependencies": deps})
            .as_object()
            .unwrap()
            .clone()
    }

    #[test]
    fn conflicting_version_is_nested_under_its_dependent() {
        let dir = tempfile::tempdir().unwrap();
        let root_pkg = pkg("root", "1.0.0", json!({"chalk": "^4.1.2", "color-name": "1.1.3"}));
        let mut tree = Tree::new(dir.path(), root_pkg);
        let root = tree.root;
        tree.add_child(
            root,
            "chalk",
            pkg("chalk", "4.1.2", json!({"color-name": "^1.1.4"})),
            None,
            None,
        );
        tree.add_child(
            root,
            "color-name",
            pkg("color-name", "1.1.4", json!({})),
            None,
            None,
        );
        tree.resolve_all_edges();

        // Explicit `color-name@1.1.3` request replaces the root copy.
        let root_edge = tree.node(root).edges_out["color-name"];
        let result = place_dep(
            &mut tree,
            root_edge,
            pkg("color-name", "1.1.3", json!({})),
            None,
            None,
            false,
            true,
        )
        .unwrap();
        assert!(matches!(result, PlacementResult::Replaced(_)));
        tree.resolve_all_edges();
        assert_eq!(
            tree.node(root).children["color-name"],
            match result {
                PlacementResult::Replaced(id) => id,
                _ => unreachable!(),
            }
        );
        assert_eq!(
            tree.node(tree.node(root).children["color-name"])
                .version(),
            Some("1.1.3")
        );

        // Chalk still needs ^1.1.4, which now conflicts with the root copy.
        let chalk_id = tree.node(root).children["chalk"];
        let chalk_edge = tree.node(chalk_id).edges_out["color-name"];
        assert!(tree.edge(chalk_edge).error.is_some());
        let nested = place_dep(
            &mut tree,
            chalk_edge,
            pkg("color-name", "1.1.4", json!({})),
            None,
            None,
            false,
            false,
        )
        .unwrap();
        let PlacementResult::Placed(nested_id) = nested else {
            panic!("expected nested placement");
        };
        assert_eq!(
            tree.node(nested_id).location,
            "node_modules/chalk/node_modules/color-name"
        );
        assert_eq!(tree.node(nested_id).version(), Some("1.1.4"));
        tree.resolve_all_edges();
        assert!(tree.edge(chalk_edge).error.is_none());
    }

    #[test]
    fn explicit_version_replaces_compatible_root_version() {
        let dir = tempfile::tempdir().unwrap();
        let root_pkg = pkg("root", "1.0.0", json!({"chalk": "^4.1.2", "color-name": "1.1.3"}));
        let mut tree = Tree::new(dir.path(), root_pkg);
        let root = tree.root;
        tree.add_child(
            root,
            "chalk",
            pkg("chalk", "4.1.2", json!({"color-name": "~1.1.3"})),
            None,
            None,
        );
        tree.add_child(
            root,
            "color-name",
            pkg("color-name", "1.1.4", json!({})),
            None,
            None,
        );
        tree.resolve_all_edges();
        let root_edge = tree.node(root).edges_out["color-name"];
        let result = place_dep(
            &mut tree,
            root_edge,
            pkg("color-name", "1.1.3", json!({})),
            None,
            None,
            false,
            true,
        )
        .unwrap();
        assert!(matches!(result, PlacementResult::Replaced(_)));
        tree.resolve_all_edges();
        let chalk_id = tree.node(root).children["chalk"];
        let chalk_edge = tree.node(chalk_id).edges_out["color-name"];
        assert!(tree.edge(chalk_edge).error.is_none());
        assert!(tree
            .node(chalk_id)
            .children
            .get("color-name")
            .is_none());
        let check = can_place_dep(
            &tree,
            tree.node(tree.node(root).children["color-name"]),
            root,
            root_edge,
            false,
            false,
        );
        assert_eq!(check, PlacementState::Keep);
    }
}
