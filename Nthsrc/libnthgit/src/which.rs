// which.rs
use crate::errors::GitError;
use std::sync::OnceLock;

static GIT_PATH: OnceLock<Option<String>> = OnceLock::new();

fn find_git() -> Option<String> {
    // NOTE: needs `cargo add which` in libnthgit's Cargo.toml
    which::which("git")
        .ok()
        .map(|p| p.to_string_lossy().to_string())
}

// CHANGED: added Clone so SpawnOpts can clone its git field without
// manual pattern-matching in spawn.rs
#[derive(Clone)]
pub enum GitOverride {
    Path(String),
    Disabled,
}

// CHANGED: added Clone for the same reason
#[derive(Clone)]
pub struct WhichOpts {
    pub git: Option<GitOverride>,
}

pub fn which(opts: &WhichOpts) -> Result<String, GitError> {
    if let Some(GitOverride::Path(p)) = &opts.git {
        return Ok(p.clone());
    }

    let git_path = GIT_PATH.get_or_init(find_git);
    let explicitly_disabled = matches!(opts.git, Some(GitOverride::Disabled));

    if git_path.is_none() || explicitly_disabled {
        return Err(GitError::NoGit);
    }

    Ok(git_path.clone().unwrap())
}
