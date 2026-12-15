//! Port of `@npmcli/arborist/lib/calc-dep-flags.js`.
//!
//! FLAG: callers must resolve edges first; fs-parent traversal and Arborist's
//! full link topology are not modeled by this initial tree implementation.

use crate::tree::Tree;
use std::collections::BTreeSet;

/// Calculate the dev, optional, peer, and extraneous flags for the tree.
///
/// Edge targets must have been resolved with `Tree::resolve_all_edges` first.
pub fn calc_dep_flags(tree: &mut Tree, reset_root: bool) {
    if reset_root {
        let root = tree.root;
        let node = tree.node_mut(root);
        node.dev = false;
        node.optional = false;
        node.dev_optional = false;
        node.peer = false;
        node.extraneous = false;
    }

    let mut seen = BTreeSet::new();
    let mut queue = vec![tree.root];
    while let Some(node_id) = queue.pop() {
        seen.insert(node_id);

        let node = tree.node(node_id).clone();
        if !node.extraneous {
            let mut parent = node.parent.or(node.fs_parent);
            while let Some(parent_id) = parent {
                if !tree.node(parent_id).extraneous {
                    break;
                }
                tree.node_mut(parent_id).extraneous = false;
                parent = tree
                    .node(parent_id)
                    .parent
                    .or(tree.node(parent_id).fs_parent);
            }
        }

        if node.is_link {
            if let Some(target_id) = node.target {
                let target = tree.node_mut(target_id);
                let mut changed = false;
                if target.dev && !node.dev {
                    target.dev = false;
                    changed = true;
                }
                if target.optional && !node.optional {
                    target.optional = false;
                    changed = true;
                }
                if target.dev_optional && !node.dev_optional {
                    target.dev_optional = false;
                    changed = true;
                }
                if target.peer && !node.peer {
                    target.peer = false;
                    changed = true;
                }
                if target.extraneous && !node.extraneous {
                    target.extraneous = false;
                    changed = true;
                }
                if changed || !seen.contains(&target_id) {
                    queue.push(target_id);
                }
            }
            continue;
        }

        let outgoing: Vec<_> = node.edges_out.values().copied().collect();
        for edge_id in outgoing {
            let edge = tree.edge(edge_id).clone();
            let Some(target_id) = edge.to else { continue };
            let target = tree.node_mut(target_id);
            let mut changed = false;
            let (dev_edge, optional_edge, peer_edge) = (
                edge.edge_type.is_dev(),
                edge.edge_type.is_optional(),
                edge.edge_type.is_peer(),
            );

            if target.extraneous && !node.extraneous && !(peer_edge && optional_edge) {
                target.extraneous = false;
                changed = true;
            }
            if target.dev && !node.dev && !dev_edge {
                target.dev = false;
                changed = true;
            }
            if target.optional && !node.optional && !optional_edge {
                target.optional = false;
                changed = true;
            }
            if target.dev_optional
                && !node.dev_optional
                && !node.dev
                && !node.optional
                && !dev_edge
                && !optional_edge
            {
                target.dev_optional = false;
                changed = true;
            }
            if target.peer && !node.peer && !peer_edge {
                target.peer = false;
                changed = true;
            }
            if changed {
                queue.push(target_id);
            }
        }
    }

    seen.remove(&tree.root);
    for id in seen {
        let node = tree.node_mut(id);
        if node.dev_optional && (node.dev || node.optional) {
            node.dev_optional = false;
        }
    }
}
