//! Core link operations from `@npmcli/arborist/lib/link.js`.
//!
//! FLAG: root changes, metadata relisting, and filesystem-parent discovery
//! remain unimplemented.

use crate::node::{NodeData, NodeId};
use crate::relpath::relpath;
use crate::tree::Tree;
use serde_json::{Map, Value};
use std::path::Path;

impl Tree {
    /// Add a package link under a parent's `node_modules`, pointing to target.
    pub fn add_link(&mut self, mut parent_id: NodeId, name: &str, target_id: NodeId) -> NodeId {
        if self.nodes[parent_id.0].is_link {
            parent_id = self.nodes[parent_id.0].target.unwrap_or(parent_id);
        }
        if let Some(existing) = self.nodes[parent_id.0].children.get(name).copied() {
            self.remove_node(existing);
        }

        let parent_location = self.nodes[parent_id.0].location.clone();
        let parent_path = self.nodes[parent_id.0].path.clone();
        let location = if parent_location.is_empty() {
            format!("node_modules/{name}")
        } else {
            format!("{parent_location}/node_modules/{name}")
        };
        let path = parent_path.join("node_modules").join(name);
        let target_path = self.nodes[target_id.0].path.clone();
        let package = self.nodes[target_id.0].package.clone();
        let id = NodeId(self.nodes.len());
        let mut link = NodeData::new(id, name.to_string(), location, path, target_path, package);
        link.parent = Some(parent_id);
        link.is_link = true;
        link.target = Some(target_id);
        link.resolved = link_resolved(&link.path, &link.realpath);
        self.nodes.push(link);
        self.nodes[parent_id.0]
            .children
            .insert(name.to_string(), id);
        self.nodes[target_id.0].links_in.insert(id);
        self.rebuild_edges_for(id);
        id
    }

    /// Change a link's target while keeping both sides of the relationship in sync.
    pub fn set_link_target(&mut self, link_id: NodeId, target_id: Option<NodeId>) {
        if !self.nodes[link_id.0].is_link || self.nodes[link_id.0].target == target_id {
            return;
        }
        if let Some(old_target) = self.nodes[link_id.0].target {
            self.nodes[old_target.0].links_in.remove(&link_id);
        }

        self.nodes[link_id.0].target = target_id;
        if let Some(target_id) = target_id {
            let target_path = self.nodes[target_id.0].path.clone();
            let package = self.nodes[target_id.0].package.clone();
            self.nodes[link_id.0].realpath = target_path;
            self.nodes[link_id.0].package = package;
            self.nodes[link_id.0].pkg_name = self.nodes[target_id.0].pkg_name.clone();
            self.nodes[target_id.0].links_in.insert(link_id);
        } else {
            self.nodes[link_id.0].package = Map::<String, Value>::new();
        }
        let path = self.nodes[link_id.0].path.clone();
        let realpath = self.nodes[link_id.0].realpath.clone();
        self.nodes[link_id.0].resolved = link_resolved(&path, &realpath);
        self.rebuild_edges_for(link_id);
    }
}

fn link_resolved(link_path: &Path, target_path: &Path) -> Option<String> {
    let parent = link_path.parent()?;
    relpath(parent, target_path).map(|path| format!("file:{path}"))
}
