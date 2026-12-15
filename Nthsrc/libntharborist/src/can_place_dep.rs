//! Partial port of `@npmcli/arborist/lib/can-place-dep.js`.
//!
//! FLAG: this implements direct version, edge, replacement, and target-peer
//! checks. Recursive peer-set placement, audit-fix downgrade policy, override
//! compatibility, bundles, and peer-entry-set replacement are not modeled.

use crate::dep_valid::dep_valid;
use crate::edge::EdgeId;
use crate::node::{NodeData, NodeId};
use crate::tree::Tree;
use std::collections::HashSet;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlacementState {
    Conflict,
    Ok,
    Replace,
    Keep,
}

/// Decide whether `candidate` can satisfy `edge` when placed under `target`.
/// This function only reads the tree.
pub fn can_place_dep(
    tree: &Tree,
    candidate: &NodeData,
    target_id: NodeId,
    edge_id: EdgeId,
    prefer_dedupe: bool,
    explicit_request: bool,
) -> PlacementState {
    let edge = tree.edge(edge_id);
    let target = tree.node(target_id);
    let current_id = target.children.get(&edge.name).copied();
    let target_edge = target.edges_out.get(&edge.name).copied();

    if let Some(target_edge_id) = target_edge {
        if tree.edge(target_edge_id).edge_type.is_peer() && target.parent.is_some() {
            return PlacementState::Conflict;
        }
        if current_id.is_none()
            && target_edge_id != edge_id
            && !candidate_satisfies_edge(tree, candidate, target_edge_id)
        {
            return PlacementState::Conflict;
        }
    }

    let Some(current_id) = current_id else {
        if let Some(resolved) = resolve_from(tree, target_id, &edge.name) {
            for incoming in &tree.node(resolved).edges_in {
                let incoming = tree.edge(*incoming);
                if incoming.error.is_none()
                    && incoming.to == Some(resolved)
                    && is_descendant_of(tree, incoming.from, target_id)
                    && !candidate_satisfies_edge(tree, candidate, incoming.id)
                {
                    return PlacementState::Conflict;
                }
            }
        }
        return PlacementState::Ok;
    };

    let current = tree.node(current_id);
    if matches(candidate, current) && candidate_satisfies_edge(tree, current, edge_id) {
        return if explicit_request {
            PlacementState::Replace
        } else {
            PlacementState::Keep
        };
    }

    // When the requester itself already has a different version and this is
    // the deepest target, replace it (npm's canPlaceDep `REPLACE` branch).
    // Any dependents whose edges become invalid are resolved again and get
    // the other version nested under them.
    if !candidate_satisfies_edge(tree, current, edge_id)
        && !edge.edge_type.is_peer()
        && target_id == edge.from
        && target_id
            == deepest_nesting_target(tree, edge.from, &edge.name).unwrap_or(target_id)
    {
        return PlacementState::Replace;
    }

    let current_version = current.version();
    let new_version = candidate.version();
    let newer = current_version
        .zip(new_version)
        .is_some_and(|(current, new)| libnthsemver::gte(new, current, true).unwrap_or(false));
    if newer && can_replace(tree, candidate, current_id) {
        return PlacementState::Replace;
    }

    if candidate_satisfies_edge(tree, current, edge_id) && (!explicit_request || prefer_dedupe) {
        return PlacementState::Keep;
    }

    if prefer_dedupe && !newer && can_replace(tree, candidate, current_id) {
        return PlacementState::Replace;
    }

    PlacementState::Conflict
}

fn candidate_satisfies_edge(tree: &Tree, candidate: &NodeData, edge_id: EdgeId) -> bool {
    let edge = tree.edge(edge_id);
    candidate.name == edge.name
        && dep_valid(
            candidate,
            &edge.spec,
            edge.accept.as_deref(),
            tree.node(edge.from),
        )
}

fn matches(candidate: &NodeData, current: &NodeData) -> bool {
    if candidate.name != current.name || candidate.pkg_name != current.pkg_name {
        return false;
    }
    if let (Some(a), Some(b)) = (&candidate.integrity, &current.integrity) {
        return a == b;
    }
    if let (Some(a), Some(b)) = (&candidate.resolved, &current.resolved) {
        return a == b;
    }
    candidate.version().is_some() && candidate.version() == current.version()
}

fn can_replace(tree: &Tree, candidate: &NodeData, current_id: NodeId) -> bool {
    let current = tree.node(current_id);
    if candidate.name != current.name || candidate.pkg_name != current.pkg_name {
        return false;
    }
    let replaceable_set = dependency_set(tree, current_id);
    current.edges_in.iter().all(|edge_id| {
        let edge = tree.edge(*edge_id);
        replaceable_set.contains(&edge.from) || candidate_satisfies_edge(tree, candidate, *edge_id)
    })
}

fn dependency_set(tree: &Tree, start: NodeId) -> HashSet<NodeId> {
    let mut set = HashSet::from([start]);
    let mut queue = vec![start];
    while let Some(node_id) = queue.pop() {
        for edge_id in tree.node(node_id).edges_out.values() {
            let edge = tree.edge(*edge_id);
            if let Some(to) = edge.to.filter(|_| edge.error.is_none()) {
                if set.insert(to) {
                    queue.push(to);
                }
            }
        }
    }
    loop {
        let remove: Vec<_> = set
            .iter()
            .copied()
            .filter(|id| {
                tree.node(*id).edges_in.iter().any(|edge_id| {
                    let edge = tree.edge(*edge_id);
                    edge.error.is_none() && !set.contains(&edge.from)
                })
            })
            .collect();
        if remove.is_empty() {
            break;
        }
        for id in remove {
            set.remove(&id);
        }
    }
    set
}

fn deepest_nesting_target(tree: &Tree, start: NodeId, name: &str) -> Option<NodeId> {
    let mut current = Some(start);
    while let Some(id) = current {
        let node = tree.node(id);
        if id == tree.root || node.parent.is_none() || node.is_link {
            return Some(id);
        }
        let is_peer = node
            .edges_out
            .get(name)
            .is_some_and(|edge| tree.edge(*edge).edge_type.is_peer());
        if !is_peer {
            return Some(id);
        }
        current = node.parent.or(node.fs_parent);
    }
    None
}

fn resolve_from(tree: &Tree, start: NodeId, name: &str) -> Option<NodeId> {
    let mut current = Some(start);
    while let Some(id) = current {
        if let Some(child) = tree.node(id).children.get(name) {
            if !tree.node(*child).removed {
                return Some(*child);
            }
        }
        current = tree.node(id).parent.or(tree.node(id).fs_parent);
    }
    None
}

fn is_descendant_of(tree: &Tree, node: NodeId, ancestor: NodeId) -> bool {
    let mut current = Some(node);
    while let Some(id) = current {
        if id == ancestor {
            return true;
        }
        current = tree.node(id).parent.or(tree.node(id).fs_parent);
    }
    false
}
