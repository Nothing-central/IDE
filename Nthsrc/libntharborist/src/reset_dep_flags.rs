//! Port of `@npmcli/arborist/lib/reset-dep-flags.js`.

use crate::tree::Tree;

/// Reset dependency flags on every active node to their initial `true` state.
pub fn reset_dep_flags(tree: &mut Tree) {
    for node in &mut tree.nodes {
        if node.removed {
            continue;
        }
        node.dev = true;
        node.optional = true;
        node.dev_optional = true;
        node.peer = true;
        node.extraneous = true;
    }
}
