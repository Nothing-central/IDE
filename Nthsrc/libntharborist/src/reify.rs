//! Port of `@npmcli/arborist/lib/arborist/reify.js` (hoisted install pass).
//!
//! FLAG: this applies a basic hoisted-tree diff by removing obsolete package
//! directories, extracting changed package tarballs, linking bins, running
//! preinstall/install/postinstall scripts and writing `package-lock.json`.
//! Rollback/retirement, hidden lockfiles, bundle handling, patches,
//! linked-store installs, auditing, and workspace filtering are not
//! implemented. `package.json` itself is saved by the `install` command, not
//! here. Filesystem mutation uses synchronous `std::fs` calls.

use crate::bin_links::link_bins;
use crate::build_ideal_tree::{
    build_ideal_tree_with_options, BuildIdealTreeError, IdealTreeOptions, SaveType,
};
use crate::load_actual::{load_actual, LoadActualError};
use crate::node::{NodeData, NodeId};
use crate::shrinkwrap::{
    save_lockfile, update_root_specs, SaveSpecOptions, ShrinkwrapError,
};
use crate::tree::Tree;
use futures_util::stream::{self, StreamExt};
use libnthpacote::extract;
use libnthpacote::fetcher::Opts as PacoteOpts;
use libnthrunscript::{run_script, RunScriptOptions, StdioMode};
use serde_json::Value;
use std::fmt;
use std::fs;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone)]
pub struct ReifyOptions {
    pub dry_run: bool,
    pub package_lock_only: bool,
    pub ignore_scripts: bool,
    pub foreground_scripts: bool,
    /// `bin-links` config, default true.
    pub bin_links: bool,
    /// `package-lock` config, default true.
    pub save_lockfile: bool,
    pub lockfile_version: u64,
    /// `options.add` — package specs to add to the root manifest.
    pub add: Vec<String>,
    /// `options.rm` — package names to remove from the root manifest.
    pub remove: Vec<String>,
    /// When set, rewrite the root specs for `add` requests before saving.
    pub save_spec: Option<SaveSpecOptions>,
    /// Target dependency section for `add` requests.
    pub save_type: SaveType,
}

impl Default for ReifyOptions {
    fn default() -> Self {
        Self {
            dry_run: false,
            package_lock_only: false,
            ignore_scripts: false,
            foreground_scripts: false,
            bin_links: true,
            save_lockfile: true,
            lockfile_version: crate::shrinkwrap::DEFAULT_LOCKFILE_VERSION,
            add: Vec::new(),
            remove: Vec::new(),
            save_spec: None,
            save_type: SaveType::Infer,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DiffAction {
    Add,
    Change,
    Remove,
}

/// One entry of `arborist.diff`, for `reify-output`.
#[derive(Debug, Clone)]
pub struct DiffEntry {
    pub action: DiffAction,
    pub name: String,
    pub from_version: Option<String>,
    pub to_version: Option<String>,
}

/// What `reify` did, for `reify-finish` output.
#[derive(Debug)]
pub struct ReifyResult {
    pub tree: Tree,
    pub added: usize,
    pub removed: usize,
    pub changed: usize,
    pub diff: Vec<DiffEntry>,
}

#[derive(Debug)]
pub enum ReifyError {
    Load(String),
    Fetch(String),
    Io { path: PathBuf, message: String },
    Script(String),
    InvalidNode(String),
}

impl fmt::Display for ReifyError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Load(message) | Self::Fetch(message) | Self::Script(message) => {
                f.write_str(message)
            }
            Self::Io { path, message } => write!(f, "{}: {message}", path.display()),
            Self::InvalidNode(message) => f.write_str(message),
        }
    }
}

impl std::error::Error for ReifyError {}

/// Build and apply an ideal tree to the project's `node_modules` directory.
pub async fn reify(
    path: impl AsRef<Path>,
    mut pacote_options: PacoteOpts,
    options: ReifyOptions,
) -> Result<ReifyResult, ReifyError> {
    if pacote_options.prefetcher.is_none() && !options.package_lock_only && !options.dry_run {
        pacote_options.prefetcher = Some(std::sync::Arc::new(
            libnthpacote::prefetch::Prefetcher::new(32),
        ));
    }
    let root_input = path.as_ref().to_path_buf();
    if !pacote_options.store_copy {
        pacote_options.store_copy = store_copy_requested(&root_input);
    }
    let install_marker = root_input
        .join("node_modules")
        .join(".nth-install-in-progress");
    if !options.dry_run && !options.package_lock_only {
        fs::create_dir_all(&root_input).map_err(|error| io_error(&root_input, error))?;
        let modules = root_input.join("node_modules");
        // A marker left by a killed install means node_modules can contain
        // half-placed packages. Do not trust it: rebuild from an empty tree.
        if install_marker.exists()
            || fs::symlink_metadata(&modules)
                .is_ok_and(|meta| meta.file_type().is_symlink() || !meta.is_dir())
        {
            remove_path(&modules).map_err(|error| io_error(&modules, error))?;
        }
        fs::create_dir_all(&modules).map_err(|error| io_error(&modules, error))?;
    }
    let root = fs::canonicalize(&root_input).unwrap_or(root_input);

    let resolve_started = libnthpacote::timing::start();
    libnthpacote::timing::trace(format_args!("reify_resolve_start"));
    let ideal_options = IdealTreeOptions {
        add: options.add.clone(),
        rm: options.remove.clone(),
        save_type: options.save_type,
    };
    let mut ideal = build_ideal_tree_with_options(&root, pacote_options.clone(), &ideal_options)
        .await
        .map_err(|error: BuildIdealTreeError| ReifyError::Load(error.to_string()))?;
    if let Some(save_options) = &options.save_spec {
        let names: Vec<String> = options
            .add
            .iter()
            .filter_map(|arg| {
                libnthnpkgarg::npa(arg, Some(&root))
                    .ok()
                    .and_then(|parsed| parsed.name)
            })
            .collect();
        update_root_specs(&mut ideal, &names, save_options);
    }
    let actual = load_actual(&root)
        .await
        .map_err(|error: LoadActualError| ReifyError::Load(error.to_string()))?;
    libnthpacote::timing::add_resolve(resolve_started);
    libnthpacote::timing::trace(format_args!("reify_resolve_done"));

    let actual_by_location = actual.by_location();
    let ideal_nodes: Vec<_> = ideal
        .nodes
        .iter()
        .filter(|node| !node.removed && !node.inert && is_installable_node(node, &root))
        .map(|node| node.id)
        .collect();
    let mut changed = Vec::new();
    for id in &ideal_nodes {
        let node = ideal.node(*id);
        let current = actual_by_location.get(&node.location);
        let unchanged = current.is_some_and(|actual_id| equivalent(actual.node(*actual_id), node));
        if !unchanged || under_changed_package(&ideal, *id, &changed) {
            changed.push(*id);
        }
    }

    let changed_locations: std::collections::BTreeSet<_> = changed
        .iter()
        .map(|id| ideal.node(*id).location.clone())
        .collect();
    let mut removals: Vec<_> = actual
        .nodes
        .iter()
        .filter(|node| !node.removed && is_installable_node(node, &root))
        .filter(|node| {
            !ideal.find_by_location(&node.location).is_some_and(|id| {
                !ideal.node(id).removed
                    && !ideal.node(id).inert
                    && equivalent(node, ideal.node(id))
                    && !location_under_any(&node.location, &changed_locations)
            })
        })
        .map(|node| {
            (
                node.path.clone(),
                DiffEntry {
                    action: DiffAction::Remove,
                    name: node.name.clone(),
                    from_version: node.version().map(str::to_owned),
                    to_version: None,
                },
            )
        })
        .collect();
    removals.sort_by_key(|(path, _)| std::cmp::Reverse(path.components().count()));

    let mut diff = Vec::new();
    let mut added = 0usize;
    let mut changed_only = 0usize;
    for id in &changed {
        let node = ideal.node(*id);
        match actual_by_location.get(&node.location) {
            Some(actual_id) => {
                changed_only += 1;
                diff.push(DiffEntry {
                    action: DiffAction::Change,
                    name: node.name.clone(),
                    from_version: actual.node(*actual_id).version().map(str::to_owned),
                    to_version: node.version().map(str::to_owned),
                });
            }
            None => {
                added += 1;
                diff.push(DiffEntry {
                    action: DiffAction::Add,
                    name: node.name.clone(),
                    from_version: None,
                    to_version: node.version().map(str::to_owned),
                });
            }
        }
    }
    diff.extend(removals.iter().map(|(_, entry)| entry.clone()));
    let removed = removals.len();

    let write_lockfile = |tree: &Tree| -> Result<(), ReifyError> {
        if !options.save_lockfile {
            return Ok(());
        }
        save_lockfile(tree, options.lockfile_version)
            .map(|_| ())
            .map_err(|error: ShrinkwrapError| ReifyError::Io {
                path: tree.root_path().join("package-lock.json"),
                message: error.to_string(),
            })
    };

    if options.dry_run {
        return Ok(ReifyResult {
            tree: ideal,
            added,
            removed,
            changed: changed_only,
            diff,
        });
    }
    if options.package_lock_only {
        write_lockfile(&ideal)?;
        return Ok(ReifyResult {
            tree: ideal,
            added,
            removed,
            changed: changed_only,
            diff,
        });
    }

    // Mark node_modules as under mutation until placement, scripts and the
    // lockfile are done. Removed only on a successful finish.
    fs::write(&install_marker, b"install in progress\n")
        .map_err(|error| io_error(&install_marker, error))?;

    for (remove, _) in &removals {
        remove_path(remove).map_err(|error| io_error(remove, error))?;
    }

    changed.sort_by_key(|id| node_depth(&ideal.node(*id).location));
    // Fast path: every changed package is already in the extracted store, so
    // place all packages with one shared parallel worker pool.
    let mut batch_placed = false;
    if !changed.is_empty() && changed.iter().all(|id| !ideal.node(*id).is_link) {
        let params = libnthpacote::store::PlacementParams {
            fmode: pacote_options.fmode,
            dmode: pacote_options.dmode,
            umask: pacote_options.umask,
            allow_git_ignore: pacote_options.allow_git_ignore,
            exec_paths: Default::default(),
        };
        let mut items = Vec::with_capacity(changed.len());
        let mut all_cached = true;
        for id in &changed {
            let node = ideal.node(*id);
            let Some(integrity) = node.integrity.as_deref() else {
                all_cached = false;
                break;
            };
            let key = libnthpacote::store::key(integrity, &params);
            let entry = libnthpacote::store::entry_path(&pacote_options.cache, &key);
            if !libnthpacote::store::is_valid(&entry, &key) {
                all_cached = false;
                break;
            }
            items.push((entry, node.path.clone()));
        }
        if all_cached && items.len() == changed.len() {
            libnthpacote::timing::trace(format_args!("batch_place_start n={}", items.len()));
            let place_started = libnthpacote::timing::start();
            let error_path = root.clone();
            let force_copy = pacote_options.store_copy;
            let result = tokio::task::spawn_blocking(move || {
                libnthpacote::store::place_many(&items, force_copy)
            })
            .await
            .map_err(|error| ReifyError::Io {
                path: error_path.clone(),
                message: error.to_string(),
            })?;
            result.map_err(|error| io_error(&root, error))?;
            libnthpacote::timing::add_extract(place_started);
            libnthpacote::timing::trace(format_args!("batch_place_done"));
            batch_placed = true;
        }
    }
    // Fetch and extract tarballs concurrently, with npm's concurrency limit.
    // Process one tree depth at a time so a parent is extracted before its
    // nested children.
    let mut start = if batch_placed { changed.len() } else { 0 };
    while start < changed.len() {
        let depth = node_depth(&ideal.node(changed[start]).location);
        let mut end = start;
        while end < changed.len() && node_depth(&ideal.node(changed[end]).location) == depth {

            end += 1;
        }
        let mut jobs = Vec::new();
        for id in &changed[start..end] {
            let node = ideal.node(*id);
            if node.is_link {
                let link_started = libnthpacote::timing::start();
                create_link(node).map_err(|error| io_error(&node.path, error))?;
                libnthpacote::timing::add_link(link_started);
            } else {
                let node = node.clone();
                let options = pacote_options.clone();
                let root = root.clone();
                jobs.push(async move { extract_node(&node, &options, &root).await });
            }
        }
        let results: Vec<Result<(), ReifyError>> =
            stream::iter(jobs).buffer_unordered(15).collect().await;
        for result in results {
            result?;
        }
        start = end;
    }

    // `rebuild()` links bins before the install scripts run.
    if options.bin_links {
        let link_started = libnthpacote::timing::start();
        let mut bins: Vec<&NodeData> = ideal_nodes
            .iter()
            .map(|id| ideal.node(*id))
            .collect();
        bins.sort_by_key(|node| node.location.matches('/').count());
        for node in bins {
            link_bins(
                &node.package,
                &node.path,
                false,
                false,
                false,
            )
            .map_err(|error| io_error(&node.path, error))?;
        }
        libnthpacote::timing::add_link(link_started);
    }

    if !options.ignore_scripts && !pacote_options.ignore_scripts {
        let scripts_started = libnthpacote::timing::start();
        let mut scripts = changed.clone();
        scripts.sort_by_key(|id| std::cmp::Reverse(node_depth(&ideal.node(*id).location)));
        for id in scripts {
            let node = ideal.node(id);
            if node.is_link {
                continue;
            }
            run_lifecycle(
                node,
                options.foreground_scripts,
                pacote_options.script_shell.clone(),
            )
            .await?;
        }
        libnthpacote::timing::add_scripts(scripts_started);
    }

    write_lockfile(&ideal)?;
    fs::remove_file(&install_marker).map_err(|error| io_error(&install_marker, error))?;

    if std::env::var_os("NTH_PREFETCH_AUDIT").is_some_and(|value| value == "1") {
        if let Some(prefetcher) = &pacote_options.prefetcher {
            let mut used = std::collections::HashSet::new();
            for id in &ideal_nodes {
                let node = ideal.node(*id);
                if !node.removed && !node.inert {
                    if let Some(integrity) = &node.integrity {
                        used.insert(integrity.clone());
                    }
                }
            }
            let audit = prefetcher.audit(&used).await;
            eprintln!(
                "=== PREFETCH_AUDIT scheduled={} completed={} discarded={} wasted_bytes={} ===",
                audit.scheduled, audit.completed, audit.discarded, audit.wasted_bytes
            );
        }
    }

    Ok(ReifyResult {
        tree: ideal,
        added,
        removed,
        changed: changed_only,
        diff,
    })
}

/// Writable copies are used for script-less packages when the project runs
/// its own install scripts or uses patch-package, because those workflows
/// edit files in `node_modules`. `NTH_STORE_COPY=1` forces copies too.
fn store_copy_requested(root: &Path) -> bool {
    if std::env::var_os("NTH_STORE_COPY").is_some_and(|value| value == "1") {
        return true;
    }
    let Ok(text) = fs::read_to_string(root.join("package.json")) else {
        return false;
    };
    let Ok(pkg) = serde_json::from_str::<Value>(&text) else {
        return false;
    };
    let scripts = pkg.get("scripts").and_then(Value::as_object);
    if let Some(scripts) = scripts {
        if ["preinstall", "install", "postinstall"]
            .iter()
            .any(|event| scripts.get(*event).is_some_and(Value::is_string))
        {
            return true;
        }
    }
    for section in [
        "dependencies",
        "devDependencies",
        "optionalDependencies",
    ] {
        if pkg
            .get(section)
            .and_then(Value::as_object)
            .is_some_and(|deps| deps.contains_key("patch-package"))
        {
            return true;
        }
    }
    false
}

fn node_depth(location: &str) -> usize {
    location.matches("node_modules/").count()
}

fn is_installed_location(location: &str) -> bool {
    location.starts_with("node_modules/") || location.contains("/node_modules/")
}

fn is_installable_node(node: &NodeData, root: &Path) -> bool {
    is_installed_location(&node.location) && node.path.starts_with(root)
}

fn equivalent(actual: &NodeData, ideal: &NodeData) -> bool {
    if actual.name != ideal.name || actual.is_link != ideal.is_link {
        return false;
    }
    if actual.is_link {
        return actual.realpath == ideal.realpath;
    }
    if let (Some(a), Some(b)) = (&actual.integrity, &ideal.integrity) {
        return a == b;
    }
    if let (Some(a), Some(b)) = (&actual.resolved, &ideal.resolved) {
        return a == b;
    }
    actual.pkg_name == ideal.pkg_name
        && actual.version().is_some()
        && actual.version() == ideal.version()
}

fn under_changed_package(tree: &Tree, id: NodeId, changed: &[NodeId]) -> bool {
    let path = &tree.node(id).path;
    changed.iter().any(|parent| {
        let parent_path = &tree.node(*parent).path;
        parent_path != path && path.starts_with(parent_path)
    })
}

fn location_under_any(location: &str, changed: &std::collections::BTreeSet<String>) -> bool {
    changed.iter().any(|parent| {
        location != parent
            && location.starts_with(parent)
            && location.as_bytes().get(parent.len()) == Some(&b'/')
    })
}

async fn extract_node(
    node: &NodeData,
    options: &PacoteOpts,
    root: &Path,
) -> Result<(), ReifyError> {
    let spec = if let Some(resolved) = node.resolved.as_deref() {
        // `file:` resolutions are stored relative to the project root; make
        // them absolute so they resolve from any depth.
        match resolved.strip_prefix("file:") {
            Some(path) if !std::path::Path::new(path).is_absolute() => {
                format!("file:{}", root.join(path).display())
            }
            _ => resolved.to_owned(),
        }
    } else if let Some(version) = node.version() {
        format!("{}@{version}", node.pkg_name)
    } else {
        return Err(ReifyError::InvalidNode(format!(
            "cannot reify {}: no resolved spec or package version",
            node.location
        )));
    };
    let mut fetch_options = options.clone();
    fetch_options.where_ = Some(node.path.clone());
    fetch_options.resolved = node.resolved.clone();
    fetch_options.integrity = node.integrity.clone();
    extract(&spec, &node.path, fetch_options)
        .await
        .map_err(|error| ReifyError::Fetch(error.to_string()))
}

fn create_link(node: &NodeData) -> std::io::Result<()> {
    let parent = node.path.parent().unwrap_or_else(|| Path::new("."));
    fs::create_dir_all(parent)?;
    remove_path(&node.path)?;
    let target = if node
        .resolved
        .as_deref()
        .is_some_and(|resolved| resolved.starts_with("file:"))
    {
        relative_path(parent, &node.realpath).unwrap_or_else(|| node.realpath.clone())
    } else {
        node.realpath.clone()
    };
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(target, &node.path)
    }
    #[cfg(windows)]
    {
        std::os::windows::fs::symlink_dir(target, &node.path)
    }
}

fn relative_path(from: &Path, to: &Path) -> Option<PathBuf> {
    let from: Vec<_> = from.components().collect();
    let to: Vec<_> = to.components().collect();
    let common = from.iter().zip(&to).take_while(|(a, b)| a == b).count();
    if from
        .first()
        .is_some_and(|c| matches!(c, std::path::Component::Prefix(_)))
        != to
            .first()
            .is_some_and(|c| matches!(c, std::path::Component::Prefix(_)))
    {
        return None;
    }
    let mut result = PathBuf::new();
    for _ in &from[common..] {
        result.push("..");
    }
    for component in &to[common..] {
        result.push(component.as_os_str());
    }
    Some(result)
}

fn remove_path(path: &Path) -> std::io::Result<()> {
    match fs::symlink_metadata(path) {
        Ok(metadata) if metadata.file_type().is_symlink() || metadata.is_file() => {
            fs::remove_file(path)
        }
        Ok(_) => fs::remove_dir_all(path),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(error),
    }
}

async fn run_lifecycle(
    node: &NodeData,
    foreground: bool,
    script_shell: Option<String>,
) -> Result<(), ReifyError> {
    let Some(scripts) = node.package.get("scripts").and_then(Value::as_object) else {
        return Ok(());
    };
    for event in ["preinstall", "install", "postinstall"] {
        if !scripts.get(event).is_some_and(Value::is_string) {
            continue;
        }
        let options = RunScriptOptions {
            event: event.to_owned(),
            path: node.path.to_string_lossy().into_owned(),
            pkg: Some(Value::Object(node.package.clone())),
            script_shell: script_shell.clone(),
            stdio: if foreground {
                StdioMode::Inherit
            } else {
                StdioMode::Pipe
            },
            ..RunScriptOptions::default()
        };
        run_script(options).await.map_err(ReifyError::Script)?;
    }
    Ok(())
}

fn io_error(path: &Path, error: std::io::Error) -> ReifyError {
    ReifyError::Io {
        path: path.to_path_buf(),
        message: error.to_string(),
    }
}
