// commit.rs
use libnthgit::errors::GitError;
use libnthgit::spawn::{spawn, SpawnOpts};

pub struct CommitOpts {
    pub commit_hooks: Option<bool>,
    pub allow_same_version: bool,
    pub sign_git_commit: bool,
    pub message: String,
}

pub async fn commit(
    version: &str,
    opts: &CommitOpts,
    spawn_opts: &SpawnOpts,
) -> Result<(), GitError> {
    let mut args = vec!["commit".to_string()];

    if opts.commit_hooks == Some(false) {
        args.push("-n".to_string());
    }
    if opts.allow_same_version {
        args.push("--allow-empty".to_string());
    }
    if opts.sign_git_commit {
        args.push("-S".to_string());
    }
    args.push("-m".to_string());

    let message = opts.message.replace("%s", version);
    args.push(message);

    let args_ref: Vec<&str> = args.iter().map(|s| s.as_str()).collect();
    spawn(&args_ref, spawn_opts).await?;
    Ok(())
}
