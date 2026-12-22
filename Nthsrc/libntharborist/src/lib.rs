//! Rust port of the core data model in `@npmcli/arborist`.
//!
//! Tree construction from disk, ideal-tree planning, lockfile saving and
//! reification are ported. Workspaces, audit and the hidden lockfile are not.
//!
//! FLAG: this is a partial port; Arborist's link/workspace behavior and
//! lockfile-backed validation are not represented completely.

pub mod bin_links;
pub mod build_ideal_tree;
pub mod calc_dep_flags;
pub mod can_place_dep;
pub mod dep_valid;
pub mod edge;
pub mod inventory;
pub mod link;
pub mod load_actual;
pub mod load_virtual;
pub mod node;
pub mod place_dep;
pub mod reify;
pub mod relpath;
pub mod reset_dep_flags;
pub mod shrinkwrap;
pub mod tree;

pub use build_ideal_tree::{
    build_ideal_tree, build_ideal_tree_with_options, BuildIdealTreeError, IdealTreeOptions,
    SaveType,
};
pub use can_place_dep::{can_place_dep, PlacementState};
pub use edge::{EdgeData, EdgeError, EdgeId, EdgeType};
pub use inventory::Inventory;
pub use load_actual::{load_actual, LoadActualError};
pub use load_virtual::{load_virtual, LoadVirtualError};
pub use node::{NodeData, NodeId};
pub use place_dep::{place_dep, PlacementConflict, PlacementResult};
pub use reify::{reify, DiffAction, DiffEntry, ReifyError, ReifyOptions, ReifyResult};
pub use shrinkwrap::{
    lockfile_from_tree, save_lockfile, saved_spec, update_root_specs, SaveSpecOptions,
    ShrinkwrapError, DEFAULT_LOCKFILE_VERSION,
};
pub use tree::Tree;
