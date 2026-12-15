// spawn.rs
use crate::make_error::{self, GitError};
use crate::opts::{make_opts, GitSpawnOpts};
use crate::which::{self, GitOverride, WhichOpts};

/// `spawn.js` rejects with a `SpawnError`; the port uses the shared git error.
pub type SpawnError = GitError;

pub struct SpawnOpts {
    pub allow_replace: bool,
    pub retry: Option<RetryOpts>,
    pub fetch_retries: Option<u32>,
    pub fetch_retry_factor: Option<u32>,
    pub fetch_retry_maxtimeout: Option<u64>,
    pub fetch_retry_mintimeout: Option<u64>,
    pub cwd: Option<String>,
    pub env: Option<std::collections::HashMap<String, String>>,
    pub git: Option<GitOverride>,
}

#[derive(Clone)]
pub struct RetryOpts {
    pub retries: u32,
    pub factor: u32,
    pub max_timeout: u64,
    pub min_timeout: u64,
}

pub struct SpawnOutput {
    pub stdout: String,
    pub stderr: String,
}

pub async fn spawn(git_args: &[&str], opts: &SpawnOpts) -> Result<SpawnOutput, GitError> {
    let git_path = which::which(&WhichOpts {
        git: opts.git.clone(),
    })?;

    let args: Vec<String> =
        if opts.allow_replace || git_args.first() == Some(&"--no-replace-objects") {
            git_args.iter().map(|s| s.to_string()).collect()
        } else {
            std::iter::once("--no-replace-objects".to_string())
                .chain(git_args.iter().map(|s| s.to_string()))
                .collect()
        };

    let retry_opts = opts.retry.clone().unwrap_or_else(|| RetryOpts {
        retries: opts.fetch_retries.unwrap_or(2),
        factor: opts.fetch_retry_factor.unwrap_or(10),
        max_timeout: opts.fetch_retry_maxtimeout.unwrap_or(60_000),
        min_timeout: opts.fetch_retry_mintimeout.unwrap_or(1_000),
    });

    promise_retry(&args, &git_path, opts, &retry_opts).await
}

async fn promise_retry(
    args: &[String],
    git_path: &str,
    opts: &SpawnOpts,
    retry_opts: &RetryOpts,
) -> Result<SpawnOutput, GitError> {
    let mut attempt: u32 = 0;
    loop {
        attempt += 1;
        if attempt != 1 {
            // owed: proc-log port — stubbed
        }

        let spawn_opts = make_opts(opts.cwd.clone(), opts.env.clone());
        match run_process(git_path, args, &spawn_opts).await {
            Ok(output) => return Ok(output),
            Err(raw_err) => {
                // `promise-spawn` rejects with the child process's captured
                // stderr; the port's `run_process` returns the io error, so its
                // message stands in for stderr and the exit code is the raw OS
                // error (FLAG: stdout is not captured on spawn failure).
                let git_error = make_error::make_error(make_error::RawSpawnError {
                    stderr: raw_err.to_string(),
                    stdout: String::new(),
                    code: raw_err.raw_os_error(),
                });
                if !git_error.should_retry(attempt) {
                    return Err(git_error);
                }
                if attempt >= retry_opts.retries + 1 {
                    return Err(git_error);
                }
                let backoff = compute_backoff(retry_opts, attempt);
                tokio::time::sleep(std::time::Duration::from_millis(backoff)).await;
                continue;
            }
        }
    }
}

fn compute_backoff(retry_opts: &RetryOpts, attempt: u32) -> u64 {
    // GUESSED shape — not confirmed against real @gar/promise-retry source
    let raw = retry_opts.min_timeout * (retry_opts.factor as u64).pow(attempt.saturating_sub(1));
    raw.min(retry_opts.max_timeout)
}

async fn run_process(
    git_path: &str,
    args: &[String],
    spawn_opts: &GitSpawnOpts,
) -> Result<SpawnOutput, std::io::Error> {
    // owed: @npmcli/promise-spawn not ported — tokio::process::Command stand-in
    let mut cmd = tokio::process::Command::new(git_path);
    cmd.args(args);
    if let Some(cwd) = &spawn_opts.cwd {
        cmd.current_dir(cwd);
    }
    if let Some(env) = &spawn_opts.env {
        cmd.envs(env);
    }
    let output = cmd.output().await?;
    Ok(SpawnOutput {
        stdout: String::from_utf8_lossy(&output.stdout).to_string(),
        stderr: String::from_utf8_lossy(&output.stderr).to_string(),
    })
}
