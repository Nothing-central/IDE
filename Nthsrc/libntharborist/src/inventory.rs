//! Port of `@npmcli/arborist/lib/inventory.js`.
//!
//! FLAG: the indexes retain JSON values as keys. JavaScript's `undefined` key
//! is represented by JSON `null`, and the npm debug-only external-root check
//! is not modeled.

use crate::node::{NodeData, NodeId};
use serde_json::{Map, Value};
use std::collections::{BTreeMap, BTreeSet};

const INDEXES: [&str; 5] = ["name", "license", "funding", "realpath", "packageName"];

/// Location keyed node inventory with Arborist's secondary indexes.
#[derive(Debug, Clone, Default)]
pub struct Inventory {
    by_location: BTreeMap<String, NodeId>,
    indexes: BTreeMap<String, BTreeMap<String, BTreeSet<NodeId>>>,
    node_values: BTreeMap<NodeId, (String, BTreeMap<String, String>)>,
}

impl Inventory {
    pub fn new() -> Self {
        let indexes = INDEXES
            .into_iter()
            .map(|key| (key.to_string(), BTreeMap::new()))
            .collect();
        Self {
            by_location: BTreeMap::new(),
            indexes,
            node_values: BTreeMap::new(),
        }
    }

    pub fn from_nodes<'a>(nodes: impl IntoIterator<Item = &'a NodeData>) -> Self {
        let mut inventory = Self::new();
        for node in nodes {
            if !node.removed {
                inventory.add(node);
            }
        }
        inventory
    }

    pub fn primary_key(&self) -> &'static str {
        "location"
    }

    pub fn index_names(&self) -> &'static [&'static str] {
        &INDEXES
    }

    pub fn len(&self) -> usize {
        self.by_location.len()
    }

    pub fn is_empty(&self) -> bool {
        self.by_location.is_empty()
    }

    pub fn get(&self, location: &str) -> Option<NodeId> {
        self.by_location.get(location).copied()
    }

    pub fn values(&self) -> impl Iterator<Item = NodeId> + '_ {
        self.by_location.values().copied()
    }

    pub fn has(&self, node: &NodeData) -> bool {
        self.get(&node.location) == Some(node.id)
    }

    /// Add a node, replacing any node already stored at its location.
    pub fn add(&mut self, node: &NodeData) {
        if let Some(old_id) = self.by_location.get(&node.location).copied() {
            self.remove_id(old_id);
        }
        if self.node_values.contains_key(&node.id) {
            self.remove_id(node.id);
        }

        let values: BTreeMap<_, _> = index_values(node)
            .into_iter()
            .map(|(key, value)| (key, encode_value(&value)))
            .collect();
        for (key, value) in &values {
            self.indexes
                .entry(key.clone())
                .or_default()
                .entry(value.clone())
                .or_default()
                .insert(node.id);
        }
        self.by_location.insert(node.location.clone(), node.id);
        self.node_values
            .insert(node.id, (node.location.clone(), values));
    }

    /// Remove this node only if this exact node is still stored at its location.
    pub fn delete(&mut self, node: &NodeData) -> bool {
        if self.get(&node.location) != Some(node.id) {
            return false;
        }
        self.remove_id(node.id)
    }

    /// Return all values indexed by `key`, in sorted order.
    pub fn query_keys(&self, key: &str) -> Option<Vec<Value>> {
        self.indexes.get(key).map(|index| {
            index
                .keys()
                .filter_map(|value| serde_json::from_str(value).ok())
                .collect()
        })
    }

    /// Return nodes matching an index value. `None` addresses the missing-value
    /// bucket, corresponding to JavaScript's `undefined` index key.
    pub fn query(&self, key: &str, value: Option<&Value>) -> Option<Vec<NodeId>> {
        self.indexes.get(key).map(|index| {
            index
                .get(&encode_value(value.unwrap_or(&Value::Null)))
                .map(|nodes| nodes.iter().copied().collect())
                .unwrap_or_default()
        })
    }

    fn remove_id(&mut self, id: NodeId) -> bool {
        let Some((location, values)) = self.node_values.remove(&id) else {
            return false;
        };
        if self.by_location.get(&location) == Some(&id) {
            self.by_location.remove(&location);
        }
        for (key, value) in values {
            let Some(index) = self.indexes.get_mut(&key) else {
                continue;
            };
            if let Some(nodes) = index.get_mut(&value) {
                nodes.remove(&id);
                if nodes.is_empty() {
                    index.remove(&value);
                }
            }
        }
        true
    }
}

fn index_values(node: &NodeData) -> BTreeMap<String, Value> {
    let mut values = BTreeMap::new();
    values.insert("name".into(), Value::String(node.name.clone()));
    values.insert(
        "realpath".into(),
        Value::String(node.realpath.to_string_lossy().into_owned()),
    );
    values.insert("packageName".into(), Value::String(node.pkg_name.clone()));
    values.insert(
        "license".into(),
        package_index_value(&node.package, "license"),
    );
    values.insert(
        "funding".into(),
        package_index_value(&node.package, "funding"),
    );
    values
}

fn encode_value(value: &Value) -> String {
    serde_json::to_string(value).unwrap_or_else(|_| "null".into())
}

fn package_index_value(package: &Map<String, Value>, key: &str) -> Value {
    let value = match key {
        "license" => package
            .get("license")
            .filter(|value| truthy(value))
            .or_else(|| package.get("licence").filter(|value| truthy(value)))
            .or_else(|| {
                package
                    .get("licenses")
                    .and_then(Value::as_array)
                    .and_then(|a| a.first())
            })
            .or_else(|| {
                package
                    .get("licences")
                    .and_then(Value::as_array)
                    .and_then(|a| a.first())
            }),
        "funding" => package.get("funding"),
        _ => None,
    };

    match value {
        Some(Value::Object(object)) => object
            .get(if key == "license" { "type" } else { "url" })
            .cloned()
            .unwrap_or(Value::Null),
        Some(value) if value.is_array() && key == "funding" => Value::Null,
        Some(value) => value.clone(),
        None => Value::Null,
    }
}

fn truthy(value: &Value) -> bool {
    match value {
        Value::Null => false,
        Value::Bool(value) => *value,
        Value::Number(value) => value.as_f64().is_some_and(|number| number != 0.0),
        Value::String(value) => !value.is_empty(),
        Value::Array(_) | Value::Object(_) => true,
    }
}
