//! Arena-backed dependency tree, inventory, and edge resolution.

use crate::dep_valid::dep_valid;
use crate::edge::{EdgeData, EdgeError, EdgeId, EdgeType};
use crate::inventory::Inventory;
use crate::node::{NodeData, NodeId};
use serde_json::{Map, Value};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone)]
pub struct Tree {
    pub root: NodeId,
    pub nodes: Vec<NodeData>,
    pub edges: Vec<EdgeData>,
    /// Memoized `dep_valid` result per edge: (target, fingerprint, valid).
    edge_valid: Vec<Option<(NodeId, u64, bool)>>,
}

impl Tree {
    pub fn new(root_path: impl AsRef<Path>, package: Map<String, Value>) -> Self {
        let path = root_path.as_ref().to_path_buf();
        let realpath = std::fs::canonicalize(&path).unwrap_or_else(|_| path.clone());
        let name = package
            .get("name")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        let mut root = NodeData::new(NodeId(0), name, String::new(), path, realpath, package);
        root.dev = false;
        root.optional = false;
        root.dev_optional = false;
        root.peer = false;
        root.extraneous = false;

        let mut tree = Self {
            root: NodeId(0),
            nodes: vec![root],
            edges: Vec::new(),
            edge_valid: Vec::new(),
        };
        tree.rebuild_edges_for(NodeId(0));
        tree
    }

    pub fn node(&self, id: NodeId) -> &NodeData {
        &self.nodes[id.0]
    }

    pub fn node_mut(&mut self, id: NodeId) -> &mut NodeData {
        &mut self.nodes[id.0]
    }

    pub fn edge(&self, id: EdgeId) -> &EdgeData {
        &self.edges[id.0]
    }

    pub fn edge_mut(&mut self, id: EdgeId) -> &mut EdgeData {
        &mut self.edges[id.0]
    }

    /// Add or replace a child package under `parent_id`'s `node_modules`.
    pub fn add_child(
        &mut self,
        mut parent_id: NodeId,
        name: &str,
        package: Map<String, Value>,
        resolved: Option<String>,
        integrity: Option<String>,
    ) -> NodeId {
        if self.nodes[parent_id.0].is_link {
            parent_id = self.nodes[parent_id.0].target.unwrap_or(parent_id);
        }
        let parent_loc = self.nodes[parent_id.0].location.clone();
        let parent_path = self.nodes[parent_id.0].path.clone();
        let location = if parent_loc.is_empty() {
            format!("node_modules/{name}")
        } else {
            format!("{parent_loc}/node_modules/{name}")
        };
        let path = parent_path.join("node_modules").join(name);
        let realpath = path.clone();

        if let Some(&existing_id) = self.nodes[parent_id.0].children.get(name) {
            let existing = &mut self.nodes[existing_id.0];
            existing.package = package;
            existing.pkg_name = existing
                .package
                .get("name")
                .and_then(Value::as_str)
                .map(str::to_string)
                .unwrap_or_else(|| name.to_string());
            existing.resolved = resolved.or_else(|| {
                existing
                    .package
                    .get("_resolved")
                    .and_then(Value::as_str)
                    .map(str::to_string)
            });
            existing.integrity = integrity.or_else(|| {
                existing
                    .package
                    .get("_integrity")
                    .and_then(Value::as_str)
                    .map(str::to_string)
            });
            existing.removed = false;
            self.rebuild_edges_for(existing_id);
            return existing_id;
        }

        let id = NodeId(self.nodes.len());
        let mut node = NodeData::new(id, name.to_string(), location, path, realpath, package);
        if resolved.is_some() {
            node.resolved = resolved;
        }
        if integrity.is_some() {
            node.integrity = integrity;
        }
        node.parent = Some(parent_id);
        self.nodes.push(node);
        self.nodes[parent_id.0]
            .children
            .insert(name.to_string(), id);
        self.rebuild_edges_for(id);
        id
    }

    pub fn add_raw_node(&mut self, mut node: NodeData, parent_id: Option<NodeId>) -> NodeId {
        let id = NodeId(self.nodes.len());
        node.id = id;
        node.parent = parent_id;
        let name = node.name.clone();
        self.nodes.push(node);
        if let Some(pid) = parent_id {
            self.nodes[pid.0].children.insert(name, id);
        }
        self.rebuild_edges_for(id);
        id
    }

    pub fn remove_node(&mut self, id: NodeId) {
        if id == self.root {
            return;
        }
        if let Some(parent_id) = self.nodes[id.0].parent {
            let name = self.nodes[id.0].name.clone();
            self.nodes[parent_id.0].children.remove(&name);
        }
        let child_ids: Vec<NodeId> = self.nodes[id.0].children.values().copied().collect();
        for cid in child_ids {
            self.remove_node(cid);
        }
        if let Some(target_id) = self.nodes[id.0].target {
            self.nodes[target_id.0].links_in.remove(&id);
        }
        let links_in: Vec<_> = self.nodes[id.0].links_in.iter().copied().collect();
        for link_id in links_in {
            self.set_link_target(link_id, None);
        }
        let outgoing: Vec<_> = self.nodes[id.0].edges_out.values().copied().collect();
        for edge_id in outgoing {
            self.deactivate_edge(edge_id);
        }
        self.nodes[id.0].removed = true;
    }

    /// Rebuild outgoing edges for `node_id` from its `package` manifest.
    /// Precedence matches Arborist's `Node#loadDeps`: peerDependencies,
    /// dependencies, optionalDependencies, devDependencies (root only).
    pub fn rebuild_edges_for(&mut self, node_id: NodeId) {
        let old_edges: Vec<_> = self.nodes[node_id.0].edges_out.values().copied().collect();
        for edge_id in old_edges {
            self.deactivate_edge(edge_id);
        }
        self.nodes[node_id.0].edges_out.clear();
        if self.nodes[node_id.0].is_link {
            return;
        }
        let pkg = self.nodes[node_id.0].package.clone();
        let is_root = self.nodes[node_id.0].is_root();

        let mut specs: BTreeMap<String, (String, EdgeType)> = BTreeMap::new();

        let insert_deps =
            |specs: &mut BTreeMap<String, (String, EdgeType)>, key: &str, edge_type: EdgeType| {
                if let Some(Value::Object(map)) = pkg.get(key) {
                    for (name, val) in map {
                        if let Some(spec) = val.as_str() {
                            specs.insert(name.clone(), (spec.to_string(), edge_type));
                        }
                    }
                }
            };

        if is_root {
            insert_deps(&mut specs, "devDependencies", EdgeType::Dev);
        }

        // Handle peerDependencies + peerDependenciesMeta.{name}.optional
        if let Some(Value::Object(peers)) = pkg.get("peerDependencies") {
            let meta = pkg.get("peerDependenciesMeta").and_then(Value::as_object);
            for (name, val) in peers {
                if let Some(spec) = val.as_str() {
                    let is_opt = meta
                        .and_then(|m| m.get(name))
                        .and_then(Value::as_object)
                        .and_then(|o| o.get("optional"))
                        .and_then(Value::as_bool)
                        .unwrap_or(false);
                    let et = if is_opt {
                        EdgeType::PeerOptional
                    } else {
                        EdgeType::Peer
                    };
                    specs.insert(name.clone(), (spec.to_string(), et));
                }
            }
        }

        insert_deps(&mut specs, "dependencies", EdgeType::Prod);
        insert_deps(&mut specs, "optionalDependencies", EdgeType::Optional);

        for (name, (spec, edge_type)) in specs {
            let edge_id = EdgeId(self.edges.len());
            self.edges.push(EdgeData::new(
                edge_id,
                node_id,
                name.clone(),
                spec,
                edge_type,
                None,
            ));
            self.nodes[node_id.0].edges_out.insert(name, edge_id);
        }
    }

    fn deactivate_edge(&mut self, edge_id: EdgeId) {
        let edge = &mut self.edges[edge_id.0];
        edge.active = false;
        if let Some(target_id) = edge.to.take() {
            if let Some(pos) = self.nodes[target_id.0]
                .edges_in
                .iter()
                .position(|e| e.0 == edge_id.0)
            {
                self.nodes[target_id.0].edges_in.remove(pos);
            }
        }
        edge.error = None;
        if let Some(slot) = self.edge_valid.get_mut(edge_id.0) {
            *slot = None;
        }
    }

    /// Resolve one active edge, keeping `edges_in` and the validity cache
    /// consistent with a full `resolve_all_edges` pass.
    fn resolve_edge(&mut self, idx: usize) {
        if idx >= self.edge_valid.len() {
            self.edge_valid.resize(self.edges.len(), None);
        }
        if !self.edges[idx].active {
            return;
        }
        let old_to = self.edges[idx].to.take();
        if let Some(target_id) = old_to {
            if let Some(pos) = self.nodes[target_id.0]
                .edges_in
                .iter()
                .position(|e| e.0 == idx)
            {
                self.nodes[target_id.0].edges_in.remove(pos);
            }
        }
        self.edges[idx].error = None;
        let from_id = self.edges[idx].from;
        if self.nodes[from_id.0].removed {
            self.edge_valid[idx] = None;
            return;
        }
        let mut cur = Some(from_id);
        let mut found = None;
        while let Some(cid) = cur {
            if let Some(&target_id) = self.nodes[cid.0].children.get(&self.edges[idx].name) {
                if !self.nodes[target_id.0].removed {
                    found = Some(target_id);
                    break;
                }
            }
            cur = self.nodes[cid.0].parent.or(self.nodes[cid.0].fs_parent);
        }
        if let Some(target_id) = found {
            let (fingerprint, valid) = {
                let edge = &self.edges[idx];
                let target = &self.nodes[target_id.0];
                let from = &self.nodes[from_id.0];
                let fingerprint = edge_fingerprint(target, from, &edge.spec, edge.accept.as_deref());
                let valid = match self.edge_valid[idx] {
                    Some((cached_target, cached_fp, cached_valid))
                        if cached_target == target_id && cached_fp == fingerprint =>
                    {
                        cached_valid
                    }
                    _ => dep_valid(target, &edge.spec, edge.accept.as_deref(), from),
                };
                (fingerprint, valid)
            };
            self.edge_valid[idx] = Some((target_id, fingerprint, valid));
            self.edges[idx].to = Some(target_id);
            self.edges[idx].error = if valid {
                None
            } else {
                Some(EdgeError::Invalid)
            };
            self.nodes[target_id.0].edges_in.push(EdgeId(idx));
        } else {
            self.edge_valid[idx] = None;
            self.edges[idx].error = Some(EdgeError::Missing);
        }
    }

    /// Incremental equivalent of `resolve_all_edges` after adding/replacing
    /// `child_id` as child `name` of `target_id`: only edges that can see the
    /// new child, edges that pointed at a replaced node, and the new node's
    /// own edges need re-resolution. The next loop-top full pass remains a
    /// safety net.
    pub fn resolve_after_placement(&mut self, target_id: NodeId, name: &str, child_id: NodeId) {
        let edge_count = self.edges.len();
        self.edge_valid.resize(edge_count, None);
        let new_edges: Vec<usize> = self.nodes[child_id.0]
            .edges_out
            .values()
            .map(|e| e.0)
            .collect();
        for idx in 0..edge_count {
            if new_edges.contains(&idx) {
                continue;
            }
            let affected = {
                let edge = &self.edges[idx];
                edge.active
                    && ((edge.name == name
                        && is_descendant_or_self(&self.nodes, edge.from, target_id))
                        || edge.to == Some(child_id))
            };
            if affected {
                self.resolve_edge(idx);
            }
        }
        for idx in new_edges {
            self.resolve_edge(idx);
        }
    }

    /// Resolve every edge's `to` pointer and `error` status by walking up the
    /// `parent` chain from `edge.from`.
    pub fn resolve_all_edges(&mut self) {
        for node in &mut self.nodes {
            node.edges_in.clear();
        }
        let edge_count = self.edges.len();
        self.edge_valid.resize(edge_count, None);
        for idx in 0..edge_count {
            if !self.edges[idx].active {
                continue;
            }
            let from_id = self.edges[idx].from;
            if self.nodes[from_id.0].removed {
                self.edges[idx].to = None;
                self.edges[idx].error = None;
                self.edge_valid[idx] = None;
                continue;
            }
            let name = self.edges[idx].name.clone();
            let spec = self.edges[idx].spec.clone();
            let accept = self.edges[idx].accept.clone();
            self.edges[idx].to = None;
            self.edges[idx].error = None;

            let mut cur = Some(from_id);
            let mut found = None;
            while let Some(cid) = cur {
                if let Some(&target_id) = self.nodes[cid.0].children.get(&name) {
                    if !self.nodes[target_id.0].removed {
                        found = Some(target_id);
                        break;
                    }
                }
                cur = self.nodes[cid.0].parent.or(self.nodes[cid.0].fs_parent);
            }

            if let Some(target_id) = found {
                let target = &self.nodes[target_id.0];
                let from = &self.nodes[from_id.0];
                let fingerprint = edge_fingerprint(target, from, &spec, accept.as_deref());
                let valid = match self.edge_valid[idx] {
                    Some((cached_target, cached_fp, cached_valid))
                        if cached_target == target_id && cached_fp == fingerprint =>
                    {
                        cached_valid
                    }
                    _ => {
                        let valid = dep_valid(target, &spec, accept.as_deref(), from);
                        self.edge_valid[idx] = Some((target_id, fingerprint, valid));
                        valid
                    }
                };
                self.edges[idx].to = Some(target_id);
                self.edges[idx].error = if valid {
                    None
                } else {
                    Some(EdgeError::Invalid)
                };
                self.nodes[target_id.0].edges_in.push(EdgeId(idx));
            } else {
                self.edge_valid[idx] = None;
                self.edges[idx].to = None;
                self.edges[idx].error = Some(EdgeError::Missing);
            }
        }
    }

    /// All active (non-removed) nodes keyed by `location`.
    pub fn by_location(&self) -> BTreeMap<String, NodeId> {
        let mut out = BTreeMap::new();
        for node in &self.nodes {
            if !node.removed {
                out.insert(node.location.clone(), node.id);
            }
        }
        out
    }

    /// Build an Arborist-style inventory snapshot of all active nodes.
    pub fn inventory(&self) -> Inventory {
        Inventory::from_nodes(self.nodes.iter())
    }

    /// Find the root-level or ancestor node for `location` if present.
    pub fn find_by_location(&self, location: &str) -> Option<NodeId> {
        self.nodes
            .iter()
            .find(|n| !n.removed && n.location == location)
            .map(|n| n.id)
    }

    pub fn root_path(&self) -> &PathBuf {
        &self.nodes[self.root.0].path
    }
}

fn is_descendant_or_self(nodes: &[NodeData], mut node: NodeId, ancestor: NodeId) -> bool {
    loop {
        if node == ancestor {
            return true;
        }
        match nodes[node.0].parent.or(nodes[node.0].fs_parent) {
            Some(parent) => node = parent,
            None => return false,
        }
    }
}

/// Fingerprint of the inputs to `dep_valid` for one resolved edge. When this
/// does not change, the cached validity result is reused instead of parsing
/// the spec and semver range again.
fn edge_fingerprint(
    target: &NodeData,
    requester: &NodeData,
    spec: &str,
    accept: Option<&str>,
) -> u64 {
    fn feed(hash: &mut u64, bytes: &[u8]) {
        for &byte in bytes {
            *hash ^= byte as u64;
            *hash = hash.wrapping_mul(0x100000001b3);
        }
        *hash ^= 0xff;
        *hash = hash.wrapping_mul(0x100000001b3);
    }
    let mut hash = 0xcbf29ce484222325u64;
    feed(&mut hash, &[target.removed as u8, target.is_link as u8]);
    feed(&mut hash, target.name.as_bytes());
    feed(&mut hash, target.pkg_name.as_bytes());
    feed(&mut hash, target.version().unwrap_or("").as_bytes());
    feed(&mut hash, target.resolved.as_deref().unwrap_or("").as_bytes());
    feed(&mut hash, target.integrity.as_deref().unwrap_or("").as_bytes());
    feed(&mut hash, target.realpath.to_string_lossy().as_bytes());
    feed(&mut hash, requester.path.to_string_lossy().as_bytes());
    feed(&mut hash, spec.as_bytes());
    feed(&mut hash, accept.unwrap_or("").as_bytes());
    feed(&mut hash, &[accept.is_some() as u8]);
    hash
}
