// enforce_clean.rs
use libnthgit::errors::GitError;
use libnthgit::is_clean::is_clean;
use libnthgit::spawn::SpawnOpts;

#[derive(Debug)]
#[allow(dead_code)]
pub enum EnforceCleanError {
    NotClean,
    Git(GitError),
}

pub async fn enforce_clean(force: bool, spawn_opts: &SpawnOpts) -> Result<bool, EnforceCleanError> {
    let mut had_error = false;

    let clean = match is_clean(spawn_opts).await {
        Ok(c) => c,
        Err(GitError::NoGit) => {
            // owed: proc-log port — stubbed to eprintln, consistent with rest of codebase
            eprintln!(
                "warn version This is a Git checkout, but the git command was not found. \
                 nth could not create a Git tag for this release!"
            );
            had_error = true;
            true // pretend clean so flow continues — matches JS behavior
        }
        Err(e) => return Err(EnforceCleanError::Git(e)),
    };

    if !clean {
        if !force {
            return Err(EnforceCleanError::NotClean);
        }
        eprintln!("warn version Git working directory not clean, proceeding forcefully.");
    }

    Ok(!had_error)
}
