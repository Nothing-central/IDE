//! Port of `pacote/lib/fetcher.js` — the shared fetcher base.

use crate::{PacoteError, Result};
use libnthcacache::put::PutOpts;
use libnthcacache::{get, put};
use libnthinstalledcontents::{installed_package_contents, ContentsOpts};
use libnthnpkgarg::{Spec, SpecType};
use libnthpackagejson::{NormalizeOpts, PackageJson};
use libnthssri::{check_data, parse, CheckOpts, Integrity, ParseOpts};
use libnthtar::extract;
use serde_json::{Map, Value};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::time::Duration;

pub type Manifest = Map<String, Value>;

/// Singleflight cell for a packument fetch, keyed by registry + full/corgi.
pub type PackumentFlight =
    std::sync::Arc<tokio::sync::OnceCell<std::result::Result<std::sync::Arc<Value>, String>>>;
pub type PackumentFlights = std::sync::Arc<std::sync::Mutex<HashMap<String, PackumentFlight>>>;
/// In-memory cache of selected manifests for the duration of one install.
pub type ManifestMemCache = std::sync::Arc<std::sync::Mutex<HashMap<String, Manifest>>>;

/// The pacote options. A subset of the JS options object: the keys the
/// non-Arborist fetchers read.
#[derive(Clone)]
pub struct Opts {
    pub where_: Option<PathBuf>,
    pub cache: PathBuf,
    pub registry: Option<String>,
    pub integrity: Option<String>,
    pub resolved: Option<String>,
    pub prefer_offline: bool,
    pub prefer_online: bool,
    pub offline: bool,
    pub before: Option<String>,
    pub full_metadata: bool,
    pub full_read_json: bool,
    pub default_tag: String,
    /// Node.js version used by `npm-pick-manifest` engine filtering. `None`
    /// skips engine filtering when no Node.js is available on PATH.
    pub node_version: Option<String>,
    /// npm version used by `npm-pick-manifest` engine filtering.
    pub npm_version: Option<String>,
    /// `engine-strict`: fail on an engine mismatch instead of warning.
    pub engine_strict: bool,
    /// `force`: ignore `engines.node` mismatches in the final tree check.
    pub force: bool,
    pub user_agent: Option<String>,
    pub headers: Vec<(String, String)>,
    pub fmode: u32,
    pub dmode: u32,
    pub umask: u32,
    pub allow_git_ignore: bool,
    /// `opts.verifySignatures`. npm only sets this to `true` for `npm audit
    /// signatures` (`lib/utils/verify-signatures.js`); everywhere else the
    /// option is absent, so pacote sees `undefined` and skips verification.
    /// The default here is `false` to match that.
    pub verify_signatures: bool,
    /// `opts.verifyAttestations`, same as above.
    pub verify_attestations: bool,
    /// `opts.replaceRegistryHost`, default `registry.npmjs.org`.
    pub replace_registry_host: String,
    /// A shared `opts.packumentCache` (`Map` in JS).
    pub packument_cache:
        Option<std::sync::Arc<std::sync::Mutex<HashMap<String, std::sync::Arc<Value>>>>>,
    /// In-flight packument requests, so each packument is fetched once.
    pub packument_flights: Option<PackumentFlights>,
    /// Selected manifests already resolved during this install.
    pub manifest_mem_cache: Option<ManifestMemCache>,
    /// Background prefetcher for tarballs placed during resolution.
    pub prefetcher: Option<std::sync::Arc<crate::prefetch::Prefetcher>>,
    /// Limits concurrent speculative metadata fetches across waves.
    pub warm_limit: Option<std::sync::Arc<tokio::sync::Semaphore>>,
    pub timeout: Duration,
    pub fetch: libnthfetch::FetchOpts,
    pub ignore_scripts: bool,
    pub foreground_scripts: bool,
    pub script_shell: Option<String>,
    pub prefix: Option<PathBuf>,
    pub workspaces: Option<Vec<PathBuf>>,
    pub global_ignore_file: Option<PathBuf>,
    pub tree: Option<libnthpacklist::Tree>,
    pub no_git_rev_cache: bool,
    pub git_shallow: Option<bool>,
    pub npm_bin: Option<String>,
    pub npm_install_cmd: Option<Vec<String>>,
    pub npm_cli_config: Option<Vec<String>>,
    /// Version string of the installing nth binary, part of the ideal-tree
    /// cache key.
    pub nth_version: Option<String>,
    /// Resolution-affecting npm config values (`tag`, `omit`, `os`, ...),
    /// sorted by key, part of the ideal-tree cache key.
    pub resolution_config: Vec<(String, String)>,
    /// Force writable copies instead of read-only hardlinks for script-less
    /// packages (root install scripts, patch-package, `NTH_STORE_COPY=1`).
    pub store_copy: bool,
}

/// nth's own cache root: `$XDG_CACHE_HOME/nth` when set, else
/// `~/.cache/nth` on Unix and `%LOCALAPPDATA%\nth` on Windows.
fn default_cache_root() -> PathBuf {
    if let Some(xdg) = std::env::var_os("XDG_CACHE_HOME") {
        if !xdg.is_empty() {
            return PathBuf::from(xdg).join("nth");
        }
    }
    let home = std::env::var_os("HOME")
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."));
    if cfg!(windows) {
        if let Some(local) = std::env::var_os("LOCALAPPDATA").filter(|value| !value.is_empty()) {
            return PathBuf::from(local).join("nth");
        }
        return home.join(".nth");
    }
    home.join(".cache").join("nth")
}

impl Default for Opts {
    fn default() -> Self {
        let cache = default_cache_root();
        Self {
            where_: None,
            cache,
            registry: None,
            integrity: None,
            resolved: None,
            prefer_offline: false,
            prefer_online: false,
            offline: false,
            before: None,
            full_metadata: false,
            full_read_json: false,
            default_tag: "latest".to_string(),
            node_version: None,
            npm_version: None,
            engine_strict: false,
            force: false,
            user_agent: None,
            headers: Vec::new(),
            fmode: 0o666,
            dmode: 0o777,
            umask: 0,
            allow_git_ignore: false,
            verify_signatures: false,
            verify_attestations: false,
            replace_registry_host: "registry.npmjs.org".to_string(),
            packument_cache: None,
            packument_flights: None,
            manifest_mem_cache: None,
            prefetcher: None,
            warm_limit: None,
            timeout: Duration::from_secs(300),
            fetch: libnthfetch::FetchOpts::default(),
            ignore_scripts: false,
            foreground_scripts: false,
            script_shell: None,
            prefix: None,
            workspaces: None,
            global_ignore_file: None,
            tree: None,
            no_git_rev_cache: false,
            git_shallow: None,
            npm_bin: None,
            npm_install_cmd: None,
            npm_cli_config: None,
            nth_version: None,
            resolution_config: Vec::new(),
            store_copy: false,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    File,
    Directory,
    Git,
    Remote,
    Registry,
}

#[derive(Debug, Clone)]
pub struct Tarball {
    pub data: Vec<u8>,
    pub integrity: Option<String>,
    pub resolved: Option<String>,
    pub from: String,
}

pub struct Fetcher {
    pub spec: Spec,
    pub opts: Opts,
    pub kind: Kind,
    pub resolved: Option<String>,
    pub resolved_sha: String,
    pub integrity: Option<Integrity>,
    pub package: Option<Manifest>,
    pub from: String,
    pub packument_cache: HashMap<String, std::sync::Arc<Value>>,
}

fn map_of(value: &Value) -> Option<Manifest> {
    value.as_object().cloned()
}

impl Fetcher {
    pub fn new(spec: Spec, opts: Opts) -> Result<Self> {
        let kind = match spec.type_ {
            Some(SpecType::File) => Kind::File,
            Some(SpecType::Directory) => Kind::Directory,
            Some(SpecType::Git) => Kind::Git,
            Some(SpecType::Remote) => Kind::Remote,
            Some(SpecType::Version) | Some(SpecType::Range) | Some(SpecType::Tag) => Kind::Registry,
            Some(SpecType::Alias) | None => {
                return Err(PacoteError::Spec("unknown spec type".to_string()))
            }
        };

        // `this.fullMetadata = this.before ? true : !!opts.fullMetadata`
        let mut opts = opts;
        if opts.before.is_some() {
            opts.full_metadata = true;
        }
        if kind == Kind::Git {
            // we never want to compare integrity for git dependencies: npm/rfcs#525
            opts.integrity = None;
        }

        let mut from = if spec.registry == Some(true) {
            format!(
                "{}@{}",
                spec.name.clone().unwrap_or_default(),
                spec.raw_spec.clone().unwrap_or_default()
            )
        } else {
            spec.to_string_js()
        };

        let mut resolved_sha = String::new();
        let mut resolved = opts.resolved.clone();
        if kind == Kind::Git {
            if let Some(hosted) = &spec.hosted {
                if let Some(shortcut) = hosted.shortcut(&libnthhostedgit::FillOpts {
                    no_committish: Some(false),
                    ..Default::default()
                }) {
                    from = shortcut;
                }
            }
            if let Some(committish) = &spec.git_committish {
                if crate::git::is_git_hash(committish) {
                    resolved_sha = committish.clone();
                    resolved = if let Some(hosted) = &spec.hosted {
                        crate::git::repo_url(
                            hosted,
                            &libnthhostedgit::FillOpts {
                                no_committish: Some(false),
                                ..Default::default()
                            },
                        )
                    } else {
                        spec.raw_spec.clone()
                    };
                }
            }
        }

        let integrity = opts
            .integrity
            .as_deref()
            .and_then(|sri| parse(sri, &ParseOpts::default()));

        let mut fetcher = Self {
            spec,
            opts,
            kind,
            resolved,
            resolved_sha,
            integrity,
            package: None,
            from,
            packument_cache: HashMap::new(),
        };
        if fetcher.resolved.is_none() && matches!(fetcher.kind, Kind::File | Kind::Directory) {
            fetcher.resolved = fetcher.spec.fetch_spec.clone();
        }
        Ok(fetcher)
    }

    pub fn integrity_string(&self) -> Option<String> {
        self.integrity.as_ref().map(|i| i.to_string())
    }

    /// Merge `dist.integrity` (or `dist.shasum`) into `this.integrity`.
    ///
    /// JS first refreshes `this.integrity` from the manifest and only fails if
    /// the two have an algorithm in common and disagree; otherwise it merges.
    pub fn apply_dist_integrity(&mut self, dist: &Map<String, Value>) -> Result<()> {
        let dist_integrity = dist
            .get("integrity")
            .and_then(Value::as_str)
            .map(str::to_string)
            .or_else(|| {
                dist.get("shasum")
                    .and_then(Value::as_str)
                    .and_then(|hex| libnthssri::from_hex(hex, "sha1", &ParseOpts::default()))
                    .map(|sri| sri.to_string())
            });
        let Some(dist_sri) = dist_integrity else {
            return Ok(());
        };
        if let Some(current) = self.integrity.clone() {
            if current.matches(&dist_sri, &Default::default()).is_none() {
                let incoming = parse(&dist_sri, &ParseOpts::default());
                for algorithm in current.hashes.keys() {
                    if incoming
                        .as_ref()
                        .is_some_and(|sri| sri.hashes.contains_key(algorithm))
                    {
                        return Err(PacoteError::Integrity {
                            expected: current.to_string(),
                            message: format!(
                                "Integrity checksum failed when using {algorithm}: wanted {current} but got {dist_sri}."
                            ),
                        });
                    }
                }
            }
        }
        let mut merged = self.integrity.clone().unwrap_or_default();
        merged
            .merge(&dist_sri, &ParseOpts::default())
            .map_err(|err| PacoteError::Integrity {
                expected: dist_sri.clone(),
                message: err.message,
            })?;
        self.integrity = Some(merged);
        Ok(())
    }

    pub fn pick_integrity_algorithm(&self) -> String {
        self.integrity
            .as_ref()
            .and_then(|i| i.pick_algorithm(&Default::default(), &[]))
            .unwrap_or_else(|| "sha512".to_string())
    }

    pub async fn resolve(&mut self) -> Result<String> {
        if let Some(resolved) = &self.resolved {
            return Ok(resolved.clone());
        }
        match self.kind {
            Kind::Registry => crate::registry::resolve(self).await,
            Kind::Git => crate::git::resolve(self).await,
            Kind::File | Kind::Directory | Kind::Remote => {
                // Boxed: `manifest` -> `extract` -> `tarball` -> `resolve` is a
                // cycle in the future type even though the runtime path stops
                // at `Kind::Registry` inside `tarball`.
                Box::pin(self.manifest()).await?;
                self.resolved
                    .clone()
                    .ok_or_else(|| PacoteError::Spec("no resolved path or URL".to_string()))
            }
        }
    }

    pub async fn packument(&mut self) -> Result<Value> {
        match self.kind {
            Kind::Registry => crate::registry::packument(self).await,
            Kind::File | Kind::Directory | Kind::Git | Kind::Remote => {
                crate::file::packument(self).await
            }
        }
    }

    pub async fn manifest(&mut self) -> Result<Manifest> {
        if let Some(pkg) = &self.package {
            return Ok(pkg.clone());
        }
        match self.kind {
            Kind::Registry => crate::registry::manifest(self).await,
            Kind::Directory => crate::dir::manifest(self).await,
            Kind::Git => crate::git::manifest(self).await,
            Kind::File | Kind::Remote => crate::file::manifest(self).await,
        }
    }

    /// `tarballStream` with the cache/verify/retry logic from the base class.
    pub async fn tarball(&mut self) -> Result<Tarball> {
        if !self.opts.prefer_online {
            if let (Some(integrity), Some(_resolved)) =
                (self.integrity_string(), self.resolved.clone())
            {
                if let Ok(data) = get::by_digest(
                    &self.opts.cache,
                    &integrity,
                    &get::GetOpts {
                        integrity: None,
                        size: None,
                        memoize: false,
                    },
                ) {
                    return Ok(Tarball {
                        data,
                        integrity: Some(integrity),
                        resolved: self.resolved.clone(),
                        from: self.from.clone(),
                    });
                }
            }
        }

        if self.kind == Kind::Registry && self.resolved.is_none() {
            self.resolve().await?;
        }

        // `promiseRetry(..., { retries: 1, minTimeout: 0, maxTimeout: 0 })`
        let mut last_error = None;
        for attempt in 0..2 {
            let data = match self.kind {
                Kind::File => crate::file::tarball_data(self),
                Kind::Directory => crate::dir::tarball_data(self).await,
                Kind::Git => crate::git::tarball_data(self).await,
                Kind::Remote => crate::remote::tarball_data(self).await,
                Kind::Registry => crate::registry::tarball_data(self).await,
            };
            match data {
                Ok(data) => {
                    if let Some(integrity) = self.integrity_string() {
                        let opts = CheckOpts {
                            error: true,
                            ..Default::default()
                        };
                        match check_data(&data, Some(&integrity), &opts) {
                            Ok(Some(_)) => {}
                            Ok(None) => {
                                return Err(PacoteError::Integrity {
                                    expected: integrity,
                                    message: "integrity check failed".to_string(),
                                })
                            }
                            Err(err) => {
                                if attempt == 0 {
                                    let _ = libnthcacache::rm_content(&self.opts.cache, &integrity);
                                }
                                return Err(PacoteError::Integrity {
                                    expected: integrity,
                                    message: err.message,
                                });
                            }
                        }
                    }

                    // npm records the sha512 of every tarball it reads. For a
                    // local file there is no `dist` metadata, so the hash is
                    // the only source of a lockfile `integrity`.
                    if self.integrity.is_none() {
                        self.integrity = Some(libnthssri::from_data(&data, &["sha512"], &[]));
                    }

                    // FLAG: JS does not cache remote/git fetches in pacote's
                    // cache (`cacheFetches` is false); make-fetch-happen does
                    // it instead. This port writes every fetched body here.
                    let mut stored_integrity = self.integrity_string();
                    if !self.opts.offline {
                        let put_opts = PutOpts {
                            integrity: stored_integrity.clone(),
                            algorithms: vec![self.pick_integrity_algorithm()],
                            // FLAG: keep the tarball content, drop the index
                            // entry's time precision to whole seconds like JS.
                            time: None,
                            ..Default::default()
                        };
                        match put::put(
                            &self.opts.cache,
                            &format!("pacote:tarball:{}", self.from),
                            &data,
                            &put_opts,
                        ) {
                            Ok(integrity) => stored_integrity = Some(integrity.to_string()),
                            Err(_) => {}
                        }
                    }

                    return Ok(Tarball {
                        data,
                        integrity: stored_integrity,
                        resolved: self.resolved.clone(),
                        from: self.from.clone(),
                    });
                }
                Err(err) => {
                    last_error = Some(err);
                    let _ = attempt;
                }
            }
        }
        Err(last_error.unwrap())
    }

    /// `tarballFile(dest)`
    pub async fn tarball_file(&mut self, dest: &Path) -> Result<()> {
        if let Some(dir) = dest.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let tarball = self.tarball().await?;
        std::fs::write(dest, tarball.data)?;
        Ok(())
    }

    /// `extract(dest)` — empties the destination first, then untars.
    pub async fn extract(&mut self, dest: &Path) -> Result<()> {
        let prep_started = crate::timing::start();
        empty_dir(dest)?;
        std::fs::create_dir_all(dest)?;
        crate::timing::add_extract(prep_started);

        // JS uses `this.package` only: the manifest is not read from the
        // destination here. `FileFetcher.extract` chmods bins afterwards.
        let params = crate::store::PlacementParams {
            fmode: self.opts.fmode,
            dmode: self.opts.dmode,
            umask: self.opts.umask,
            allow_git_ignore: self.opts.allow_git_ignore,
            exec_paths: self.package.as_ref().map(bin_paths).unwrap_or_default(),
        };
        let dest_path = dest.to_path_buf();

        // Fast path: a verified, complete extracted store entry. This avoids
        // reading and untarring the tarball cache on WARM/LOCKED runs.
        if let Some(integrity) = self.integrity_string() {
            let key = crate::store::key(&integrity, &params);
            let entry = crate::store::entry_path(&self.opts.cache, &key);
            let mut ready = crate::store::is_valid(&entry, &key);
            if !ready {
                if let Some(prefetcher) = &self.opts.prefetcher {
                    crate::timing::trace(format_args!("extract_wait_start {integrity}"));
                    let waited = prefetcher.wait(&integrity).await;
                    crate::timing::trace(format_args!("extract_wait_done {integrity}"));
                    if waited.is_some() {
                        ready = crate::store::is_valid(&entry, &key);
                    }
                }
            }
            if ready {
                let force_copy = self.opts.store_copy;
                let extract_started = crate::timing::start();
                let result = tokio::task::spawn_blocking(move || {
                    crate::store::place_from_store_opt(&entry, &dest_path, force_copy)
                })
                .await
                .map_err(|e| PacoteError::Package(e.to_string()))?;
                result?;
                crate::timing::add_extract(extract_started);
                return Ok(());
            }
        }

        let dl_started = crate::timing::start();
        let tarball = self.tarball().await?;
        crate::timing::add_download(dl_started);
        let extract_started = crate::timing::start();

        let full_read_json = self.opts.full_read_json;
        let read_unpacked = self.kind == Kind::File && self.package.is_none();
        let dest = dest.to_path_buf();
        let data = tarball.data;
        let store_key = self
            .integrity_string()
            .or_else(|| tarball.integrity.clone())
            .map(|integrity| crate::store::key(&integrity, &params));
        let cache = self.opts.cache.clone();
        let force_copy = self.opts.store_copy;

        // Untarring is CPU-bound (gzip + file writes). Run it on the blocking
        // pool so concurrent extracts really use more than one core.
        tokio::task::spawn_blocking(move || -> Result<()> {
            if let Some(key) = &store_key {
                // Populate the store atomically after sha512 verification,
                // then place files into the destination.
                if let Ok(entry) = crate::store::populate(&data, &cache, key, &params) {
                    crate::store::place_from_store_opt(&entry, &dest, force_copy)?;
                    if read_unpacked {
                        finish_unpacked(&dest, full_read_json);
                    }
                    return Ok(());
                }
            }
            let opts = crate::store::extract_options(&params);
            extract(&data, &dest, opts)?;

            if read_unpacked {
                finish_unpacked(&dest, full_read_json);
            }
            Ok(())
        })
        .await
        .map_err(|e| PacoteError::Package(e.to_string()))??;
        crate::timing::add_extract(extract_started);
        Ok(())
    }

    /// Run package-json prepare or normalize on an unpacked directory.
    pub fn read_package_json(&self, dir: &Path) -> Result<Manifest> {
        crate::fetcher::package_json(self, dir)
    }
}

pub(crate) fn package_json(fetcher: &Fetcher, dir: &Path) -> Result<Manifest> {
    let mut pkg = PackageJson::load(dir, false)?;
    if fetcher.opts.full_read_json {
        pkg.prepare(NormalizeOpts::default())?;
    } else {
        pkg.normalize(NormalizeOpts::default())?;
    }
    pkg.content()
        .cloned()
        .ok_or_else(|| PacoteError::Package("no package.json content".to_string()))
}

fn finish_unpacked(dest: &Path, full_read_json: bool) {
    // `FileFetcher.extract`: read the unpacked manifest and make its bin
    // scripts executable. Best effort, like JS.
    let mut pkg = PackageJson::load(dest, false).ok();
    let manifest = pkg.as_mut().and_then(|pkg| {
        let result = if full_read_json {
            pkg.prepare(NormalizeOpts::default())
        } else {
            pkg.normalize(NormalizeOpts::default())
        };
        result.ok()?;
        pkg.content().cloned()
    });
    if let Some(pkg) = manifest {
        chmod_bins(&pkg, dest);
    }
}

fn empty_dir(dest: &Path) -> Result<()> {
    if !dest.exists() {
        return Ok(());
    }
    let entries = installed_package_contents(dest, &ContentsOpts { depth: 1 });
    for entry in entries {
        if entry.is_dir() {
            let _ = std::fs::remove_dir_all(&entry);
        } else {
            let _ = std::fs::remove_file(&entry);
        }
    }
    Ok(())
}

/// `isPackageBin(manifest, path)` — paths in the unpacked tree have the
/// tarball's `package/` prefix removed by `strip: 1`, so compare the tail.
pub(crate) fn bin_paths(manifest: &Manifest) -> HashSet<String> {
    let mut out = HashSet::new();
    let Some(Value::Object(bin)) = manifest.get("bin") else {
        return out;
    };
    for value in bin.values() {
        if let Some(path) = value.as_str() {
            out.insert(path.trim_start_matches("./").to_string());
        }
    }
    out
}

/// `#exeBins(pkg, dest)` — best effort `mode |= 0o111` on each bin script.
fn chmod_bins(manifest: &Manifest, dest: &Path) {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let Some(Value::Object(bin)) = manifest.get("bin") else {
            return;
        };
        for path in bin.values().filter_map(Value::as_str) {
            let script = dest.join(path);
            if let Ok(metadata) = std::fs::metadata(&script) {
                let mode = metadata.permissions().mode();
                if mode & 0o111 != 0o111 {
                    let mut permissions = metadata.permissions();
                    permissions.set_mode(mode | 0o111);
                    let _ = std::fs::set_permissions(&script, permissions);
                }
            }
        }
    }
    #[cfg(not(unix))]
    {
        let _ = (manifest, dest);
    }
}

pub fn map(value: &Value) -> Option<Manifest> {
    map_of(value)
}
