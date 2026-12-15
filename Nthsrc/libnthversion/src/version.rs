// version.rs
use crate::commit::{commit, CommitOpts};
use crate::enforce_clean::enforce_clean;
use crate::read_json::PackageJson;
use crate::retrieve_tag::retrieve_tag;
use crate::tag::{tag, TagOpts};
use crate::write_json::write_json;
use libnthgit::is::is;
use libnthgit::spawn::{spawn, SpawnOpts};
use libnthrunscript::{run_script, RunScriptOptions, StdioMode};
use std::collections::HashMap;
use std::path::PathBuf;

#[derive(Debug)]
pub struct VersionError {
    pub message: String,
    pub current: String,
    pub requested: String,
    pub new_version: Option<String>,
}

pub struct VersionArgs {
    pub path: String,
    pub allow_same_version: bool,
    pub git_tag_version: bool,
    pub ignore_scripts: bool,
    pub preid: Option<String>,
    pub pkg: PackageJson,
    pub commit_hooks: Option<bool>,
    pub sign_git_commit: bool,
    pub sign_git_tag: bool,
    pub tag_version_prefix: String,
    pub force: bool,
    pub message: String,
    pub script_shell: Option<String>,
    pub spawn_opts: SpawnOpts,
}

pub async fn version(newversion: &str, mut opts: VersionArgs) -> Result<String, VersionError> {
    let current_raw = opts
        .pkg
        .value
        .get("version")
        .and_then(|v| v.as_str())
        .unwrap_or("0.0.0")
        .to_string();

    let current_clean = coerce_version(&current_raw).unwrap_or_else(|| current_raw.clone());

    let new_v: String = if is_valid_loose(newversion) {
        coerce_version(newversion).ok_or_else(|| VersionError {
            message: format!("Invalid version: {}", newversion),
            current: current_raw.clone(),
            requested: newversion.to_string(),
            new_version: None,
        })?
    } else if newversion == "from-git" {
        retrieve_tag(&opts.spawn_opts)
            .await
            .map_err(|_| VersionError {
                message: "Invalid version: from-git".to_string(),
                current: current_raw.clone(),
                requested: newversion.to_string(),
                new_version: None,
            })?
    } else {
        semver_inc(&current_clean, newversion, opts.preid.as_deref()).ok_or_else(|| {
            VersionError {
                message: format!("Invalid version: {}", newversion),
                current: current_raw.clone(),
                requested: newversion.to_string(),
                new_version: None,
            }
        })?
    };

    if new_v == current_clean && !opts.allow_same_version {
        return Err(VersionError {
            message: "Version not changed".to_string(),
            current: current_raw.clone(),
            requested: newversion.to_string(),
            new_version: Some(new_v),
        });
    }

    let is_git_dir = newversion == "from-git"
        || is(libnthgit::is::IsOpts {
            cwd: PathBuf::from(&opts.path),
        })
        .await;

    let do_git = opts.git_tag_version
        && is_git_dir
        && enforce_clean(opts.force, &opts.spawn_opts)
            .await
            .unwrap_or(false);

    // build shared env for lifecycle scripts
    let mut script_env = HashMap::new();
    script_env.insert("nth_old_version".to_string(), current_raw.clone());
    script_env.insert("nth_new_version".to_string(), new_v.clone());

    if !opts.ignore_scripts {
        run_script(RunScriptOptions {
            event: "preversion".to_string(),
            path: opts.path.clone(),
            pkg: Some(opts.pkg.value.clone()),
            env: script_env.clone(),
            stdio: StdioMode::Inherit,
            script_shell: opts.script_shell.clone(),
            args: vec![],
            cmd: None,
            bin_paths: None,
            node_gyp: None,
            stdio_string: None,
            signal_timeout: 500,
        })
        .await
        .map_err(|e| VersionError {
            message: format!("preversion script failed: {}", e),
            current: current_raw.clone(),
            requested: newversion.to_string(),
            new_version: None,
        })?;
    }

    // update pkg.version in place
    if let serde_json::Value::Object(ref mut map) = opts.pkg.value {
        map.insert(
            "version".to_string(),
            serde_json::Value::String(new_v.clone()),
        );
        map.remove("_id");
    }

    write_json(&format!("{}/package.json", opts.path), opts.pkg.clone())
        .await
        .map_err(|e| VersionError {
            message: format!("failed to write package.json: {}", e),
            current: current_raw.clone(),
            requested: newversion.to_string(),
            new_version: None,
        })?;

    // best-effort lockfile update — swallow all errors, matches JS bare catch {}
    let lock_path = format!("{}/package-lock.json", opts.path);
    let mut lock_updated = false;
    if let Ok(mut lock) = crate::read_json::read_json(&lock_path).await {
        if let serde_json::Value::Object(ref mut map) = lock.value {
            map.insert(
                "version".to_string(),
                serde_json::Value::String(new_v.clone()),
            );
            if let Some(serde_json::Value::Object(packages)) = map.get_mut("packages") {
                if let Some(serde_json::Value::Object(root)) = packages.get_mut("") {
                    root.insert(
                        "version".to_string(),
                        serde_json::Value::String(new_v.clone()),
                    );
                }
            }
        }
        if write_json(&lock_path, lock).await.is_ok() {
            lock_updated = true;
        }
    }

    if !opts.ignore_scripts {
        run_script(RunScriptOptions {
            event: "version".to_string(),
            path: opts.path.clone(),
            pkg: Some(opts.pkg.value.clone()),
            env: script_env.clone(),
            stdio: StdioMode::Inherit,
            script_shell: opts.script_shell.clone(),
            args: vec![],
            cmd: None,
            bin_paths: None,
            node_gyp: None,
            stdio_string: None,
            signal_timeout: 500,
        })
        .await
        .map_err(|e| VersionError {
            message: format!("version script failed: {}", e),
            current: current_raw.clone(),
            requested: newversion.to_string(),
            new_version: None,
        })?;
    }

    if do_git {
        spawn(
            &["add", &format!("{}/package.json", opts.path)],
            &opts.spawn_opts,
        )
        .await
        .map_err(|e| VersionError {
            message: format!("git add package.json failed: {:?}", e),
            current: current_raw.clone(),
            requested: newversion.to_string(),
            new_version: None,
        })?;

        if lock_updated {
            // swallow error — matches JS .catch(() => {})
            let _ = spawn(&["add", &lock_path], &opts.spawn_opts).await;
        }

        commit(
            &new_v,
            &CommitOpts {
                commit_hooks: opts.commit_hooks,
                allow_same_version: opts.allow_same_version,
                sign_git_commit: opts.sign_git_commit,
                message: opts.message.clone(),
            },
            &opts.spawn_opts,
        )
        .await
        .map_err(|e| VersionError {
            message: format!("git commit failed: {:?}", e),
            current: current_raw.clone(),
            requested: newversion.to_string(),
            new_version: None,
        })?;

        tag(
            &new_v,
            &TagOpts {
                sign_git_tag: opts.sign_git_tag,
                allow_same_version: opts.allow_same_version,
                tag_version_prefix: opts.tag_version_prefix.clone(),
                message: opts.message.clone(),
            },
            &opts.spawn_opts,
        )
        .await
        .map_err(|e| VersionError {
            message: format!("git tag failed: {:?}", e),
            current: current_raw.clone(),
            requested: newversion.to_string(),
            new_version: None,
        })?;
    } else {
        eprintln!("verbose version Not tagging: not in a git repo or no git cmd");
    }

    if !opts.ignore_scripts {
        run_script(RunScriptOptions {
            event: "postversion".to_string(),
            path: opts.path.clone(),
            pkg: Some(opts.pkg.value.clone()),
            env: script_env,
            stdio: StdioMode::Inherit,
            script_shell: opts.script_shell.clone(),
            args: vec![],
            cmd: None,
            bin_paths: None,
            node_gyp: None,
            stdio_string: None,
            signal_timeout: 500,
        })
        .await
        .map_err(|e| VersionError {
            message: format!("postversion script failed: {}", e),
            current: current_raw.clone(),
            requested: newversion.to_string(),
            new_version: None,
        })?;
    }

    Ok(new_v)
}

fn coerce_version(s: &str) -> Option<String> {
    // same logic as retrieve_tag.rs — strip non-numeric prefix, pad to x.y.z
    let stripped = s.trim_start_matches(|c: char| !c.is_ascii_digit());
    let first = stripped.split_whitespace().next().unwrap_or("");
    let dots = first.chars().filter(|&c| c == '.').count();
    let padded = match dots {
        0 => format!("{}.0.0", first),
        1 => format!("{}.0", first),
        _ => first.to_string(),
    };
    semver::Version::parse(&padded).ok().map(|v| v.to_string())
}

fn is_valid_loose(s: &str) -> bool {
    coerce_version(s).is_some()
}

fn semver_inc(current: &str, keyword: &str, preid: Option<&str>) -> Option<String> {
    let mut v = semver::Version::parse(current).ok()?;
    match keyword {
        "major" => {
            v.major += 1;
            v.minor = 0;
            v.patch = 0;
            v.pre = semver::Prerelease::EMPTY;
        }
        "minor" => {
            v.minor += 1;
            v.patch = 0;
            v.pre = semver::Prerelease::EMPTY;
        }
        "patch" => {
            v.patch += 1;
            v.pre = semver::Prerelease::EMPTY;
        }
        "premajor" => {
            v.major += 1;
            v.minor = 0;
            v.patch = 0;
            let pre = preid.unwrap_or("0");
            v.pre = semver::Prerelease::new(&format!("{}.0", pre)).ok()?;
        }
        "preminor" => {
            v.minor += 1;
            v.patch = 0;
            let pre = preid.unwrap_or("0");
            v.pre = semver::Prerelease::new(&format!("{}.0", pre)).ok()?;
        }
        "prepatch" => {
            v.patch += 1;
            let pre = preid.unwrap_or("0");
            v.pre = semver::Prerelease::new(&format!("{}.0", pre)).ok()?;
        }
        "prerelease" => {
            if v.pre.is_empty() {
                v.patch += 1;
                let pre = preid.unwrap_or("0");
                v.pre = semver::Prerelease::new(&format!("{}.0", pre)).ok()?;
            } else {
                // bump the last numeric identifier in pre
                let pre_str = v.pre.as_str();
                let mut parts: Vec<String> = pre_str.split('.').map(|s| s.to_string()).collect();
                if let Some(last) = parts.last_mut() {
                    if let Ok(n) = last.parse::<u64>() {
                        *last = (n + 1).to_string();
                    } else {
                        parts.push("0".to_string());
                    }
                }
                v.pre = semver::Prerelease::new(&parts.join(".")).ok()?;
            }
        }
        _ => return None,
    }
    Some(v.to_string())
}
