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
use crate::load_virtual::{
    load_virtual, load_virtual_from_bytes_ordered, LoadVirtualError,
};
use crate::place_dep::place_dep;
use crate::reset_dep_flags::reset_dep_flags;
use crate::edge::EdgeId;
use crate::node::NodeId;
use crate::tree::Tree;
use futures_util::stream::{self, StreamExt};
use libnthinstallchecks::{check_engine, check_platform, PlatformEnv};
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
    Engine(String),
    IterationLimit,
}

impl fmt::Display for BuildIdealTreeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Load(message) | Self::Fetch(message) => f.write_str(message),
            Self::Unmet { name, spec } => write!(f, "unable to resolve {name}@{spec}"),
            Self::Platform(message) | Self::Engine(message) => f.write_str(message),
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
    if pacote_options.packument_flights.is_none() {
        pacote_options.packument_flights = Some(Arc::new(std::sync::Mutex::new(
            std::collections::HashMap::new(),
        )));
    }
    if pacote_options.manifest_mem_cache.is_none() {
        pacote_options.manifest_mem_cache = Some(Arc::new(std::sync::Mutex::new(
            std::collections::HashMap::new(),
        )));
    }
    // `NTH_META_CONCURRENCY` overrides metadata concurrency for both the
    // resolve wave and speculative manifest warm-ups (determinism tests use
    // 1; the default stays 15 / 32).
    let meta_override = std::env::var("NTH_META_CONCURRENCY")
        .ok()
        .and_then(|value| value.parse::<usize>().ok())
        .filter(|value| *value >= 1);
    let meta_concurrency = meta_override.unwrap_or(15);
    if pacote_options.warm_limit.is_none() {
        pacote_options.warm_limit = Some(Arc::new(tokio::sync::Semaphore::new(
            meta_override.unwrap_or(32),
        )));
    }
    let mut used_ideal_cache = false;
    let mut had_lockfile = true;
    let mut tree = match load_virtual(path).await {
        Ok(tree) => tree,
        Err(LoadVirtualError::NoLockfile) => {
            had_lockfile = false;
            let cached = load_cached_ideal(path, &pacote_options, options);
            match cached {
                Some(bytes) => {
                    used_ideal_cache = true;
                    match load_virtual_from_bytes_ordered(path, &bytes).await {
                        Ok(tree) => tree,
                        Err(_) => {
                            used_ideal_cache = false;
                            load_actual(path).await.map_err(|error: LoadActualError| {
                                BuildIdealTreeError::Load(error.to_string())
                            })?
                        }
                    }
                }
                None => load_actual(path)
                    .await
                    .map_err(|error: LoadActualError| {
                        BuildIdealTreeError::Load(error.to_string())
                    })?,
            }
        }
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
        libnthpacote::timing::trace(format_args!("wave_start pending={}", pending.len()));
        let wave_started = std::time::Instant::now();
        let mut jobs = Vec::with_capacity(pending.len());
        for edge in &pending {
            let edge_id = edge.id;
            let raw_spec = manifest_spec(&edge.name, &edge.spec);
            let mut fetch_options = pacote_options.clone();
            fetch_options.where_ = Some(tree.node(edge.from).path.clone());
            jobs.push(async move {
                let result = manifest(&raw_spec, fetch_options.clone())
                    .await
                    .map(normalize_manifest)
                    .map_err(|error| error.to_string());
                if let Ok(package) = &result {
                    warm_dependencies(package, &fetch_options);
                }
                (edge_id, result)
            });
        }
        let results: Vec<(EdgeId, Result<Map<String, Value>, String>)> =
            stream::iter(jobs)
                .buffer_unordered(meta_concurrency)
                .collect()
                .await;
        libnthpacote::timing::trace(format_args!(
            "wave_fetched ms={}",
            wave_started.elapsed().as_millis()
        ));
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
            let placement =
                place_dep(&mut tree, edge.id, package, resolved, integrity, false, false)
                    .map_err(|_| BuildIdealTreeError::Unmet {
                        name: edge.name.clone(),
                        spec: edge.spec.clone(),
                    })?;
            let node_id = match placement {
                crate::place_dep::PlacementResult::Placed(id)
                | crate::place_dep::PlacementResult::Replaced(id)
                | crate::place_dep::PlacementResult::Kept(id) => id,
            };
            schedule_prefetch(&tree, node_id, &pacote_options);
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
    check_engine_and_platforms(&mut tree, &pacote_options)?;
    // The ideal-tree cache is only read when no lockfile exists. A run that
    // loaded a lockfile never consumes a tree cache, so do not spend time
    // serializing and writing one.
    if !used_ideal_cache && !had_lockfile {
        save_cached_ideal(path, &pacote_options, options, &tree);
    }
    Ok(tree)
}

/// How long a resolved ideal tree may be reused when the project has no
/// lockfile. Within this window a fresh resolution could only differ if the
/// registry published new versions; npm's own cache also serves stale
/// metadata. After the window the tree is resolved again normally.
const IDEAL_CACHE_TTL_SECS: u64 = 300;
const IDEAL_CACHE_DIR: &str = "_nth_ideal";

fn spec_is_registry_like(spec: &str) -> bool {
    !(spec.starts_with("file:")
        || spec.starts_with('.')
        || spec.starts_with('/')
        || spec.contains("://")
        || spec.starts_with("git+")
        || spec.starts_with("github:")
        || spec.starts_with("gitlab:")
        || spec.starts_with("bitbucket:"))
}

fn ideal_cache_key(
    path: &Path,
    opts: &PacoteOpts,
    options: &IdealTreeOptions,
) -> Option<String> {
    let manifest = std::fs::read(path.join("package.json")).unwrap_or_default();
    let Ok(manifest_value) = serde_json::from_slice::<Value>(&manifest) else {
        return None;
    };
    for section in [
        "dependencies",
        "devDependencies",
        "optionalDependencies",
        "peerDependencies",
    ] {
        if let Some(deps) = manifest_value.get(section).and_then(Value::as_object) {
            for spec in deps.values().filter_map(Value::as_str) {
                if !spec_is_registry_like(spec) {
                    return None;
                }
            }
        }
    }
    for raw in &options.add {
        let spec = raw.rsplit_once('@').map(|(_, s)| s).unwrap_or(raw);
        if raw.contains(':') || raw.starts_with('.') || !spec_is_registry_like(spec) {
            return None;
        }
    }
    let mut hash: u64 = 0xcbf29ce484222325;
    fn feed(hash: &mut u64, bytes: &[u8]) {
        for &byte in bytes {
            *hash ^= byte as u64;
            *hash = hash.wrapping_mul(0x100000001b3);
        }
    }
    // Key format version, nth version, platform, Node/npm versions (engine
    // filtering), and every option that can change resolution. Bump the
    // format version when the tree shape changes.
    feed(&mut hash, b"v3\0");
    feed(
        &mut hash,
        opts.nth_version.as_deref().unwrap_or("unknown").as_bytes(),
    );
    feed(&mut hash, b"\0");
    feed(
        &mut hash,
        opts.node_version.as_deref().unwrap_or("").as_bytes(),
    );
    feed(&mut hash, b"\0");
    feed(
        &mut hash,
        opts.npm_version.as_deref().unwrap_or("").as_bytes(),
    );
    feed(&mut hash, b"\0");
    feed(&mut hash, env!("CARGO_PKG_VERSION").as_bytes());
    feed(&mut hash, b"\0");
    feed(&mut hash, std::env::consts::OS.as_bytes());
    feed(&mut hash, b"\0");
    feed(&mut hash, std::env::consts::ARCH.as_bytes());
    feed(&mut hash, b"\0");
    feed(&mut hash, std::env::consts::FAMILY.as_bytes());
    feed(&mut hash, b"\0");
    feed(&mut hash, &[cfg!(target_env = "gnu") as u8]);
    let platform = PlatformEnv::default();
    let os_name = platform.os.unwrap_or_else(libnthinstallchecks::os);
    let cpu_name = platform.cpu.unwrap_or_else(libnthinstallchecks::cpu);
    let libc_name = platform
        .libc
        .or_else(|| libnthinstallchecks::libc(&os_name));
    for value in [Some(os_name), Some(cpu_name), libc_name] {
        feed(&mut hash, value.as_deref().unwrap_or("").as_bytes());
        feed(&mut hash, b"\0");
    }
    feed(
        &mut hash,
        opts.before.as_deref().unwrap_or("").as_bytes(),
    );
    feed(&mut hash, b"\0");
    feed(&mut hash, opts.default_tag.as_bytes());
    feed(&mut hash, b"\0");
    let mut flags = opts.resolution_config.clone();
    flags.sort();
    for (key, value) in &flags {
        feed(&mut hash, key.as_bytes());
        feed(&mut hash, b"=");
        feed(&mut hash, value.as_bytes());
        feed(&mut hash, b"\0");
    }
    feed(&mut hash, &manifest);
    feed(&mut hash, b"\0add\0");
    for raw in &options.add {
        feed(&mut hash, raw.as_bytes());
        feed(&mut hash, b"\0");
    }
    feed(&mut hash, b"\0rm\0");
    for raw in &options.rm {
        feed(&mut hash, raw.as_bytes());
        feed(&mut hash, b"\0");
    }
    let save_type = match options.save_type {
        SaveType::Infer => 0u8,
        SaveType::Prod => 1,
        SaveType::Dev => 2,
        SaveType::Optional => 3,
        SaveType::Peer => 4,
        SaveType::PeerOptional => 5,
    };
    feed(&mut hash, &[save_type]);
    let registry = opts
        .registry
        .as_deref()
        .or(opts.fetch.registry.as_deref())
        .unwrap_or("https://registry.npmjs.org");
    feed(&mut hash, registry.as_bytes());
    Some(format!("{hash:016x}"))
}

fn ideal_cache_path(path: &Path, opts: &PacoteOpts, options: &IdealTreeOptions) -> Option<std::path::PathBuf> {
    let key = ideal_cache_key(path, opts, options)?;
    Some(opts.cache.join(IDEAL_CACHE_DIR).join(format!("{key}.json")))
}

fn ideal_cache_disabled() -> bool {
    std::env::var_os("NTH_NO_TREE_CACHE").is_some_and(|value| value == "1")
}

fn load_cached_ideal(
    path: &Path,
    opts: &PacoteOpts,
    options: &IdealTreeOptions,
) -> Option<Vec<u8>> {
    if ideal_cache_disabled() {
        return None;
    }
    let file = ideal_cache_path(path, opts, options)?;
    let metadata = std::fs::metadata(&file).ok()?;
    let modified = metadata.modified().ok()?;
    let age = std::time::SystemTime::now()
        .duration_since(modified)
        .ok()?;
    if age.as_secs() > IDEAL_CACHE_TTL_SECS {
        return None;
    }
    std::fs::read(&file).ok()
}

fn save_cached_ideal(
    path: &Path,
    opts: &PacoteOpts,
    options: &IdealTreeOptions,
    tree: &Tree,
) {
    if ideal_cache_disabled() {
        return;
    }
    let Some(file) = ideal_cache_path(path, opts, options) else {
        return;
    };
    let Some(parent) = file.parent() else {
        return;
    };
    if std::fs::create_dir_all(parent).is_err() {
        return;
    }
    let lock = crate::shrinkwrap::lockfile_from_tree(tree, 3);
    let Ok(bytes) = serde_json::to_vec(&lock) else {
        return;
    };
    let tmp = parent.join(format!(
        ".tmp-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0)
    ));
    if std::fs::write(&tmp, &bytes).is_ok() {
        if std::fs::rename(&tmp, &file).is_err() {
            let _ = std::fs::remove_file(&tmp);
        }
    } else {
        let _ = std::fs::remove_file(&tmp);
    }
}

/// `#checkEngineAndPlatform()`: non-optional engine mismatches warn by default
/// and fail with `EBADENGINE` under `engine-strict`; optional mismatches stay
/// in the tree as inert nodes, so they appear in the lockfile but are not
/// installed. The same applies to platform mismatches (`EBADPLATFORM`).
fn check_engine_and_platforms(
    tree: &mut Tree,
    opts: &PacoteOpts,
) -> Result<(), BuildIdealTreeError> {
    let environment = PlatformEnv::default();
    let node_version = opts.node_version.as_deref();
    let npm_version = if node_version.is_some() {
        opts.npm_version.as_deref()
    } else {
        None
    };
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
        if node_version.is_some() {
            if let Err(error) = check_engine(
                &package,
                npm_version,
                node_version,
                if optional { false } else { opts.force },
            ) {
                if optional {
                    mark_inert(tree, id);
                    continue;
                }
                let message = format!(
                    "{}: Unsupported engine for {}: wanted {} current {}",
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
                );
                if opts.engine_strict {
                    return Err(BuildIdealTreeError::Engine(message));
                }
                libnthproclog::log::warn(vec!["EBADENGINE".to_string(), message]);
            }
        }
        let platform_force = if optional { false } else { opts.force };
        if let Err(error) = check_platform(&package, platform_force, &environment) {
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
    let package = match manifest(
        &manifest_spec(&name, &edge.spec),
        fetch_options.clone(),
    )
    .await
    {
        Ok(package) => package,
        Err(_error) if edge.edge_type.is_optional() => return Ok(()),
        Err(error) => return Err(BuildIdealTreeError::Fetch(error.to_string())),
    };
    let package = normalize_manifest(package);
    warm_dependencies(&package, &fetch_options);
    let (resolved, integrity) = package_meta(&package);
    let placement = place_dep(tree, edge_id, package, resolved, integrity, false, true)
        .map_err(|_| BuildIdealTreeError::Unmet {
            name: name.clone(),
            spec: edge.spec.clone(),
        })?;
    let node_id = match placement {
        crate::place_dep::PlacementResult::Placed(id)
        | crate::place_dep::PlacementResult::Replaced(id)
        | crate::place_dep::PlacementResult::Kept(id) => id,
    };
    schedule_prefetch(tree, node_id, pacote_options);
    Ok(())
}

/// Start downloading a placed package's tarball right away so downloads
/// overlap the rest of resolution.
fn schedule_prefetch(tree: &Tree, node_id: NodeId, opts: &PacoteOpts) {
    let Some(prefetcher) = &opts.prefetcher else {
        return;
    };
    let node = tree.node(node_id);
    if node.is_link || node.inert || node.removed {
        return;
    }
    // Platform-mismatched optional packages become inert after resolution and
    // are not installed, so do not start downloading them.
    if check_platform(&node.package, false, &PlatformEnv::default()).is_err() {
        return;
    }
    let Some(resolved) = node.resolved.as_deref() else {
        return;
    };
    if !(resolved.starts_with("https://") || resolved.starts_with("http://")) {
        return;
    }
    let Some(integrity) = node.integrity.as_deref() else {
        return;
    };
    let Some(version) = node.version() else {
        return;
    };
    let spec = format!("{}@{version}", node.pkg_name);
    prefetcher.schedule(
        opts,
        spec,
        resolved.to_string(),
        integrity.to_string(),
    );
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

/// Warm selected manifests for a package's runtime dependencies so the next
/// resolve wave does not pay their network latency. Placement order and the
/// resulting tree do not change; this only fills the shared caches.
fn warm_dependencies(package: &Map<String, Value>, opts: &PacoteOpts) {
    if opts.warm_limit.is_none() {
        return;
    }
    let optional_peers = package
        .get("peerDependenciesMeta")
        .and_then(Value::as_object);
    for section in ["dependencies", "optionalDependencies", "peerDependencies"] {
        let Some(deps) = package.get(section).and_then(Value::as_object) else {
            continue;
        };
        for (name, spec) in deps {
            let Some(spec) = spec.as_str() else {
                continue;
            };
            if section == "peerDependencies"
                && optional_peers
                    .and_then(|meta| meta.get(name))
                    .and_then(|meta| meta.get("optional"))
                    .and_then(Value::as_bool)
                    == Some(true)
            {
                continue;
            }
            if spec.starts_with("file:")
                || spec.starts_with('.')
                || spec.starts_with('/')
                || spec.contains("://")
                || spec.starts_with("git+")
                || spec.starts_with("github:")
            {
                continue;
            }
            let raw = manifest_spec(name, spec);
            let warm_opts = opts.clone();
            libnthpacote::warm_manifest(raw, warm_opts);
        }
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

#[cfg(test)]
mod tests {
    use super::*;

    fn project(dir: &Path, deps: &str) {
        std::fs::write(
            dir.join("package.json"),
            format!("{{\"name\":\"p\",\"version\":\"1.0.0\",\"dependencies\":{deps}}}"),
        )
        .unwrap();
    }

    fn opts(cache: &Path) -> PacoteOpts {
        let mut opts = PacoteOpts::default();
        opts.cache = cache.to_path_buf();
        opts.nth_version = Some("nth-test".to_string());
        opts
    }

    #[test]
    fn cache_key_changes_with_manifest_registry_flags_version_and_platform() {
        let dir = tempfile::tempdir().unwrap();
        project(dir.path(), r#"{"left-pad":"^1.3.0"}"#);
        let cache = tempfile::tempdir().unwrap();
        let base_opts = opts(cache.path());
        let base = ideal_cache_key(dir.path(), &base_opts, &IdealTreeOptions::default()).unwrap();

        // Changed package.json dependency version.
        project(dir.path(), r#"{"left-pad":"^1.2.0"}"#);
        let changed =
            ideal_cache_key(dir.path(), &base_opts, &IdealTreeOptions::default()).unwrap();
        assert_ne!(base, changed);
        project(dir.path(), r#"{"left-pad":"^1.3.0"}"#);

        // Changed registry.
        let mut registry_opts = opts(cache.path());
        registry_opts.registry = Some("https://example.invalid".to_string());
        assert_ne!(
            base,
            ideal_cache_key(dir.path(), &registry_opts, &IdealTreeOptions::default()).unwrap()
        );

        // Changed resolution-affecting flag.
        let mut flag_opts = opts(cache.path());
        flag_opts.resolution_config = vec![("omit".to_string(), "dev".to_string())];
        assert_ne!(
            base,
            ideal_cache_key(dir.path(), &flag_opts, &IdealTreeOptions::default()).unwrap()
        );
        // Flag order must not change the key.
        let mut reordered = opts(cache.path());
        reordered.resolution_config = vec![
            ("tag".to_string(), "next".to_string()),
            ("omit".to_string(), "dev".to_string()),
        ];
        let mut sorted = opts(cache.path());
        sorted.resolution_config = vec![
            ("omit".to_string(), "dev".to_string()),
            ("tag".to_string(), "next".to_string()),
        ];
        assert_eq!(
            ideal_cache_key(dir.path(), &reordered, &IdealTreeOptions::default()).unwrap(),
            ideal_cache_key(dir.path(), &sorted, &IdealTreeOptions::default()).unwrap()
        );

        // Changed nth version.
        let mut version_opts = opts(cache.path());
        version_opts.nth_version = Some("nth-other".to_string());
        assert_ne!(
            base,
            ideal_cache_key(dir.path(), &version_opts, &IdealTreeOptions::default()).unwrap()
        );

        // Changed default tag / before.
        let mut tag_opts = opts(cache.path());
        tag_opts.default_tag = "next".to_string();
        assert_ne!(
            base,
            ideal_cache_key(dir.path(), &tag_opts, &IdealTreeOptions::default()).unwrap()
        );
        let mut before_opts = opts(cache.path());
        before_opts.before = Some("2020-01-01T00:00:00.000Z".to_string());
        assert_ne!(
            base,
            ideal_cache_key(dir.path(), &before_opts, &IdealTreeOptions::default()).unwrap()
        );

        // Add/rm/save type are part of the key.
        let add_opts = IdealTreeOptions {
            add: vec!["left-pad@1.3.0".to_string()],
            ..Default::default()
        };
        assert_ne!(
            base,
            ideal_cache_key(dir.path(), &base_opts, &add_opts).unwrap()
        );
        let dev_opts = IdealTreeOptions {
            save_type: SaveType::Dev,
            ..Default::default()
        };
        assert_ne!(
            base,
            ideal_cache_key(dir.path(), &base_opts, &dev_opts).unwrap()
        );
    }

    #[test]
    fn changed_manifest_registry_or_flag_misses_and_switch_disables_cache() {
        let dir = tempfile::tempdir().unwrap();
        project(dir.path(), r#"{"left-pad":"^1.3.0"}"#);
        let cache = tempfile::tempdir().unwrap();
        let base_opts = opts(cache.path());
        let options = IdealTreeOptions::default();
        let file = ideal_cache_path(dir.path(), &base_opts, &options).unwrap();
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(&file, b"{\"packages\":{}}").unwrap();

        assert!(load_cached_ideal(dir.path(), &base_opts, &options).is_some());

        // Changed package.json is a miss.
        project(dir.path(), r#"{"left-pad":"^1.2.0"}"#);
        assert!(load_cached_ideal(dir.path(), &base_opts, &options).is_none());
        project(dir.path(), r#"{"left-pad":"^1.3.0"}"#);

        // Changed registry is a miss.
        let mut registry_opts = opts(cache.path());
        registry_opts.registry = Some("https://example.invalid".to_string());
        assert!(load_cached_ideal(dir.path(), &registry_opts, &options).is_none());

        // Changed resolution flag is a miss.
        let mut flag_opts = opts(cache.path());
        flag_opts.resolution_config = vec![("omit".to_string(), "dev".to_string())];
        assert!(load_cached_ideal(dir.path(), &flag_opts, &options).is_none());

        // Off switch skips both load and save.
        std::env::set_var("NTH_NO_TREE_CACHE", "1");
        let disabled_load = load_cached_ideal(dir.path(), &base_opts, &options);
        let tree = Tree::new(dir.path(), Map::new());
        let save_opts = opts(cache.path());
        let new_dir = tempfile::tempdir().unwrap();
        project(new_dir.path(), r#"{"left-pad":"^1.4.0"}"#);
        let new_file = ideal_cache_path(new_dir.path(), &save_opts, &options).unwrap();
        save_cached_ideal(new_dir.path(), &save_opts, &options, &tree);
        let saved_exists = new_file.exists();
        std::env::remove_var("NTH_NO_TREE_CACHE");
        assert!(disabled_load.is_none(), "switch must skip loading");
        assert!(!saved_exists, "switch must skip saving");
        assert!(load_cached_ideal(dir.path(), &base_opts, &options).is_some());
    }
}
