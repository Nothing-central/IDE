// is.rs
use std::path::PathBuf;
use tokio::fs;

pub struct IsOpts {
    pub cwd: PathBuf,
}

pub async fn is(opts: IsOpts) -> bool {
    let dot_git = opts.cwd.join(".git");
    fs::metadata(&dot_git).await.is_ok()
}
