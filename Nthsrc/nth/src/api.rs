//! The embeddable API. This is the only module an embedding program needs.
//!
//! The specification, the behavior contract and the test contract live in
//! `Nthsrc/api.md`. Short version: create an [`Nth`] for a project directory,
//! then call [`Nth::install`] (async) or [`Nth::install_blocking`]. Both run
//! the same ported arborist pass as `nth install`. No JavaScript runtime, no
//! Node.js and no subprocess is involved.
//!
//! FLAG: the API covers what the port covers today: project installs, add
//! requests, remove requests, `dry-run`, `package-lock-only`, bin links,
//! scripts, lockfile versions 1 to 3. Global installs, workspaces, audit,
//! `update` requests, the hidden lockfile and patch handling are not part of
//! the surface yet; the CLI reports them as `ENOTPORTED`.

use libntharborist::{
    reify, DiffAction, ReifyOptions, ReifyResult, SaveSpecOptions, SaveType,
    DEFAULT_LOCKFILE_VERSION,
};
use libnthnpkgarg::{npa, SpecType};
use libnthpackagejson::PackageJson;
use libnthpacote::fetcher::Opts as PacoteOpts;
use libnthpacote::manifest as pacote_manifest;
use serde_json::{Map, Value};
use std::fmt;
use std::path::{Path, PathBuf};

/// Re-export of the ported arborist crates, for callers that need the tree.
pub use libntharborist as arborist;

/// The nth release version.
pub const VERSION: &str = crate::VERSION;
/// The npm release whose behavior this port follows.
pub const NPM_COMPAT_VERSION: &str = crate::NPM_COMPAT_VERSION;

/// A project directory that `nth` operates on.
///
/// `Nth` holds no global state. It never changes the working directory or the
/// process environment, so several instances can run in the same process.
#[derive(Clone)]
pub struct Nth {
    dir: PathBuf,
    pacote: PacoteOpts,
}

impl Nth {
    /// `Nth::new(dir)` — a project rooted at `dir`, with the default cache in
    /// `<dir>/.nth-cache` and the public npm registry.
    pub fn new(dir: impl Into<PathBuf>) -> Self {
        let dir = dir.into();
        let node_version = libnthinstallchecks::node_version();
        let npm_version = node_version
            .as_ref()
            .map(|_| format!("v{}", NPM_COMPAT_VERSION));
        Nth {
            pacote: PacoteOpts {
                cache: dir.join(".nth-cache"),
                registry: Some("https://registry.npmjs.org/".to_string()),
                prefer_online: true,
                node_version,
                npm_version,
                nth_version: Some(crate::nth_version_string()),
                ..PacoteOpts::default()
            },
            dir,
        }
    }

    /// Use caller-supplied pacote options (cache, registry, proxy, auth, ...).
    /// Fields the request controls, such as `ignore_scripts`, are overwritten
    /// per install.
    pub fn with_pacote_options(mut self, options: PacoteOpts) -> Self {
        self.pacote = options;
        self
    }

    /// The project directory.
    pub fn dir(&self) -> &Path {
        &self.dir
    }

    /// The nth release version.
    pub fn version(&self) -> &'static str {
        VERSION
    }

    /// Run one install pass, like `npm install` with the same options.
    pub async fn install(&self, request: &InstallRequest) -> Result<InstallReport, ApiError> {
        let where_ = self.dir.clone();

        // `lib/commands/install.js`: skip specs that point at the prefix
        // itself, so `nth install` never installs the project into itself.
        let specs: Vec<String> = request
            .specs
            .iter()
            .filter(|arg| !arg.is_empty() && where_.join(arg.as_str()) != where_)
            .cloned()
            .collect();

        if self.pacote.node_version.is_none() {
            crate::cli::validate_engines::warn_missing_node_once();
        }
        let mut pacote = self.pacote.clone();
        pacote.where_ = Some(where_.clone());
        pacote.ignore_scripts = request.ignore_scripts;
        pacote.foreground_scripts = request.foreground_scripts;

        // Names come from the specs themselves; file, git and tag specs need a
        // manifest fetch first, like `#add()` in build-ideal-tree.
        let mut add_names = Vec::new();
        for spec in &specs {
            add_names.push(add_name(spec, &where_, pacote.clone()).await?);
        }

        let options = ReifyOptions {
            dry_run: request.dry_run,
            package_lock_only: request.package_lock_only,
            ignore_scripts: request.ignore_scripts,
            foreground_scripts: request.foreground_scripts,
            bin_links: request.bin_links,
            save_lockfile: request.save_lockfile,
            lockfile_version: request.lockfile_version,
            add: specs.clone(),
            remove: Vec::new(),
            save_spec: Some(SaveSpecOptions {
                prefix: request.save_prefix.clone(),
                exact: request.save_exact,
            }),
            save_type: request.save_type,
        };

        let result = reify(&where_, pacote, options)
            .await
            .map_err(|error| ApiError::Install(error.to_string()))?;

        if !request.dry_run && !specs.is_empty() && request.save {
            save_deps(&where_, &result, &add_names)?;
        }

        Ok(InstallReport::from_reify(result))
    }

    /// Blocking form of [`Nth::install`]. Builds a Tokio runtime, so it must not
    /// be called from inside an async task; use [`Nth::install`] there.
    pub fn install_blocking(&self, request: &InstallRequest) -> Result<InstallReport, ApiError> {
        if tokio::runtime::Handle::try_current().is_ok() {
            return Err(ApiError::Runtime(
                "install_blocking cannot run inside an async runtime; await install() instead"
                    .to_string(),
            ));
        }
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .enable_all()
            .build()
            .map_err(|error| ApiError::Runtime(error.to_string()))?;
        runtime.block_on(self.install(request))
    }

    /// Remove packages from the project, like `npm uninstall` / `npm rm`.
    ///
    /// Each name is removed from every dependency type in `package.json` (when
    /// `save` is true), from `package-lock.json`, and from `node_modules`.
    pub async fn uninstall(&self, request: &UninstallRequest) -> Result<InstallReport, ApiError> {
        if request.names.is_empty() {
            return Err(ApiError::Spec(
                "Must provide a package name to remove".to_string(),
            ));
        }
        let where_ = self.dir.clone();

        let mut pacote = self.pacote.clone();
        pacote.where_ = Some(where_.clone());
        pacote.ignore_scripts = request.ignore_scripts;
        pacote.foreground_scripts = request.foreground_scripts;

        let options = ReifyOptions {
            dry_run: request.dry_run,
            package_lock_only: request.package_lock_only,
            ignore_scripts: request.ignore_scripts,
            foreground_scripts: request.foreground_scripts,
            bin_links: request.bin_links,
            save_lockfile: request.save_lockfile,
            lockfile_version: request.lockfile_version,
            add: Vec::new(),
            remove: request.names.clone(),
            save_spec: None,
            save_type: SaveType::Infer,
        };

        let result = reify(&where_, pacote, options)
            .await
            .map_err(|error| ApiError::Install(error.to_string()))?;

        if !request.dry_run && request.save {
            remove_deps(&where_, &request.names)?;
        }

        Ok(InstallReport::from_reify(result))
    }

    /// Blocking form of [`Nth::uninstall`].
    pub fn uninstall_blocking(
        &self,
        request: &UninstallRequest,
    ) -> Result<InstallReport, ApiError> {
        if tokio::runtime::Handle::try_current().is_ok() {
            return Err(ApiError::Runtime(
                "uninstall_blocking cannot run inside an async runtime; await uninstall() instead"
                    .to_string(),
            ));
        }
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .enable_all()
            .build()
            .map_err(|error| ApiError::Runtime(error.to_string()))?;
        runtime.block_on(self.uninstall(request))
    }
}

/// One install request. The defaults match `npm install` in a project.
#[derive(Debug, Clone)]
pub struct InstallRequest {
    /// Package specs to add, like `chalk`, `chalk@4.1.2`, `file:../pkg`. Empty
    /// means "install the project as declared in package.json / the lockfile".
    pub specs: Vec<String>,
    /// `save` — write resolved specs back to `package.json`.
    pub save: bool,
    /// `save-exact` — write the exact version, not a range.
    pub save_exact: bool,
    /// `save-prefix` — range prefix for saved versions.
    pub save_prefix: String,
    /// Target dependency section (`dependencies`, `devDependencies`, etc.);
    /// `SaveType::Infer` preserves npm's inference fallback.
    pub save_type: SaveType,
    /// `dry-run` — compute the diff, write nothing.
    pub dry_run: bool,
    /// `package-lock-only` — write the lockfile, not `node_modules`.
    pub package_lock_only: bool,
    /// `ignore-scripts` — do not run lifecycle scripts.
    pub ignore_scripts: bool,
    /// `foreground-scripts` — run scripts with inherited stdio.
    pub foreground_scripts: bool,
    /// `bin-links` — create `node_modules/.bin` entries.
    pub bin_links: bool,
    /// `package-lock` — write `package-lock.json`.
    pub save_lockfile: bool,
    /// `lockfile-version` — 1, 2 or 3.
    pub lockfile_version: u64,
}

impl Default for InstallRequest {
    fn default() -> Self {
        InstallRequest {
            specs: Vec::new(),
            save: true,
            save_exact: false,
            save_prefix: "^".to_string(),
            save_type: SaveType::Infer,
            dry_run: false,
            package_lock_only: false,
            ignore_scripts: false,
            foreground_scripts: false,
            bin_links: true,
            save_lockfile: true,
            lockfile_version: DEFAULT_LOCKFILE_VERSION,
        }
    }
}

impl InstallRequest {
    /// `InstallRequest` for `specs`, with every other option at its default.
    pub fn add(specs: impl IntoIterator<Item = impl Into<String>>) -> Self {
        InstallRequest {
            specs: specs.into_iter().map(Into::into).collect(),
            ..InstallRequest::default()
        }
    }
}

/// One uninstall request. The defaults match `npm uninstall` in a project.
#[derive(Debug, Clone)]
pub struct UninstallRequest {
    /// Package names to remove, like `chalk` or `@scope/pkg`.
    pub names: Vec<String>,
    /// `save` — remove the names from `package.json`.
    pub save: bool,
    /// `dry-run` — compute the diff, write nothing.
    pub dry_run: bool,
    /// `package-lock-only` — write the lockfile, not `node_modules`.
    pub package_lock_only: bool,
    /// `ignore-scripts` — do not run lifecycle scripts.
    pub ignore_scripts: bool,
    /// `foreground-scripts` — run scripts with inherited stdio.
    pub foreground_scripts: bool,
    /// `bin-links` — relink `node_modules/.bin` entries.
    pub bin_links: bool,
    /// `package-lock` — write `package-lock.json`.
    pub save_lockfile: bool,
    /// `lockfile-version` — 1, 2 or 3.
    pub lockfile_version: u64,
}

impl Default for UninstallRequest {
    fn default() -> Self {
        UninstallRequest {
            names: Vec::new(),
            save: true,
            dry_run: false,
            package_lock_only: false,
            ignore_scripts: false,
            foreground_scripts: false,
            bin_links: true,
            save_lockfile: true,
            lockfile_version: DEFAULT_LOCKFILE_VERSION,
        }
    }
}

impl UninstallRequest {
    /// `UninstallRequest` for `names`, with every other option at its default.
    pub fn remove(names: impl IntoIterator<Item = impl Into<String>>) -> Self {
        UninstallRequest {
            names: names.into_iter().map(Into::into).collect(),
            ..UninstallRequest::default()
        }
    }
}

/// What one install pass did.
#[derive(Debug, Clone)]
pub struct InstallReport {
    pub added: usize,
    pub removed: usize,
    pub changed: usize,
    pub changes: Vec<Change>,
}

impl InstallReport {
    fn from_reify(result: ReifyResult) -> Self {
        InstallReport {
            added: result.added,
            removed: result.removed,
            changed: result.changed,
            changes: result.diff.iter().map(Change::from).collect(),
        }
    }

    /// True when nothing was added, removed or changed.
    pub fn is_up_to_date(&self) -> bool {
        self.added == 0 && self.removed == 0 && self.changed == 0
    }
}

/// One entry of the plan, in the order npm would apply it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Change {
    pub action: ChangeAction,
    pub name: String,
    pub from: Option<String>,
    pub to: Option<String>,
}

impl From<&libntharborist::DiffEntry> for Change {
    fn from(entry: &libntharborist::DiffEntry) -> Self {
        Change {
            action: match entry.action {
                DiffAction::Add => ChangeAction::Add,
                DiffAction::Change => ChangeAction::Change,
                DiffAction::Remove => ChangeAction::Remove,
            },
            name: entry.name.clone(),
            from: entry.from_version.clone(),
            to: entry.to_version.clone(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChangeAction {
    Add,
    Change,
    Remove,
}

/// A failed install. The message is the npm-shaped text the CLI would print.
#[derive(Debug)]
pub enum ApiError {
    /// A spec could not be parsed or resolved.
    Spec(String),
    /// A manifest, packument or tarball could not be read.
    Fetch(String),
    /// The install pass failed.
    Install(String),
    /// `package.json` could not be read or written.
    Save(String),
    /// The runtime could not be used as asked.
    Runtime(String),
}

impl fmt::Display for ApiError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Spec(message)
            | Self::Fetch(message)
            | Self::Install(message)
            | Self::Save(message)
            | Self::Runtime(message) => f.write_str(message),
        }
    }
}

impl std::error::Error for ApiError {}

impl From<libnthpackagejson::PkgError> for ApiError {
    fn from(error: libnthpackagejson::PkgError) -> Self {
        ApiError::Save(error.to_string())
    }
}

/// `npa(spec).name`, or the manifest name for file, git and tag specs.
async fn add_name(spec: &str, where_: &Path, options: PacoteOpts) -> Result<String, ApiError> {
    let parsed = npa(spec, Some(where_)).map_err(|error| ApiError::Spec(error.message))?;
    let is_tag = parsed.type_ == Some(SpecType::Tag)
        && parsed
            .raw_spec
            .as_deref()
            .is_some_and(|spec| !spec.is_empty());
    let name = parsed
        .name
        .clone()
        .or_else(|| parsed.sub_spec.as_ref().and_then(|sub| sub.name.clone()));
    if let (Some(name), false) = (name, is_tag) {
        return Ok(name);
    }
    let mut fetch_options = options;
    fetch_options.where_ = Some(where_.to_path_buf());
    let package = pacote_manifest(spec, fetch_options)
        .await
        .map_err(|error| ApiError::Fetch(error.to_string()))?;
    package
        .get("name")
        .and_then(Value::as_str)
        .map(str::to_owned)
        .ok_or_else(|| ApiError::Fetch(format!("could not determine a package name for {spec}")))
}

/// Write the resolved ranges for the requested packages back to `package.json`.
/// `reify` already rewrote the ideal root manifest, so this copies it out.
fn save_deps(where_: &Path, result: &ReifyResult, names: &[String]) -> Result<(), ApiError> {
    // `PackageJson.load`, not `normalize`: normalization adds internal keys
    // such as `_id`, which must not leak into the saved manifest.
    let mut package = if where_.join("package.json").exists() {
        PackageJson::load(where_, false)?
    } else {
        let mut package = PackageJson::new();
        package.create_at(where_);
        package
    };
    let mut content = package.content().cloned().unwrap_or_default();

    let root = result.tree.node(result.tree.root);
    for name in names {
        // Sync every dependency section (and peerDependenciesMeta) from the
        // ideal root manifest so moves delete the old section and coexisting
        // entries (e.g. peer + dev) are both preserved.
        for dep_type in [
            "devDependencies",
            "optionalDependencies",
            "peerDependencies",
            "dependencies",
        ] {
            let spec = root
                .package
                .get(dep_type)
                .and_then(Value::as_object)
                .and_then(|deps| deps.get(name))
                .and_then(Value::as_str);
            if let Some(spec) = spec {
                let entry = content
                    .entry(dep_type.to_string())
                    .or_insert_with(|| Value::Object(Map::new()));
                if let Some(deps) = entry.as_object_mut() {
                    deps.insert(name.clone(), Value::String(spec.to_string()));
                }
            } else if let Some(deps) = content.get_mut(dep_type).and_then(Value::as_object_mut) {
                deps.remove(name);
            }
        }
        if let Some(meta_entry) = root
            .package
            .get("peerDependenciesMeta")
            .and_then(Value::as_object)
            .and_then(|meta| meta.get(name))
        {
            let entry = content
                .entry("peerDependenciesMeta".to_string())
                .or_insert_with(|| Value::Object(Map::new()));
            if let Some(meta) = entry.as_object_mut() {
                meta.insert(name.clone(), meta_entry.clone());
            }
        } else if let Some(meta) = content
            .get_mut("peerDependenciesMeta")
            .and_then(Value::as_object_mut)
        {
            meta.remove(name);
        }
    }
    package.update(&content)?;
    package.save(false)?;
    Ok(())
}

/// Remove the requested names from every dependency type in `package.json`.
/// `reify` already dropped them from the tree, so this copies that result out.
fn remove_deps(where_: &Path, names: &[String]) -> Result<(), ApiError> {
    let manifest = where_.join("package.json");
    if !manifest.exists() {
        return Ok(());
    }
    let mut package = PackageJson::load(where_, false)?;
    let mut content = package.content().cloned().unwrap_or_default();
    for name in names {
        for key in [
            "dependencies",
            "devDependencies",
            "optionalDependencies",
            "peerDependencies",
        ] {
            // Keep an empty object, not a missing key: `PackageJson::update`
            // copies a dependency type only when the content has the key.
            if let Some(deps) = content.get_mut(key).and_then(Value::as_object_mut) {
                deps.remove(name);
            }
        }
        if let Some(meta) = content
            .get_mut("peerDependenciesMeta")
            .and_then(Value::as_object_mut)
        {
            meta.remove(name);
        }
    }
    package.update(&content)?;
    package.save(false)?;
    Ok(())
}
