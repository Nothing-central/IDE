// lib.rs
mod commit;
mod enforce_clean;
mod read_json;
mod retrieve_tag;
mod tag;
mod version;
mod write_json;

use crate::read_json::{read_json, PackageJson};
use crate::version::{version, VersionArgs, VersionError};
use libnthgit::spawn::SpawnOpts;
use libnthgit::which::GitOverride;
use std::path::PathBuf;

pub struct VersionOpts {
    pub path: Option<String>,
    pub allow_same_version: bool,
    pub tag_version_prefix: String,
    pub commit_hooks: Option<bool>,
    pub git_tag_version: bool,
    pub sign_git_commit: bool,
    pub sign_git_tag: bool,
    pub force: bool,
    pub ignore_scripts: bool,
    pub script_shell: Option<String>,
    pub preid: Option<String>,
    pub message: String,
    pub pkg: Option<PackageJson>,
}

impl Default for VersionOpts {
    fn default() -> Self {
        Self {
            path: None,
            allow_same_version: false,
            tag_version_prefix: "v".to_string(),
            commit_hooks: None,
            git_tag_version: true,
            sign_git_commit: false,
            sign_git_tag: false,
            force: false,
            ignore_scripts: false,
            script_shell: None,
            preid: None,
            message: "v%s".to_string(),
            pkg: None,
        }
    }
}

pub async fn nth_version(newversion: &str, opts: VersionOpts) -> Result<String, VersionError> {
    let path = opts.path.clone().unwrap_or_else(|| {
        std::env::current_dir()
            .expect("failed to get cwd")
            .to_string_lossy()
            .to_string()
    });

    let pkg = match opts.pkg {
        Some(p) => p,
        None => read_json(&format!("{}/package.json", path))
            .await
            .map_err(|e| VersionError {
                message: format!("failed to read package.json: {:?}", e),
                current: String::new(),
                requested: newversion.to_string(),
                new_version: None,
            })?,
    };

    let spawn_opts = SpawnOpts {
        allow_replace: false,
        retry: None,
        fetch_retries: None,
        fetch_retry_factor: None,
        fetch_retry_maxtimeout: None,
        fetch_retry_mintimeout: None,
        cwd: Some(path.clone()),
        env: None,
        git: None,
    };

    version(
        newversion,
        VersionArgs {
            path,
            allow_same_version: opts.allow_same_version,
            git_tag_version: opts.git_tag_version,
            ignore_scripts: opts.ignore_scripts,
            preid: opts.preid,
            pkg,
            commit_hooks: opts.commit_hooks,
            sign_git_commit: opts.sign_git_commit,
            sign_git_tag: opts.sign_git_tag,
            tag_version_prefix: opts.tag_version_prefix,
            force: opts.force,
            message: opts.message,
            script_shell: opts.script_shell,
            spawn_opts,
        },
    )
    .await
}
