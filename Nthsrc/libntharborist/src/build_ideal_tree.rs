//! Port of `@npmcli/arborist/lib/arborist/build-ideal-tree.js` (first pass).
//!
//! FLAG: this pass starts from the virtual tree (or actual tree when no
//! lockfile exists), applies `add` and `rm` requests to the root manifest,
//! fetches manifests for unresolved edges, and uses a simplified ancestry
//! placement algorithm. Recursive peer-set conflict resolution, `update`
//! requests, workspaces, engine/platform policy, optional failure pruning,
//! and lockfile mutation are not yet implemented.

use crate::calc_dep_flags::calc_dep_flags;
use crate::load_actual::{load_actual, LoadActualError};
use crate::load_virtual::{load_virtual, LoadVirtualError};
use crate::place_dep::place_dep;
use crate::reset_dep_flags::reset_dep_flags;
use crate::edge::EdgeId;
use crate::node::NodeId;
use crate::tree::Tree;
use futures_util::stream::{self, StreamExt};
use libnthinstallchecks::{check_platform, PlatformEnv};
use libnthpacote::fetcher::Opts as PacoteOpts;
use libnthpacote::manifest;
use libnthnpkgarg::{npa, SpecType};
use serde_json::{Map, Value};
use std::collections::{HashMap, HashSet};
use std::fmt;
use std::path::Path;
use std::sync::Arc;

#[derive(Debug)]
pub enum BuildIdealTreeError {
    Load(String),
    Fetch(String),
    Unmet { name: String, spec: String },
    Platform(String),
    IterationLimit,
}

impl fmt::Display for BuildIdealTreeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Load(message) | Self::Fetch(message) => f.write_str(message),
            Self::Unmet { name, spec } => write!(f, "unable to resolve {name}@{spec}"),
            Self::Platform(message) => f.write_str(message),
            Self::IterationLimit => f.write_str("dependency planning exceeded its iteration limit"),
        }
    }
}

impl std::error::Error for BuildIdealTreeError {}

/// Which `package.json` dependency section an `add` request saves to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SaveType {
    /// Infer from whichever section already lists the package, falling back to `dependencies`.
    #[default]
    Infer,
    Prod,
    Dev,
    Optional,
    Peer,
    PeerOptional,
}

/// Options for `buildIdealTree`.
#[derive(Debug, Clone, Default)]
pub struct IdealTreeOptions {
    /// `options.add` — raw package specs to add to the root manifest.
    pub add: Vec<String>,
    /// `options.rm` — package names to remove from the root manifest.
    pub rm: Vec<String>,
    /// `options.saveType` — target dependency section for `add` requests.
    pub save_type: SaveType,
}

/// Build a first-pass ideal tree by filling unresolved dependency edges.
pub async fn build_ideal_tree(
    path: impl AsRef<Path>,
    pacote_options: PacoteOpts,
) -> Result<Tree, BuildIdealTreeError> {
    build_ideal_tree_with_options(path, pacote_options, &IdealTreeOptions::default()).await
}

/// `buildIdealTree(options)` with add/rm requests.
pub async fn build_ideal_tree_with_options(
    path: impl AsRef<Path>,
    pacote_options: PacoteOpts,
    options: &IdealTreeOptions,
) -> Result<Tree, BuildIdealTreeError> {
    let path = path.as_ref();
    let mut pacote_options = pacote_options;
    if pacote_options.packument_cache.is_none() {
        pacote_options.packument_cache = Some(Arc::new(std::sync::Mutex::new(
            std::collections::HashMap::new(),
        )));
    }
    let mut tree = match load_virtual(path).await {
        Ok(tree) => tree,
        Err(LoadVirtualError::NoLockfile) => load_actual(path)
            .await
            .map_err(|error: LoadActualError| BuildIdealTreeError::Load(error.to_string()))?,
        Err(error) => return Err(BuildIdealTreeError::Load(error.to_string())),
    };

    // `#add()`: resolve each user spec, then record it in the root manifest.
    for raw in &options.add {
        add_request(&mut tree, raw, &pacote_options, options.save_type).await?;
    }

    // `#rm()`: drop each name from every dependency type.
    for raw in &options.rm {
        rm_request(&mut tree, raw);
    }

    let mut attempted = HashSet::new();
    let mut iterations = 0usize;
    loop {
        tree.resolve_all_edges();
        let pending: Vec<_> = tree
            .edges
            .iter()
            .filter(|edge| {
                edge.active
                    && edge.error.is_some()
                    && !tree.node(edge.from).removed
                    // Arborist does not fetch an absent optional peer unless
                    // an explicit user request asks for it (not modeled here).
                    && !(edge.edge_type == crate::edge::EdgeType::PeerOptional
                        && edge.to.is_none())
                    && !attempted.contains(&(edge.from, edge.name.clone(), edge.spec.clone()))
            })
            .cloned()
            .collect();
        if pending.is_empty() {
            break;
        }
        iterations += pending.len();
        if iterations > 10_000 {
            return Err(BuildIdealTreeError::IterationLimit);
        }
        for edge in &pending {
            attempted.insert((edge.from, edge.name.clone(), edge.spec.clone()));
        }

        // Fetch all manifests in this wave concurrently, like npm's pacote
        // worker pool (concurrency 15). Placement stays sequential.
        let mut jobs = Vec::with_capacity(pending.len());
        for edge in &pending {
            let edge_id = edge.id;
            let raw_spec = manifest_spec(&edge.name, &edge.spec);
            let mut fetch_options = pacote_options.clone();
            fetch_options.where_ = Some(tree.node(edge.from).path.clone());
            jobs.push(async move {
                let result = manifest(&raw_spec, fetch_options)
                    .await
                    .map(normalize_manifest)
                    .map_err(|error| error.to_string());
                (edge_id, result)
            });
        }
        let results: Vec<(EdgeId, Result<Map<String, Value>, String>)> =
            stream::iter(jobs).buffer_unordered(15).collect().await;
        let mut results: HashMap<_, _> = results.into_iter().collect();

        for edge in pending {
            let Some(result) = results.remove(&edge.id) else {
                continue;
            };
            // The edge may have been satisfied by an earlier placement in this
            // same wave, or its requester may have been removed.
            let current_edge = tree.edge(edge.id).clone();
            if !current_edge.active
                || current_edge.error.is_none()
                || tree.node(current_edge.from).removed
            {
                continue;
            }
            let package = match result {
                Ok(package) => package,
                Err(_error) if edge.edge_type.is_optional() => continue,
                Err(error) => return Err(BuildIdealTreeError::Fetch(error)),
            };
            let (resolved, integrity) = package_meta(&package);
            place_dep(&mut tree, edge.id, package, resolved, integrity, false, false)
                .map_err(|_| BuildIdealTreeError::Unmet {
                    name: edge.name.clone(),
                    spec: edge.spec.clone(),
                })?;
        }
    }

    tree.resolve_all_edges();
    for edge in &tree.edges {
        if edge.active && edge.error.is_some() && !edge.edge_type.is_optional() {
            return Err(BuildIdealTreeError::Unmet {
                name: edge.name.clone(),
                spec: edge.spec.clone(),
            });
        }
    }

    reset_dep_flags(&mut tree);
    calc_dep_flags(&mut tree, true);
    // Arborist prunes extraneous nodes by default after fixing flags.
    let extraneous: Vec<_> = tree
        .nodes
        .iter()
        .filter(|node| node.id != tree.root && !node.removed && node.extraneous)
        .map(|node| node.id)
        .collect();
    for node_id in extraneous {
        tree.remove_node(node_id);
    }
    tree.resolve_all_edges();
    check_platforms(&mut tree)?;
    Ok(tree)
}

/// `#checkEngineAndPlatform()` platform half: non-optional mismatches fail
/// with `EBADPLATFORM`; optional mismatches stay in the tree as inert nodes,
/// so they appear in the lockfile but are not installed.
fn check_platforms(tree: &mut Tree) -> Result<(), BuildIdealTreeError> {
    let environment = PlatformEnv::default();
    let ids: Vec<_> = tree
        .nodes
        .iter()
        .filter(|node| !node.removed && node.id != tree.root && !node.inert)
        .map(|node| node.id)
        .collect();
    for id in ids {
        if tree.node(id).removed || tree.node(id).inert {
            continue;
        }
        let node = tree.node(id);
        let package = node.package.clone();
        let optional = node.optional;
        let package_id = node.package_id();
        if let Err(error) = check_platform(&package, false, &environment) {
            if optional {
                mark_inert(tree, id);
            } else {
                return Err(BuildIdealTreeError::Platform(format!(
                    "{}: Unsupported platform for {}: wanted {} current {}",
                    error.code,
                    package_id,
                    error
                        .required
                        .as_ref()
                        .map(|value| value.to_string())
                        .unwrap_or_default(),
                    error
                        .current
                        .as_ref()
                        .map(|value| value.to_string())
                        .unwrap_or_default(),
                )));
            }
        }
    }
    Ok(())
}

fn mark_inert(tree: &mut Tree, id: NodeId) {
    if tree.node(id).inert {
        return;
    }
    tree.node_mut(id).inert = true;
    let children: Vec<_> = tree.node(id).children.values().copied().collect();
    for child in children {
        mark_inert(tree, child);
    }
}

/// `#add()` — resolve one user spec and add it to the root manifest.
async fn add_request(
    tree: &mut Tree,
    raw: &str,
    pacote_options: &PacoteOpts,
    save_type: SaveType,
) -> Result<(), BuildIdealTreeError> {
    let root = tree.root;
    let root_path = tree.node(root).path.clone();
    let parsed = npa(raw, Some(&root_path))
        .map_err(|error| BuildIdealTreeError::Load(error.message))?;
    // Alias specs install the sub spec under the alias name.
    let (alias_name, spec) = match parsed.type_ {
        Some(SpecType::Alias) => match parsed.sub_spec {
            Some(sub) => (parsed.name.clone(), *sub),
            None => (parsed.name.clone(), parsed.clone()),
        },
        _ => (parsed.name.clone(), parsed.clone()),
    };

    let mut name = alias_name.or_else(|| spec.name.clone());
    let mut fetch_options = pacote_options.clone();
    fetch_options.where_ = Some(root_path.clone());
    if name.is_none() {
        let package = manifest(raw, fetch_options.clone())
            .await
            .map_err(|error| BuildIdealTreeError::Fetch(error.to_string()))?;
        if name.is_none() {
            name = package
                .get("name")
                .and_then(Value::as_str)
                .map(str::to_owned);
        }
    }
    let Some(name) = name else {
        return Err(BuildIdealTreeError::Load(format!(
            "could not determine a package name for {raw}"
        )));
    };

    // Local directories and tarballs are saved as `file:` paths relative to
    // the tree, like `#add()` does before recording the dependency.
    let dep_spec = match spec.type_ {
        Some(SpecType::Directory) | Some(SpecType::File) => {
            let fetch = spec.fetch_spec.clone().unwrap_or_else(|| raw.to_string());
            format!(
                "file:{}",
                relative_spec_path(&root_path, Path::new(&fetch))
            )
        }
        _ => match spec.raw_spec.as_deref() {
            Some(raw_spec) if !raw_spec.is_empty() => raw_spec.to_string(),
            _ => spec
                .fetch_spec
                .clone()
                .filter(|spec| !spec.is_empty())
                .unwrap_or_else(|| "latest".to_string()),
        },
    };
    add_dep_to_pkg(&mut tree.node_mut(root).package, &name, &dep_spec, save_type);
    tree.rebuild_edges_for(root);
    tree.resolve_all_edges();

    let Some(edge_id) = tree.node(root).edges_out.get(&name).copied() else {
        return Err(BuildIdealTreeError::Load(format!(
            "could not build an edge for {name}"
        )));
    };
    let edge = tree.edge(edge_id).clone();
    let package = match manifest(&manifest_spec(&name, &edge.spec), fetch_options).await {
        Ok(package) => package,
        Err(_error) if edge.edge_type.is_optional() => return Ok(()),
        Err(error) => return Err(BuildIdealTreeError::Fetch(error.to_string())),
    };
    let package = normalize_manifest(package);
    let (resolved, integrity) = package_meta(&package);
    place_dep(tree, edge_id, package, resolved, integrity, false, true).map_err(|_| {
        BuildIdealTreeError::Unmet {
            name: name.clone(),
            spec: edge.spec.clone(),
        }
    })?;
    Ok(())
}

/// `#rm()` / `add-rm-pkg-deps.rm()` — remove a dependency from the root
/// manifest. The name is read from the spec so `rm foo@1.2.3` removes `foo`.
fn rm_request(tree: &mut Tree, raw: &str) {
    let root = tree.root;
    let root_path = tree.node(root).path.clone();
    let name = npa(raw, Some(&root_path))
        .ok()
        .and_then(|parsed| parsed.name)
        .unwrap_or_else(|| raw.to_string());
    for key in [
        "dependencies",
        "devDependencies",
        "optionalDependencies",
        "peerDependencies",
    ] {
        remove_sub_key(&mut tree.node_mut(root).package, key, &name);
    }
    tree.rebuild_edges_for(root);
    tree.resolve_all_edges();
}

/// `add-rm-pkg-deps.add()` — infer or apply the save type and record the dependency.
fn add_dep_to_pkg(pkg: &mut Map<String, Value>, name: &str, spec: &str, save_type: SaveType) {
    let has = |pkg: &Map<String, Value>, key: &str| {
        pkg.get(key)
            .and_then(Value::as_object)
            .is_some_and(|deps| deps.contains_key(name))
    };
    let section = match save_type {
        SaveType::Infer => {
            if has(pkg, "devDependencies") {
                "devDependencies"
            } else if has(pkg, "optionalDependencies") {
                "optionalDependencies"
            } else if has(pkg, "peerDependencies") {
                "peerDependencies"
            } else {
                "dependencies"
            }
        }
        SaveType::Prod => "dependencies",
        SaveType::Dev => "devDependencies",
        SaveType::Optional => "optionalDependencies",
        SaveType::Peer | SaveType::PeerOptional => "peerDependencies",
    };
    match section {
        "dependencies" => {
            remove_sub_key(pkg, "devDependencies", name);
            remove_sub_key(pkg, "peerDependencies", name);
            if save_type == SaveType::Prod {
                remove_sub_key(pkg, "optionalDependencies", name);
            }
        }
        "devDependencies" => remove_sub_key(pkg, "dependencies", name),
        "optionalDependencies" => remove_sub_key(pkg, "peerDependencies", name),
        _ => {
            remove_sub_key(pkg, "dependencies", name);
            remove_sub_key(pkg, "optionalDependencies", name);
        }
    }
    let entry = pkg
        .entry(section.to_string())
        .or_insert_with(|| Value::Object(Map::new()));
    if let Some(deps) = entry.as_object_mut() {
        deps.insert(name.to_string(), Value::String(spec.to_string()));
    }
    if matches!(save_type, SaveType::Peer | SaveType::PeerOptional) {
        if save_type == SaveType::Peer {
            if let Some(meta_entry) = pkg
                .get_mut("peerDependenciesMeta")
                .and_then(Value::as_object_mut)
                .and_then(|meta| meta.get_mut(name))
                .and_then(Value::as_object_mut)
            {
                if meta_entry.get("optional").and_then(Value::as_bool) == Some(true) {
                    meta_entry.insert("optional".to_string(), Value::Bool(false));
                }
            }
        } else {
            let meta = pkg
                .entry("peerDependenciesMeta".to_string())
                .or_insert_with(|| Value::Object(Map::new()));
            if let Some(meta_obj) = meta.as_object_mut() {
                let entry = meta_obj
                    .entry(name.to_string())
                    .or_insert_with(|| Value::Object(Map::new()));
                if let Some(entry_obj) = entry.as_object_mut() {
                    entry_obj.insert("optional".to_string(), Value::Bool(true));
                }
            }
        }
        // Peer deps often coexist as devDeps; npm updates the devDep spec
        // only when it already exists, never creating a new devDep entry.
        if let Some(dev) = pkg
            .get_mut("devDependencies")
            .and_then(Value::as_object_mut)
        {
            if dev.contains_key(name) {
                dev.insert(name.to_string(), Value::String(spec.to_string()));
            }
        }
    }
}

fn remove_sub_key(pkg: &mut Map<String, Value>, key: &str, name: &str) {
    let empty = if let Some(deps) = pkg.get_mut(key).and_then(Value::as_object_mut) {
        deps.remove(name);
        deps.is_empty()
    } else {
        false
    };
    if empty {
        pkg.remove(key);
    }
    if key == "peerDependencies" {
        let peers_empty = if let Some(meta) = pkg
            .get_mut("peerDependenciesMeta")
            .and_then(Value::as_object_mut)
        {
            meta.remove(name);
            meta.is_empty()
        } else {
            false
        };
        if peers_empty {
            pkg.remove("peerDependenciesMeta");
        }
    }
}

/// The spec to fetch a manifest for. File, directory, git and alias specs
/// already carry everything pacote needs; ranges and tags need the name.
fn manifest_spec(name: &str, spec: &str) -> String {
    if spec.contains(':') || spec.contains('/') || spec.starts_with('.') {
        spec.to_string()
    } else {
        format!("{name}@{spec}")
    }
}

/// The `resolved`/`integrity` a node takes from a manifest.
///
/// Registry manifests carry `dist`. A local tarball has none, so pacote's
/// `_resolved`/`_integrity` are used; shrinkwrap shortens the path when it
/// writes the lockfile.
fn package_meta(package: &Map<String, Value>) -> (Option<String>, Option<String>) {
    let dist = package.get("dist").and_then(Value::as_object);
    let resolved = dist
        .and_then(|dist| dist.get("tarball"))
        .and_then(Value::as_str)
        .map(str::to_owned)
        .or_else(|| {
            package
                .get("_resolved")
                .and_then(Value::as_str)
                .map(str::to_owned)
        });
    let integrity = dist
        .and_then(|dist| dist.get("integrity"))
        .and_then(Value::as_str)
        .map(str::to_owned)
        .or_else(|| {
            package
                .get("_integrity")
                .and_then(Value::as_str)
                .map(str::to_owned)
        });

    (resolved, integrity)
}

/// A `/`-separated path from `from` to `to`, for `file:` dependency specs.
fn relative_spec_path(from: &Path, to: &Path) -> String {
    let from: Vec<_> = from.components().collect();
    let to: Vec<_> = to.components().collect();
    let common = from.iter().zip(&to).take_while(|(a, b)| a == b).count();
    let mut parts: Vec<String> = Vec::new();
    for _ in &from[common..] {
        parts.push("..".to_string());
    }
    for component in &to[common..] {
        parts.push(component.as_os_str().to_string_lossy().into_owned());
    }
    if parts.is_empty() {
        ".".to_string()
    } else {
        parts.join("/")
    }
}

fn normalize_manifest(mut manifest: Map<String, Value>) -> Map<String, Value> {
    // Registry manifests expose dist metadata to pacote. Keep the selected
    // resolution on the node's npm-compatible internal keys as well.
    let resolved = manifest
        .get("dist")
        .and_then(Value::as_object)
        .and_then(|dist| dist.get("tarball"))
        .and_then(Value::as_str)
        .map(str::to_owned);
    let integrity = manifest
        .get("dist")
        .and_then(Value::as_object)
        .and_then(|dist| dist.get("integrity"))
        .and_then(Value::as_str)
        .map(str::to_owned);
    if let Some(resolved) = resolved {
        manifest.insert("_resolved".into(), Value::String(resolved));
    }
    if let Some(integrity) = integrity {
        manifest.insert("_integrity".into(), Value::String(integrity));
    }
    manifest
}
