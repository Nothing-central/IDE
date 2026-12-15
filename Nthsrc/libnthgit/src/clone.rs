// clone.rs
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use tokio::fs;
use url::Url;

use crate::errors::GitError;
use crate::revs::{self, RevDoc, Revs, RevsOpts};
use crate::spawn::{self, SpawnOpts};
use crate::utils::{is_windows, PlatformOpts};

fn shallow_hosts() -> HashSet<&'static str> {
    [
        "github.com",
        "gist.github.com",
        "gitlab.com",
        "bitbucket.com",
        "bitbucket.org",
    ]
    .into_iter()
    .collect()
}

pub async fn clone(
    repo: &str,
    ref_: &str, // defaults to "HEAD" at call site
    target: Option<PathBuf>,
    opts: &CloneOpts,
) -> Result<String, CloneError> {
    let revs = revs::get_revs(repo, &opts.into()).await?;
    let rev_doc = resolve_ref(&revs, ref_, opts);
    let target = target.unwrap_or_else(|| default_target(repo, opts.cwd.as_deref()));
    do_clone(repo, &revs, ref_, rev_doc, &target, opts).await
}

pub struct CloneOpts {
    pub cwd: Option<String>,
    /// git.js `noGitRevCache`
    pub no_git_rev_cache: bool,
    pub git_shallow: Option<bool>, // Option<bool> because JS checks `=== false` vs truthy
    // vs undefined as three distinct states
    pub spec: Option<CloneSpec>,
    // ...spawn-level opts (env, stdio etc.) assumed bundled in here too,
    // passed straight through to spawn::spawn calls
}

pub struct CloneSpec {
    pub git_committish: Option<String>,
    pub git_range: Option<String>,
}

// FLAG: the JS `clone.js` forwards its whole option object to `revs`, `spawn`
// and `isWindows`. The Rust port keeps `CloneOpts` minimal and builds the
// narrower option structs here; fields not modelled by `CloneOpts` get the
// JS defaults (`spawn` env/stdio overrides, git override, retry config).
impl From<&CloneOpts> for SpawnOpts {
    fn from(opts: &CloneOpts) -> Self {
        SpawnOpts {
            allow_replace: false,
            retry: None,
            fetch_retries: None,
            fetch_retry_factor: None,
            fetch_retry_maxtimeout: None,
            fetch_retry_mintimeout: None,
            cwd: opts.cwd.clone(),
            env: None,
            git: None,
        }
    }
}

impl From<&CloneOpts> for PlatformOpts {
    fn from(_opts: &CloneOpts) -> Self {
        PlatformOpts {
            fake_platform: None,
        }
    }
}

impl From<&CloneOpts> for RevsOpts {
    fn from(opts: &CloneOpts) -> Self {
        RevsOpts {
            no_git_rev_cache: opts.no_git_rev_cache,
            spawn_opts: opts.into(),
        }
    }
}

// FLAG: `spawn::SpawnError` and `revs::RevsError` are both aliases of the
// shared `GitError` in this port, so the JS's two error variants collapse into
// one.
#[derive(Debug)]
pub enum CloneError {
    Git(GitError),
    Io(std::io::Error),
}
impl From<GitError> for CloneError {
    fn from(e: GitError) -> Self {
        CloneError::Git(e)
    }
}
impl From<std::io::Error> for CloneError {
    fn from(e: std::io::Error) -> Self {
        CloneError::Io(e)
    }
}

fn maybe_shallow(repo: &str, opts: &CloneOpts) -> bool {
    if let Some(shallow) = opts.git_shallow {
        return shallow;
    }
    let host = Url::parse(repo)
        .ok()
        .and_then(|u| u.host_str().map(String::from));
    match host {
        Some(h) => shallow_hosts().contains(h.as_str()),
        None => false,
    }
}

fn default_target(repo: &str, cwd: Option<&str>) -> PathBuf {
    let cwd = cwd
        .map(PathBuf::from)
        .unwrap_or_else(|| std::env::current_dir().unwrap());
    let stripped = regex_strip_git_suffix(repo);
    let base = Path::new(&stripped).file_name().unwrap_or_default();
    cwd.join(base)
}

fn regex_strip_git_suffix(repo: &str) -> String {
    // JS: repo.replace(/[/\\]?\.git$/, '')
    if let Some(stripped) = repo.strip_suffix(".git") {
        stripped.trim_end_matches(['/', '\\']).to_string()
    } else {
        repo.to_string()
    }
}

async fn do_clone(
    repo: &str,
    revs: &Revs,
    _ref_: &str,
    rev_doc: Option<RevDoc>,
    target: &Path,
    opts: &CloneOpts,
) -> Result<String, CloneError> {
    let rev_doc = match rev_doc {
        None => return unresolved(repo, _ref_, target, opts).await,
        Some(rd) => rd,
    };

    if rev_doc.sha
        == revs
            .refs
            .get("HEAD")
            .map(|r| r.sha.clone())
            .unwrap_or_default()
    {
        return plain(repo, &rev_doc, target, opts).await;
    }
    if matches!(
        rev_doc.rev_type,
        crate::lines_to_revs::RefType::Tag | crate::lines_to_revs::RefType::Branch
    ) {
        return branch(repo, &rev_doc, target, opts).await;
    }
    other(repo, &rev_doc, target, opts).await
}

fn resolve_ref(revs: &Revs, ref_: &str, opts: &CloneOpts) -> Option<RevDoc> {
    let ref_ = opts
        .spec
        .as_ref()
        .and_then(|s| s.git_committish.clone())
        .unwrap_or_else(|| ref_.to_string());

    if let Some(spec) = &opts.spec {
        if let Some(_range) = &spec.git_range {
            // owed: npm-pick-manifest port — picks best matching rev for a semver range
            // against revs.tags. Not ported yet; this branch is a stub.
            return None; // todo!()
        }
    }

    if ref_.is_empty() {
        return revs.refs.get("HEAD").cloned();
    }
    if let Some(r) = revs.refs.get(&ref_) {
        return Some(r.clone());
    }
    if let Some(shas) = revs.shas.get(&ref_) {
        if let Some(first) = shas.first() {
            return revs.refs.get(first).cloned();
        }
    }
    None
}

async fn other(
    repo: &str,
    rev_doc: &RevDoc,
    target: &Path,
    opts: &CloneOpts,
) -> Result<String, CloneError> {
    let shallow = maybe_shallow(repo, opts);
    let mut fetch_origin = vec![
        "fetch".to_string(),
        "origin".to_string(),
        rev_doc.raw_ref.clone(),
    ];
    if shallow {
        fetch_origin.push("--depth=1".to_string());
    }

    let spawn_opts = spawn::SpawnOpts {
        cwd: Some(target.to_string_lossy().to_string()),
        ..opts.into()
    };

    fs::create_dir_all(target).await?;
    spawn::spawn(&["init"], &spawn_opts).await?;
    if is_windows(&opts.into()) {
        spawn::spawn(
            &["config", "--local", "--add", "core.longpaths", "true"],
            &spawn_opts,
        )
        .await?;
    }
    spawn::spawn(&["remote", "add", "origin", repo], &spawn_opts).await?;
    let fetch_args: Vec<&str> = fetch_origin.iter().map(String::as_str).collect();
    spawn::spawn(&fetch_args, &spawn_opts).await?;
    spawn::spawn(&["checkout", &rev_doc.sha], &spawn_opts).await?;
    update_submodules(target, opts).await?;
    Ok(rev_doc.sha.clone())
}

async fn branch(
    repo: &str,
    rev_doc: &RevDoc,
    target: &Path,
    opts: &CloneOpts,
) -> Result<String, CloneError> {
    let mut args = vec![
        "clone".to_string(),
        "-b".to_string(),
        rev_doc.ref_name.clone(),
        repo.to_string(),
        target.to_string_lossy().to_string(),
        "--recurse-submodules".to_string(),
    ];
    if maybe_shallow(repo, opts) {
        args.push("--depth=1".to_string());
    }
    if is_windows(&opts.into()) {
        args.push("--config".to_string());
        args.push("core.longpaths=true".to_string());
    }
    let args_ref: Vec<&str> = args.iter().map(String::as_str).collect();
    spawn::spawn(&args_ref, &opts.into()).await?;
    Ok(rev_doc.sha.clone())
}

async fn plain(
    repo: &str,
    rev_doc: &RevDoc,
    target: &Path,
    opts: &CloneOpts,
) -> Result<String, CloneError> {
    let mut args = vec![
        "clone".to_string(),
        repo.to_string(),
        target.to_string_lossy().to_string(),
        "--recurse-submodules".to_string(),
    ];
    if maybe_shallow(repo, opts) {
        args.push("--depth=1".to_string());
    }
    if is_windows(&opts.into()) {
        args.push("--config".to_string());
        args.push("core.longpaths=true".to_string());
    }
    let args_ref: Vec<&str> = args.iter().map(String::as_str).collect();
    spawn::spawn(&args_ref, &opts.into()).await?;
    Ok(rev_doc.sha.clone())
}

async fn update_submodules(target: &Path, opts: &CloneOpts) -> Result<(), CloneError> {
    let has_submodules = fs::metadata(target.join(".gitmodules")).await.is_ok();
    if !has_submodules {
        return Ok(());
    }
    let spawn_opts = spawn::SpawnOpts {
        cwd: Some(target.to_string_lossy().to_string()),
        ..opts.into()
    };
    spawn::spawn(
        &["submodule", "update", "-q", "--init", "--recursive"],
        &spawn_opts,
    )
    .await?;
    Ok(())
}

async fn unresolved(
    repo: &str,
    ref_: &str,
    target: &Path,
    opts: &CloneOpts,
) -> Result<String, CloneError> {
    let lp: Vec<&str> = if is_windows(&opts.into()) {
        vec!["--config", "core.longpaths=true"]
    } else {
        vec![]
    };

    let target_git = format!("{}/.git", target.to_string_lossy());
    let mut clone_args = vec!["clone", "--mirror", "-q", repo, &target_git];
    clone_args.extend(lp);

    let spawn_opts = spawn::SpawnOpts {
        cwd: Some(target.to_string_lossy().to_string()),
        ..opts.into()
    };

    fs::create_dir_all(target).await?;
    spawn::spawn(&clone_args, &spawn_opts).await?;
    spawn::spawn(&["init"], &spawn_opts).await?;
    spawn::spawn(&["checkout", ref_], &spawn_opts).await?;
    update_submodules(target, opts).await?;
    let out = spawn::spawn(&["rev-parse", "--revs-only", "HEAD"], &spawn_opts).await?;
    Ok(out.stdout.trim().to_string())
}
