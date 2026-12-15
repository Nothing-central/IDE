// is_clean.rs
use crate::make_error::GitError;
use crate::spawn::{self, SpawnOpts, SpawnOutput};

pub async fn is_clean(opts: &SpawnOpts) -> Result<bool, GitError> {
    let res: SpawnOutput = spawn::spawn(&["status", "--porcelain=v1", "-uno"], opts).await?;

    let line_count = res
        .stdout
        .trim()
        .split(['\n', '\r'])
        .map(|l| l.trim())
        .filter(|l| !l.is_empty())
        .count();

    Ok(line_count == 0)
}
