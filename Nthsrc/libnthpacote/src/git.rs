//! Port of `pacote/lib/git.js`, `pacote/lib/util/add-git-sha.js`, and
//! `pacote/lib/util/npm.js`.

use crate::fetcher::{Fetcher, Manifest, Opts};
use crate::{PacoteError, Result};
use libnthgit::{
    clone as git_clone, revs as git_revs, CloneError, CloneOpts, CloneSpec, GitError, RevDoc,
    RevsOpts, SpawnOpts,
};
use libnthhostedgit::{FillOpts, GitHost};
use libnthnpkgarg::{resolve as npa_resolve, Spec};
use libnthpickmanifest::{pick_manifest, PickOpts};
use serde_json::{json, Map, Value};
use std::path::{Path, PathBuf};

/// `/^[a-f0-9]{40,64}$/`
pub fn is_git_hash(s: &str) -> bool {
    (40..=64).contains(&s.len()) && s.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

fn add_git_plus(url: &str) -> String {
    let stripped = url.trim_start_matches("git+");
    format!("git+{stripped}")
}

/// `repoUrl(hosted, opts)` — prefer ssh unless https has auth or is default.
pub fn repo_url(h: &GitHost, opts: &FillOpts) -> Option<String> {
    let https = h.https(opts);
    let ssh = h.sshurl(opts);
    if let Some(ssh_url) = ssh {
        if !(https.is_some() && (h.auth.is_some() || h.default == "https")) {
            return Some(add_git_plus(&ssh_url));
        }
    }
    https.map(|u| add_git_plus(&u))
}

/// `addGitSha(spec, sha)` — `pacote/lib/util/add-git-sha.js`.
pub fn add_git_sha(spec: &Spec, sha: &str) -> String {
    if let Some(h) = &spec.hosted {
        let opt = FillOpts {
            no_committish: Some(true),
            ..Default::default()
        };
        let base = if h.https(&opt).is_some() && (h.auth.is_some() || h.default == "https") {
            h.https(&opt)
        } else {
            h.shortcut(&opt)
        };
        format!("{}#{sha}", base.unwrap_or_default())
    } else {
        let raw = spec.raw_spec.as_deref().unwrap_or("");
        let base = raw.split('#').next().unwrap_or(raw);
        format!("{base}#{sha}")
    }
}

fn set_resolved_with_sha(fetcher: &mut Fetcher, with_sha: &str) {
    if fetcher.spec.hosted.is_none() {
        fetcher.resolved = Some(with_sha.to_string());
    } else {
        fetcher.resolved = npa_resolve(None, Some(with_sha), None, None)
            .ok()
            .and_then(|spec| spec.hosted)
            .and_then(|h| {
                repo_url(
                    &h,
                    &FillOpts {
                        no_committish: Some(false),
                        ..Default::default()
                    },
                )
            });
    }
}

fn map_git_error(err: GitError) -> PacoteError {
    PacoteError::Git(err.to_string())
}

fn map_clone_error(err: CloneError) -> PacoteError {
    match err {
        CloneError::Git(e) => map_git_error(e),
        CloneError::Io(e) => PacoteError::Io(e),
    }
}

fn is_pathspec_error(err: &GitError) -> bool {
    matches!(err, GitError::Pathspec { .. })
}

fn is_clone_pathspec_error(err: &CloneError) -> bool {
    matches!(err, CloneError::Git(GitError::Pathspec { .. }))
}

fn spawn_opts_from(fetcher: &Fetcher) -> SpawnOpts {
    SpawnOpts {
        allow_replace: false,
        retry: None,
        fetch_retries: None,
        fetch_retry_factor: None,
        fetch_retry_maxtimeout: None,
        fetch_retry_mintimeout: None,
        cwd: fetcher
            .opts
            .where_
            .as_ref()
            .map(|p| p.to_string_lossy().to_string()),
        env: None,
        git: None,
    }
}

fn clone_opts_from(fetcher: &Fetcher) -> CloneOpts {
    CloneOpts {
        cwd: fetcher
            .opts
            .where_
            .as_ref()
            .map(|p| p.to_string_lossy().to_string()),
        no_git_rev_cache: fetcher.opts.no_git_rev_cache,
        git_shallow: fetcher.opts.git_shallow,
        spec: Some(CloneSpec {
            git_committish: fetcher.spec.git_committish.clone(),
            git_range: fetcher.spec.git_range.clone(),
        }),
    }
}

pub async fn resolve(fetcher: &mut Fetcher) -> Result<String> {
    if let Some(resolved) = &fetcher.resolved {
        return Ok(resolved.clone());
    }
    if let Some(h) = fetcher.spec.hosted.clone() {
        resolved_from_hosted(fetcher, &h).await
    } else {
        let remote = fetcher.spec.fetch_spec.clone().unwrap_or_default();
        resolved_from_repo(fetcher, &remote).await
    }
}

async fn resolved_from_hosted(fetcher: &mut Fetcher, hosted: &GitHost) -> Result<String> {
    let https = hosted.https(&FillOpts::default()).unwrap_or_default();
    match resolved_from_repo_inner(fetcher, &https).await {
        Ok(res) => Ok(res),
        Err(RepoErr::Git(e)) if is_pathspec_error(&e) => Err(map_git_error(e)),
        Err(first_err) => {
            let ssh = hosted.sshurl(&FillOpts::default());
            if let Some(ssh_url) = ssh {
                if hosted.auth.is_none() {
                    return resolved_from_repo(fetcher, &ssh_url).await;
                }
            }
            Err(first_err.into_pacote())
        }
    }
}

enum RepoErr {
    Git(GitError),
    Other(PacoteError),
}

impl RepoErr {
    fn into_pacote(self) -> PacoteError {
        match self {
            RepoErr::Git(e) => map_git_error(e),
            RepoErr::Other(e) => e,
        }
    }
}

async fn resolved_from_repo(fetcher: &mut Fetcher, git_remote: &str) -> Result<String> {
    resolved_from_repo_inner(fetcher, git_remote)
        .await
        .map_err(RepoErr::into_pacote)
}

async fn resolved_from_repo_inner(
    fetcher: &mut Fetcher,
    git_remote: &str,
) -> std::result::Result<String, RepoErr> {
    if git_remote.is_empty() {
        return Err(RepoErr::Other(PacoteError::Spec(format!(
            "No git url for {}",
            fetcher.spec.raw
        ))));
    }

    let revs_opts = RevsOpts {
        no_git_rev_cache: fetcher.opts.no_git_rev_cache,
        spawn_opts: spawn_opts_from(fetcher),
    };
    let remote_refs = git_revs(git_remote, &revs_opts)
        .await
        .map_err(RepoErr::Git)?;

    let rev_doc: Option<RevDoc> = if let Some(git_range) = &fetcher.spec.git_range {
        let mut versions = Map::new();
        for (ver, doc) in &remote_refs.versions {
            versions.insert(
                ver.clone(),
                json!({
                    "sha": doc.sha,
                    "ref": doc.ref_name,
                    "rawRef": doc.raw_ref,
                }),
            );
        }
        let mut packument = Map::new();
        packument.insert("versions".to_string(), Value::Object(versions));
        packument.insert(
            "dist-tags".to_string(),
            serde_json::to_value(&remote_refs.dist_tags).unwrap_or(Value::Object(Map::new())),
        );
        if let Some(name) = &fetcher.spec.name {
            packument.insert("name".to_string(), Value::String(name.clone()));
        }
        let picked = pick_manifest(
            &packument,
            Some(git_range),
            &PickOpts {
                default_tag: fetcher.opts.default_tag.clone(),
                before: fetcher.opts.before.clone(),
                ..Default::default()
            },
        )
        .map_err(|e| RepoErr::Other(PacoteError::Pick(e)))?;
        picked.get("sha").and_then(Value::as_str).map(|sha| RevDoc {
            sha: sha.to_string(),
            ref_name: picked
                .get("ref")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_string(),
            raw_ref: picked
                .get("rawRef")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_string(),
            rev_type: libnthgit::RefType::Tag,
        })
    } else if let Some(committish) = &fetcher.spec.git_committish {
        remote_refs.refs.get(committish).cloned().or_else(|| {
            remote_refs
                .shas
                .get(committish)
                .and_then(|refs| refs.first())
                .and_then(|r| remote_refs.refs.get(r))
                .cloned()
        })
    } else {
        remote_refs.refs.get("HEAD").cloned()
    };

    let Some(doc) = rev_doc.filter(|d| !d.sha.is_empty()) else {
        // Things like `HEAD~3` aren't in `ls-remote`; clone to resolve.
        return clone_dir(fetcher, true, |f, _dir| {
            Box::pin(async move {
                f.resolved
                    .clone()
                    .ok_or_else(|| PacoteError::Spec("git clone did not resolve".to_string()))
            })
        })
        .await
        .map_err(RepoErr::Other);
    };

    fetcher.resolved_sha = doc.sha.clone();
    let with_sha = add_git_sha(&fetcher.spec, &doc.sha);
    set_resolved_with_sha(fetcher, &with_sha);
    fetcher.resolved.clone().ok_or_else(|| {
        RepoErr::Other(PacoteError::Spec(
            "git spec has no resolved url".to_string(),
        ))
    })
}

fn subdir_path(tmp: &Path, git_subdir: Option<&str>) -> PathBuf {
    match git_subdir {
        Some(sub) if !sub.is_empty() => {
            let trimmed = sub.trim_start_matches('/');
            tmp.join(trimmed)
        }
        _ => tmp.to_path_buf(),
    }
}

fn make_tmp_dir(cache: &Path) -> Result<tempfile::TempDir> {
    let tmp_root = cache.join("tmp");
    if std::fs::create_dir_all(&tmp_root).is_ok() {
        if let Ok(dir) = tempfile::Builder::new()
            .prefix("git-clone-")
            .tempdir_in(&tmp_root)
        {
            return Ok(dir);
        }
    }
    Ok(tempfile::Builder::new().prefix("git-clone-").tempdir()?)
}

fn is_tarball_fallback_error(err: &PacoteError) -> bool {
    match err {
        PacoteError::Fetch(libnthfetch::FetchError::Http(e)) => e.status_code >= 400,
        PacoteError::Http { code, .. } => code
            .trim_start_matches('E')
            .parse::<u16>()
            .is_ok_and(|s| s >= 400),
        // Non-tarball response (e.g. HTML sign-in page with 200) fails untar with Io.
        PacoteError::Io(_) => true,
        _ => false,
    }
}

fn clone_dir<'a, F, T>(
    fetcher: &'a mut Fetcher,
    tarball_ok: bool,
    handler: F,
) -> std::pin::Pin<Box<dyn std::future::Future<Output = Result<T>> + 'a>>
where
    F: FnOnce(
            &'a mut Fetcher,
            PathBuf,
        ) -> std::pin::Pin<Box<dyn std::future::Future<Output = Result<T>> + 'a>>
        + 'a,
{
    Box::pin(async move {
        let tmp = make_tmp_dir(&fetcher.opts.cache)?;
        let h = fetcher.spec.hosted.clone();
        let no_committish_false = FillOpts {
            no_committish: Some(false),
            ..Default::default()
        };

        let can_tarball = tarball_ok
            && h.as_ref().is_some_and(|host| {
                fetcher.resolved.as_deref() == repo_url(host, &no_committish_false).as_deref()
                    && host.tarball(&no_committish_false).is_some()
            });

        if can_tarball {
            if let Some(tarball_url) = h
                .as_ref()
                .and_then(|host| host.tarball(&no_committish_false))
            {
                let mut remote_opts = Opts {
                    allow_git_ignore: true,
                    resolved: fetcher.resolved.clone(),
                    integrity: None,
                    ..fetcher.opts.clone()
                };
                remote_opts.integrity = None;
                if let Ok(parsed) = npa_resolve(None, Some(&tarball_url), None, None) {
                    if let Ok(mut remote) = Fetcher::new(parsed, remote_opts) {
                        crate::remote::prepare(&mut remote);
                        match remote.extract(tmp.path()).await {
                            Ok(()) => {
                                let target =
                                    subdir_path(tmp.path(), fetcher.spec.git_subdir.as_deref());
                                return handler(fetcher, target).await;
                            }
                            Err(err) if is_tarball_fallback_error(&err) => {
                                drop(tmp);
                                return clone_dir(fetcher, false, handler).await;
                            }
                            Err(err) => return Err(err),
                        }
                    }
                }
            }
        }

        let ref_ = if !fetcher.resolved_sha.is_empty() {
            fetcher.resolved_sha.clone()
        } else {
            fetcher
                .spec
                .git_committish
                .clone()
                .unwrap_or_else(|| "HEAD".to_string())
        };
        let clone_opts = clone_opts_from(fetcher);

        let sha = match &h {
            Some(hosted) => clone_hosted(hosted, &ref_, tmp.path(), &clone_opts).await?,
            None => {
                let remote = fetcher.spec.fetch_spec.clone().unwrap_or_default();
                git_clone(&remote, &ref_, Some(tmp.path().to_path_buf()), &clone_opts)
                    .await
                    .map_err(map_clone_error)?
            }
        };

        if !fetcher.resolved_sha.is_empty() && fetcher.resolved_sha != sha {
            return Err(PacoteError::Git(format!(
                "EGITCHECKOUT Commit mismatch: expected SHA {} and cloned HEAD {sha}",
                fetcher.resolved_sha
            )));
        }
        fetcher.resolved_sha = sha.clone();
        if fetcher.resolved.is_none() {
            let with_sha = add_git_sha(&fetcher.spec, &sha);
            set_resolved_with_sha(fetcher, &with_sha);
        }

        let target = subdir_path(tmp.path(), fetcher.spec.git_subdir.as_deref());
        handler(fetcher, target).await
    })
}

async fn clone_hosted(
    hosted: &GitHost,
    ref_: &str,
    tmp: &Path,
    opts: &CloneOpts,
) -> Result<String> {
    let no_comm = FillOpts {
        no_committish: Some(true),
        ..Default::default()
    };
    let https = hosted.https(&no_comm).unwrap_or_default();
    match git_clone(&https, ref_, Some(tmp.to_path_buf()), opts).await {
        Ok(sha) => Ok(sha),
        Err(err) if is_clone_pathspec_error(&err) => Err(map_clone_error(err)),
        Err(first_err) => {
            if let Some(ssh) = hosted.sshurl(&no_comm) {
                if hosted.auth.is_none() {
                    return git_clone(&ssh, ref_, Some(tmp.to_path_buf()), opts)
                        .await
                        .map_err(map_clone_error);
                }
            }
            Err(map_clone_error(first_err))
        }
    }
}

/// Locate the nth binary used to prepare git dependencies. Prefer `NTH_BIN`,
/// then an `nth` sibling of the current executable. Never falls back to npm.
fn nth_installer() -> Result<PathBuf> {
    if let Some(bin) = std::env::var_os("NTH_BIN").filter(|value| !value.is_empty()) {
        return Ok(PathBuf::from(bin));
    }
    let exe = std::env::current_exe().map_err(|err| {
        PacoteError::Git(format!("cannot locate nth binary for git prepare: {err}"))
    })?;
    let name = exe.file_name().and_then(|name| name.to_str()).unwrap_or("");
    if name == "nth" || name == "nth.exe" {
        return Ok(exe);
    }
    let sibling = exe.with_file_name(if cfg!(windows) { "nth.exe" } else { "nth" });
    if sibling.is_file() {
        return Ok(sibling);
    }
    Err(PacoteError::Git(
        "git dependency preparation needs the nth binary; set NTH_BIN to its path".to_string(),
    ))
}

fn default_npm_cli_config(opts: &Opts) -> Vec<String> {
    let cache_dir = opts
        .cache
        .parent()
        .unwrap_or(&opts.cache)
        .to_string_lossy()
        .to_string();
    let mut cfg = vec![
        format!("--cache={cache_dir}"),
        format!("--prefer-offline={}", opts.prefer_offline),
        format!("--prefer-online={}", opts.prefer_online),
        format!("--offline={}", opts.offline),
    ];
    if let Some(before) = &opts.before {
        cfg.push(format!("--before={before}"));
    }
    cfg.extend([
        "--no-progress".to_string(),
        "--no-save".to_string(),
        "--no-audit".to_string(),
        "--include=dev".to_string(),
        "--include=peer".to_string(),
        "--include=optional".to_string(),
        "--no-package-lock-only".to_string(),
        "--no-dry-run".to_string(),
        "--global=false".to_string(),
    ]);
    cfg
}

async fn prepare_dir(fetcher: &Fetcher, dir: &Path) -> Result<()> {
    let mani = fetcher.read_package_json(dir)?;
    let has_workspaces = mani.contains_key("workspaces");
    let has_scripts = mani
        .get("scripts")
        .and_then(Value::as_object)
        .is_some_and(|s| {
            [
                "postinstall",
                "build",
                "preinstall",
                "install",
                "prepack",
                "prepare",
            ]
            .iter()
            .any(|k| s.get(*k).and_then(Value::as_str).is_some())
        });

    if !has_workspaces && !has_scripts {
        return Ok(());
    }
    if fetcher.opts.ignore_scripts {
        return Ok(());
    }

    let resolved = fetcher.resolved.clone().unwrap_or_default();
    let prev = std::env::var("_PACOTE_NO_PREPARE_").unwrap_or_default();
    let mut seen: Vec<&str> = if prev.is_empty() {
        Vec::new()
    } else {
        prev.split('\n').collect()
    };
    if seen.iter().any(|entry| *entry == resolved) {
        return Ok(());
    }
    seen.push(&resolved);
    let next_no_prepare = seen.join("\n");

    // Git dependencies with prepare scripts or workspaces need a package
    // install in the checkout. Run nth itself (never npm). `npm_bin` is kept as
    // an override, but it must point at an nth-compatible binary.
    let installer = match fetcher.opts.npm_bin.as_deref() {
        Some(bin) => PathBuf::from(bin),
        None => nth_installer()?,
    };
    let install_cmd = fetcher
        .opts
        .npm_install_cmd
        .clone()
        .unwrap_or_else(|| vec!["install".to_string(), "--force".to_string()]);
    let cli_cfg = fetcher
        .opts
        .npm_cli_config
        .clone()
        .unwrap_or_else(|| default_npm_cli_config(&fetcher.opts));

    let mut args = install_cmd;
    args.extend(cli_cfg);

    let status = tokio::process::Command::new(&installer)
        .args(&args)
        .current_dir(dir)
        .env("_PACOTE_NO_PREPARE_", next_no_prepare)
        .status()
        .await?;
    if !status.success() {
        return Err(PacoteError::Git(format!(
            "git dep preparation failed (exit status: {status})"
        )));
    }
    Ok(())
}

pub async fn tarball_data(fetcher: &mut Fetcher) -> Result<Vec<u8>> {
    clone_dir(fetcher, true, |f, dir| {
        Box::pin(async move {
            prepare_dir(f, &dir).await?;
            let dir_spec = format!("file:{}", dir.display());
            let parsed = npa_resolve(None, Some(&dir_spec), None, None)
                .map_err(|e| PacoteError::Spec(format!("{e:?}")))?;
            let mut dir_opts = f.opts.clone();
            dir_opts.resolved = None;
            dir_opts.integrity = None;
            let mut dir_fetcher = Fetcher::new(parsed, dir_opts)?;
            crate::dir::tarball_data(&mut dir_fetcher).await
        })
    })
    .await
}

pub async fn manifest(fetcher: &mut Fetcher) -> Result<Manifest> {
    if let Some(pkg) = &fetcher.package {
        return Ok(pkg.clone());
    }
    if fetcher.spec.hosted.is_some() && fetcher.resolved.is_some() {
        return crate::file::manifest(fetcher).await;
    }
    clone_dir(fetcher, true, |f, dir| {
        Box::pin(async move {
            let mut pkg = f.read_package_json(&dir)?;
            pkg.insert(
                "_resolved".to_string(),
                f.resolved.clone().map(Value::String).unwrap_or(Value::Null),
            );
            pkg.insert("_from".to_string(), Value::String(f.from.clone()));
            f.package = Some(pkg.clone());
            Ok(pkg)
        })
    })
    .await
}
