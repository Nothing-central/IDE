//! Port of `@npmcli/arborist/lib/edge.js` (core edge model).

use crate::node::NodeId;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct EdgeId(pub usize);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EdgeType {
    Prod,
    Dev,
    Optional,
    Peer,
    PeerOptional,
    Workspace,
}

impl EdgeType {
    pub fn is_optional(self) -> bool {
        matches!(self, EdgeType::Optional | EdgeType::PeerOptional)
    }

    pub fn is_dev(self) -> bool {
        matches!(self, EdgeType::Dev)
    }

    pub fn is_peer(self) -> bool {
        matches!(self, EdgeType::Peer | EdgeType::PeerOptional)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EdgeError {
    Missing,
    Invalid,
    PeerLocal,
}

#[derive(Debug, Clone)]
pub struct EdgeData {
    pub id: EdgeId,
    pub from: NodeId,
    pub name: String,
    pub spec: String,
    pub edge_type: EdgeType,
    pub to: Option<NodeId>,
    pub error: Option<EdgeError>,
    pub accept: Option<String>,
    /// False after the edge is replaced or detached from its source node.
    pub active: bool,
}

impl EdgeData {
    pub fn new(
        id: EdgeId,
        from: NodeId,
        name: String,
        spec: String,
        edge_type: EdgeType,
        accept: Option<String>,
    ) -> Self {
        Self {
            id,
            from,
            name,
            spec,
            edge_type,
            to: None,
            error: None,
            accept,
            active: true,
        }
    }
}
