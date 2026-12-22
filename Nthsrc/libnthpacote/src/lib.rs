//! Port of `pacote/lib/index.js` and the fetchers
//! (`fetcher.js`, `file.js`, `dir.js`, `git.js`, `remote.js`, `registry.js`).

pub mod dir;
pub mod fetcher;
pub mod file;
pub mod git;
pub mod prefetch;
pub mod registry;
pub mod remote;
pub mod store;
pub mod timing;

use fetcher::{Fetcher, Manifest, Opts};
use serde_json::Value;
use std::path::Path;

pub use fetcher::Tarball;

#[derive(Debug)]
pub enum PacoteError {
    Io(std::io::Error),
    Json(String),
    Fetch(libnthfetch::FetchError),
    Cache(libnthcacache::Error),
    Pkg(libnthpackagejson::PkgError),
    Pick(libnthpickmanifest::PickError),
    Integrity { expected: String, message: String },
    ManifestMismatch(String),
    Http { code: String, message: String },
    Spec(String),
    Package(String),
    Git(String),
    NotPorted(&'static str),
    Arborist(&'static str),
    NotImplemented(&'static str),
}

impl std::fmt::Display for PacoteError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            PacoteError::Io(e) => write!(f, "{e}"),
            PacoteError::Json(e) => write!(f, "{e}"),
            PacoteError::Fetch(e) => write!(f, "{e}"),
            PacoteError::Cache(e) => write!(f, "{e}"),
            PacoteError::Pkg(e) => write!(f, "{e}"),
            PacoteError::Pick(e) => write!(f, "{e}"),
            PacoteError::Integrity { expected, message } => {
                write!(f, "integrity {expected}: {message}")
            }
            PacoteError::ManifestMismatch(m) => write!(f, "{m}"),
            PacoteError::Http { code, message } => write!(f, "{code} {message}"),
            PacoteError::Spec(m) => write!(f, "{m}"),
            PacoteError::Package(m) => write!(f, "{m}"),
            PacoteError::Git(m) => write!(f, "{m}"),
            PacoteError::NotPorted(m) => write!(f, "not ported: {m}"),
            PacoteError::Arborist(m) => write!(f, "needs Arborist: {m}"),
            PacoteError::NotImplemented(m) => write!(f, "not implemented in this fetcher: {m}"),
        }
    }
}

impl std::error::Error for PacoteError {}

impl From<std::io::Error> for PacoteError {
    fn from(e: std::io::Error) -> Self {
        PacoteError::Io(e)
    }
}
impl From<libnthfetch::FetchError> for PacoteError {
    fn from(e: libnthfetch::FetchError) -> Self {
        PacoteError::Fetch(e)
    }
}
impl From<libnthcacache::Error> for PacoteError {
    fn from(e: libnthcacache::Error) -> Self {
        PacoteError::Cache(e)
    }
}
impl From<libnthpackagejson::PkgError> for PacoteError {
    fn from(e: libnthpackagejson::PkgError) -> Self {
        PacoteError::Pkg(e)
    }
}
impl From<libnthpickmanifest::PickError> for PacoteError {
    fn from(e: libnthpickmanifest::PickError) -> Self {
        PacoteError::Pick(e)
    }
}

pub type Result<T> = std::result::Result<T, PacoteError>;

/// `get(spec, opts)` — turns a spec string into the matching fetcher.
pub fn get(spec: &str, opts: Opts) -> Result<Fetcher> {
    // JS: `npa(arg)` — the whole string is the raw argument, so `name@spec`
    // splits into a name and a spec here, not in the registry parser.
    let parsed = libnthnpkgarg::npa(spec, opts.where_.as_deref())
        .map_err(|e| PacoteError::Spec(e.message))?;
    // `new RegistryFetcher(spec.subSpec || spec, opts)` for aliases.
    let parsed = match parsed.type_ {
        Some(libnthnpkgarg::SpecType::Alias) => *parsed
            .sub_spec
            .clone()
            .ok_or_else(|| PacoteError::Spec("alias spec has no sub spec".to_string()))?,
        _ => parsed,
    };
    let mut fetcher = Fetcher::new(parsed, opts)?;
    if fetcher.kind == fetcher::Kind::Remote {
        remote::prepare(&mut fetcher);
    }
    Ok(fetcher)
}

pub async fn resolve(spec: &str, opts: Opts) -> Result<String> {
    get(spec, opts)?.resolve().await
}

pub async fn manifest(spec: &str, opts: Opts) -> Result<Manifest> {
    get(spec, opts)?.manifest().await
}

pub async fn packument(spec: &str, opts: Opts) -> Result<Value> {
    get(spec, opts)?.packument().await
}

pub async fn tarball(spec: &str, opts: Opts) -> Result<Tarball> {
    get(spec, opts)?.tarball().await
}

pub async fn tarball_file(spec: &str, dest: &Path, opts: Opts) -> Result<()> {
    get(spec, opts)?.tarball_file(dest).await
}

pub async fn extract(spec: &str, dest: &Path, opts: Opts) -> Result<()> {
    get(spec, opts)?.extract(dest).await
}

/// Speculatively resolve a registry manifest in the background, throttled by
/// `opts.warm_limit`. Used to pipeline metadata fetches across resolve waves
/// without changing placement order.
pub fn warm_manifest(spec: String, opts: Opts) {
    tokio::spawn(async move {
        let limit = opts.warm_limit.clone();
        let _permit = match limit {
            Some(sem) => match sem.acquire_owned().await {
                Ok(permit) => Some(permit),
                Err(_) => return,
            },
            None => return,
        };
        let Ok(mut fetcher) = get(&spec, opts.clone()) else {
            return;
        };
        if fetcher.kind != fetcher::Kind::Registry {
            return;
        }
        let Ok(manifest) = registry::manifest(&mut fetcher).await else {
            return;
        };
        if let Some(prefetcher) = &opts.prefetcher {
            if libnthinstallchecks::check_platform(
                &manifest,
                false,
                &libnthinstallchecks::PlatformEnv::default(),
            )
            .is_err()
            {
                return;
            }
            let Some(resolved) = manifest.get("_resolved").and_then(Value::as_str) else {
                return;
            };
            let Some(integrity) = manifest.get("_integrity").and_then(Value::as_str) else {
                return;
            };
            if resolved.starts_with("https://") || resolved.starts_with("http://") {
                prefetcher.schedule(
                    &opts,
                    spec,
                    resolved.to_string(),
                    integrity.to_string(),
                );
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use libnthnpkgarg::resolve as npa_resolve;
    use libnthtar::CreateOptions;

    fn fixture_tarball() -> (tempfile::TempDir, Vec<u8>) {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join("package.json"),
            r#"{"name":"fixture","version":"1.0.0","bin":{"fixture":"cli.js"}}"#,
        )
        .unwrap();
        std::fs::write(dir.path().join("index.js"), "module.exports = 1\n").unwrap();
        std::fs::write(dir.path().join("cli.js"), "#!/usr/bin/env node\n").unwrap();
        let mut create = CreateOptions::portable(dir.path());
        create.exec_paths.insert("cli.js".to_string());
        let data = libnthtar::create(
            &create,
            &[
                "package.json".to_string(),
                "index.js".to_string(),
                "cli.js".to_string(),
            ],
        )
        .unwrap();
        (dir, data)
    }

    #[test]
    fn verification_is_off_by_default_like_npm() {
        // npm only passes `verifySignatures`/`verifyAttestations` from
        // `npm audit signatures`. A normal fetch must not verify, and must
        // not fail on manifests that carry signatures or attestations.
        let opts = Opts::default();
        assert!(!opts.verify_signatures);
        assert!(!opts.verify_attestations);
    }

    #[tokio::test]
    async fn file_fetcher_manifest_and_extract() {
        let (_src, data) = fixture_tarball();
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("fixture.tgz");
        std::fs::write(&file, &data).unwrap();

        let mut opts = Opts::default();
        opts.cache = dir.path().join("cache");
        opts.verify_attestations = false;

        let mani = manifest(file.to_str().unwrap(), opts.clone())
            .await
            .unwrap();
        assert_eq!(mani["name"], "fixture");
        assert_eq!(mani["version"], "1.0.0");

        let dest = dir.path().join("unpacked");
        extract(file.to_str().unwrap(), &dest, opts).await.unwrap();
        assert_eq!(
            std::fs::read_to_string(dest.join("index.js")).unwrap(),
            "module.exports = 1\n"
        );
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(dest.join("cli.js"))
                .unwrap()
                .permissions()
                .mode();
            assert_eq!(mode & 0o111, 0o111);
        }
    }

    #[tokio::test]
    async fn file_packument_is_built_from_manifest() {
        let (_src, data) = fixture_tarball();
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("fixture.tgz");
        std::fs::write(&file, &data).unwrap();
        let mut opts = Opts::default();
        opts.cache = dir.path().join("cache");

        let packument = packument(file.to_str().unwrap(), opts.clone())
            .await
            .unwrap();
        assert_eq!(packument["name"], "fixture");
        assert_eq!(packument["dist-tags"]["latest"], "1.0.0");
        assert_eq!(
            packument["versions"]["1.0.0"]["dist"]["tarball"],
            format!("file:{}", file.display())
        );
        // `{ ...mani }` keeps the other manifest fields at the top level.
        assert_eq!(packument["versions"]["1.0.0"]["name"], "fixture");
    }

    #[tokio::test]
    async fn extract_twice_empties_destination() {
        let (_src, data) = fixture_tarball();
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("fixture.tgz");
        std::fs::write(&file, &data).unwrap();
        let dest = dir.path().join("unpacked");
        std::fs::create_dir_all(&dest).unwrap();
        std::fs::write(dest.join("stale.txt"), "old").unwrap();

        let mut opts = Opts::default();
        opts.cache = dir.path().join("cache");
        extract(file.to_str().unwrap(), &dest, opts).await.unwrap();
        assert!(!dest.join("stale.txt").exists());
    }

    #[tokio::test]
    async fn dir_fetcher_manifest_packument_extract_and_strip_patches() {
        let dir = tempfile::tempdir().unwrap();
        let pkg_dir = dir.path().join("pkg");
        std::fs::create_dir_all(&pkg_dir).unwrap();
        std::fs::write(
            pkg_dir.join("package.json"),
            r#"{"name":"dir-pkg","version":"1.2.3","bin":{"dir-cli":"cli.js"},"patchedDependencies":{"foo":"patches/foo.patch"}}"#,
        )
        .unwrap();
        std::fs::write(pkg_dir.join("index.js"), "module.exports = 42\n").unwrap();
        std::fs::write(pkg_dir.join("cli.js"), "#!/usr/bin/env node\n").unwrap();
        std::fs::write(pkg_dir.join(".npmignore"), "secret.txt\n").unwrap();
        std::fs::write(pkg_dir.join("secret.txt"), "do not pack\n").unwrap();

        let mut opts = Opts::default();
        opts.cache = dir.path().join("cache");

        let spec = format!("file:{}", pkg_dir.display());
        let mani = manifest(&spec, opts.clone()).await.unwrap();
        assert_eq!(mani["name"], "dir-pkg");
        assert_eq!(mani["version"], "1.2.3");
        assert_eq!(mani["_resolved"], pkg_dir.to_string_lossy().as_ref());

        let pack = packument(&spec, opts.clone()).await.unwrap();
        assert_eq!(pack["dist-tags"]["latest"], "1.2.3");
        assert_eq!(pack["versions"]["1.2.3"]["name"], "dir-pkg");

        let dest = dir.path().join("unpacked");
        extract(&spec, &dest, opts).await.unwrap();
        assert_eq!(
            std::fs::read_to_string(dest.join("index.js")).unwrap(),
            "module.exports = 42\n"
        );
        assert!(!dest.join("secret.txt").exists());

        let packed_pkg: Value =
            serde_json::from_str(&std::fs::read_to_string(dest.join("package.json")).unwrap())
                .unwrap();
        assert!(packed_pkg.get("patchedDependencies").is_none());

        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(dest.join("cli.js"))
                .unwrap()
                .permissions()
                .mode();
            assert_eq!(mode & 0o111, 0o111);
        }
    }

    #[tokio::test]
    async fn dir_fetcher_runs_prepare_unless_ignored() {
        let dir = tempfile::tempdir().unwrap();
        let pkg_dir = dir.path().join("pkg");
        std::fs::create_dir_all(&pkg_dir).unwrap();
        std::fs::write(
            pkg_dir.join("package.json"),
            r#"{"name":"prep-pkg","version":"1.0.0","scripts":{"prepare":"echo built > built.txt"}}"#,
        )
        .unwrap();
        std::fs::write(pkg_dir.join("index.js"), "module.exports = 1\n").unwrap();

        let spec = format!("file:{}", pkg_dir.display());

        let mut ignored_opts = Opts::default();
        ignored_opts.cache = dir.path().join("cache-ignored");
        ignored_opts.ignore_scripts = true;
        let dest_ignored = dir.path().join("unpacked-ignored");
        extract(&spec, &dest_ignored, ignored_opts).await.unwrap();
        assert!(!pkg_dir.join("built.txt").exists());
        assert!(!dest_ignored.join("built.txt").exists());

        let mut opts = Opts::default();
        opts.cache = dir.path().join("cache");
        let dest = dir.path().join("unpacked");
        extract(&spec, &dest, opts).await.unwrap();
        assert!(dest.join("built.txt").exists());
    }

    #[test]
    fn git_helpers_add_git_sha_and_repo_url() {
        assert!(git::is_git_hash(&"a".repeat(40)));
        assert!(git::is_git_hash(&"0123456789abcdef".repeat(4)));
        assert!(!git::is_git_hash("not-a-sha"));
        assert!(!git::is_git_hash(&"a".repeat(39)));

        let hosted = npa_resolve(None, Some("github:npm/cli#main"), None, None).unwrap();
        assert_eq!(
            git::add_git_sha(&hosted, "1234567890abcdef1234567890abcdef12345678"),
            "github:npm/cli#1234567890abcdef1234567890abcdef12345678"
        );
        let h = hosted.hosted.as_ref().unwrap();
        let url = git::repo_url(
            h,
            &libnthhostedgit::FillOpts {
                no_committish: Some(false),
                ..Default::default()
            },
        )
        .unwrap();
        assert!(url.starts_with("git+"));

        let plain = npa_resolve(
            None,
            Some("git+https://example.com/repo.git#v1.0.0"),
            None,
            None,
        )
        .unwrap();
        assert_eq!(
            git::add_git_sha(&plain, "deadbeef"),
            "git+https://example.com/repo.git#deadbeef"
        );
    }

    #[tokio::test]
    async fn git_fetcher_local_repo_resolve_manifest_and_extract() {
        let dir = tempfile::tempdir().unwrap();
        let repo_dir = dir.path().join("repo");
        std::fs::create_dir_all(&repo_dir).unwrap();

        let run_git = |args: &[&str]| {
            let status = std::process::Command::new("git")
                .args(args)
                .current_dir(&repo_dir)
                .status()
                .unwrap();
            assert!(status.success(), "git {args:?} failed");
        };

        run_git(&["init", "-b", "main"]);
        run_git(&["config", "user.email", "test@example.com"]);
        run_git(&["config", "user.name", "Test"]);
        std::fs::write(
            repo_dir.join("package.json"),
            r#"{"name":"git-pkg","version":"1.0.0"}"#,
        )
        .unwrap();
        std::fs::write(repo_dir.join("index.js"), "module.exports = 'git'\n").unwrap();
        run_git(&["add", "."]);
        run_git(&["commit", "-m", "init"]);
        run_git(&["tag", "v1.0.0"]);

        let sha_out = std::process::Command::new("git")
            .args(["rev-parse", "HEAD"])
            .current_dir(&repo_dir)
            .output()
            .unwrap();
        let sha = String::from_utf8(sha_out.stdout)
            .unwrap()
            .trim()
            .to_string();

        let spec = format!("git+file://{}#v1.0.0", repo_dir.display());
        let mut opts = Opts::default();
        opts.cache = dir.path().join("cache");

        let resolved = resolve(&spec, opts.clone()).await.unwrap();
        assert_eq!(resolved, format!("git+file://{}#{sha}", repo_dir.display()));

        let mani = manifest(&spec, opts.clone()).await.unwrap();
        assert_eq!(mani["name"], "git-pkg");
        assert_eq!(mani["version"], "1.0.0");

        let dest = dir.path().join("unpacked");
        extract(&spec, &dest, opts).await.unwrap();
        assert_eq!(
            std::fs::read_to_string(dest.join("index.js")).unwrap(),
            "module.exports = 'git'\n"
        );
    }
}
