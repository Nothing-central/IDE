//! UI-free Git integration.
//!
//! Every operation shells out to the `git` command line with a timeout and
//! `GIT_TERMINAL_PROMPT=0`. Machine-readable formats are parsed here:
//! `git status --porcelain=v2 --branch -z`, `git log` with `\x1f` separators,
//! `git diff --no-color`, and `git branch --format`. The UI only calls these
//! functions from a worker thread (see `worker.rs`).

pub mod release;
pub mod release_state;
pub mod worker;

use crate::node::find_program;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

pub const DIFF_LIMIT: usize = 2 * 1024 * 1024;
pub const LOG_LIMIT: usize = 8000;
pub const DEFAULT_TIMEOUT: Duration = Duration::from_secs(30);
pub const NETWORK_TIMEOUT: Duration = Duration::from_secs(120);
pub const BIG_FILE_BYTES: u64 = 20 * 1024 * 1024;

/// Structured git errors shown to the user.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GitError {
    /// The folder is not inside a git work tree.
    NotARepo(PathBuf),
    /// The `git` program is not installed or not on PATH.
    GitMissing,
    /// Network authentication or authorization failed.
    AuthFailed(String),
    /// The branch has no upstream branch.
    NoUpstream,
    /// The remote refused the push (non-fast-forward or similar).
    Rejected(String),
    /// A branch switch was refused because the work tree is dirty.
    Dirty(String),
    /// A git command ran longer than its timeout.
    Timeout(String),
    /// Any other git failure. The text is git's own message.
    Other(String),
}

impl std::fmt::Display for GitError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            GitError::NotARepo(path) => write!(
                f,
                "{} is not a git repository. Run `git init` in the project or open a git folder.",
                path.display()
            ),
            GitError::GitMissing => f.write_str(
                "Git is not installed or not on PATH. Download it from https://git-scm.com/downloads",
            ),
            GitError::AuthFailed(message) => {
                write!(f, "Git authentication failed: {message}")
            }
            GitError::NoUpstream => f.write_str(
                "The current branch has no upstream branch. Push with \"set upstream\" first.",
            ),
            GitError::Rejected(message) => write!(f, "The remote rejected the push: {message}"),
            GitError::Dirty(message) => write!(f, "{message}"),
            GitError::Timeout(command) => write!(f, "Git command timed out: {command}"),
            GitError::Other(message) => f.write_str(message),
        }
    }
}

impl std::error::Error for GitError {}

/// One raw git command and its output, kept for the collapsible Git log.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommandLog {
    pub args: String,
    pub success: bool,
    pub stdout: String,
    pub stderr: String,
}

#[derive(Debug, Clone, Default)]
pub struct CmdOutput {
    pub success: bool,
    pub stdout: String,
    pub stderr: String,
}

impl CmdOutput {
    pub fn combined(&self) -> String {
        let mut text = String::new();
        if !self.stdout.trim().is_empty() {
            text.push_str(self.stdout.trim_end());
        }
        if !self.stderr.trim().is_empty() {
            if !text.is_empty() {
                text.push('\n');
            }
            text.push_str(self.stderr.trim_end());
        }
        text
    }
}

fn git_env(command: &mut Command) {
    command
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("LC_ALL", "C")
        .env("GIT_PAGER", "cat");
    if std::env::var_os("GIT_SSH_COMMAND").is_none() {
        command.env("GIT_SSH_COMMAND", "ssh -o BatchMode=yes");
    }
}

fn cap_log(text: &str) -> String {
    if text.len() <= LOG_LIMIT {
        text.to_string()
    } else {
        let mut cut = LOG_LIMIT;
        while cut > 0 && !text.is_char_boundary(cut) {
            cut -= 1;
        }
        format!("{}… ({} bytes)", &text[..cut], text.len())
    }
}

/// Run a program with a timeout. Output is captured on reader threads so a
/// full pipe cannot deadlock the child.
pub fn run_program(
    program: &Path,
    args: &[String],
    cwd: &Path,
    timeout: Duration,
) -> Result<CmdOutput, GitError> {
    let display = format!("{} {}", program.display(), args.join(" "));
    let mut command = Command::new(program);
    command
        .args(args)
        .current_dir(cwd)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    git_env(&mut command);
    let mut child = command.spawn().map_err(|_| GitError::GitMissing)?;
    let stdout = child.stdout.take();
    let stderr = child.stderr.take();
    let out_thread = std::thread::spawn(move || {
        let mut buffer = Vec::new();
        if let Some(mut stream) = stdout {
            let _ = stream.read_to_end(&mut buffer);
        }
        buffer
    });
    let err_thread = std::thread::spawn(move || {
        let mut buffer = Vec::new();
        if let Some(mut stream) = stderr {
            let _ = stream.read_to_end(&mut buffer);
        }
        buffer
    });
    let deadline = Instant::now() + timeout;
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break Some(status),
            Ok(None) => {
                if Instant::now() >= deadline {
                    let _ = child.kill();
                    let _ = child.wait();
                    let _ = out_thread.join();
                    let _ = err_thread.join();
                    return Err(GitError::Timeout(display));
                }
                std::thread::sleep(Duration::from_millis(15));
            }
            Err(error) => {
                let _ = child.kill();
                let _ = child.wait();
                let _ = out_thread.join();
                let _ = err_thread.join();
                return Err(GitError::Other(format!(
                    "Could not read git status: {error}"
                )));
            }
        }
    };
    let stdout = out_thread.join().unwrap_or_default();
    let stderr = err_thread.join().unwrap_or_default();
    Ok(CmdOutput {
        success: status.map(|s| s.success()).unwrap_or(false),
        stdout: String::from_utf8_lossy(&stdout).into_owned(),
        stderr: String::from_utf8_lossy(&stderr).into_owned(),
    })
}

/// True when `git` is found on PATH.
pub fn git_available() -> bool {
    find_program("git").is_some()
}

pub fn git_program() -> Result<PathBuf, GitError> {
    find_program("git").ok_or(GitError::GitMissing)
}

/// Validate a branch or tag name before passing it to git. Rejects names that
/// could be parsed as options and names git itself refuses.
pub fn validate_ref_name(name: &str) -> Result<(), String> {
    if name.is_empty() {
        return Err("Name cannot be empty".into());
    }
    if name.starts_with('-') {
        return Err(format!("Name cannot start with '-': {name}"));
    }
    if name.starts_with('/') || name.ends_with('/') || name.ends_with(".lock") {
        return Err(format!("Invalid branch or tag name: {name}"));
    }
    if name.contains("..")
        || name.contains("//")
        || name.contains("@{")
        || name.contains(' ')
        || name.contains('\t')
        || name.contains('\n')
        || name.chars().any(|c| {
            matches!(c, '~' | '^' | ':' | '?' | '*' | '[' | '\\' | '\x7f') || c.is_control()
        })
    {
        return Err(format!("Invalid branch or tag name: {name}"));
    }
    if name == "@" {
        return Err("Invalid branch or tag name: @".into());
    }
    Ok(())
}

/// A git work tree.
#[derive(Debug, Clone)]
pub struct GitRepo {
    root: PathBuf,
    logs: Option<std::sync::Arc<std::sync::Mutex<Vec<CommandLog>>>>,
}

impl GitRepo {
    /// Find the repository that contains `dir`. Returns `NotARepo` when the
    /// folder is not inside a git work tree.
    pub fn open(dir: &Path) -> Result<Self, GitError> {
        Self::open_with_log(dir, None)
    }

    pub fn open_with_log(
        dir: &Path,
        logs: Option<std::sync::Arc<std::sync::Mutex<Vec<CommandLog>>>>,
    ) -> Result<Self, GitError> {
        let program = git_program()?;
        let args = vec![
            "-c".to_string(),
            "core.quotepath=false".to_string(),
            "rev-parse".to_string(),
            "--show-toplevel".to_string(),
        ];
        let output = run_program(&program, &args, dir, DEFAULT_TIMEOUT)?;
        if output.success {
            let root = PathBuf::from(output.stdout.trim());
            if root.as_os_str().is_empty() {
                return Err(GitError::NotARepo(dir.to_path_buf()));
            }
            return Ok(GitRepo { root, logs });
        }
        let message = output.combined();
        if message.to_lowercase().contains("not a git repository") {
            Err(GitError::NotARepo(dir.to_path_buf()))
        } else {
            Err(GitError::Other(message))
        }
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    /// Run git in the repository root. `args` must not contain the program.
    pub fn run(&self, args: &[&str], timeout: Duration) -> Result<CmdOutput, GitError> {
        let program = git_program()?;
        let mut full: Vec<String> = Vec::with_capacity(args.len() + 2);
        let needs_quote_setting = matches!(
            args.first().copied(),
            Some("status" | "diff" | "log" | "ls-files" | "show" | "rev-list" | "branch")
        );
        if needs_quote_setting {
            full.push("-c".into());
            full.push("core.quotepath=false".into());
        }
        full.extend(args.iter().map(|arg| arg.to_string()));
        let output = run_program(&program, &full, &self.root, timeout)?;
        if let Some(logs) = &self.logs {
            if let Ok(mut guard) = logs.lock() {
                guard.push(CommandLog {
                    args: format!("git {}", args.join(" ")),
                    success: output.success,
                    stdout: cap_log(&output.stdout),
                    stderr: cap_log(&output.stderr),
                });
            }
        }
        Ok(output)
    }

    fn run_checked(&self, args: &[&str], timeout: Duration) -> Result<CmdOutput, GitError> {
        let output = self.run(args, timeout)?;
        if output.success {
            Ok(output)
        } else {
            Err(classify_error(&output.combined()))
        }
    }

    /// `git status --porcelain=v2 --branch -z`
    pub fn status(&self) -> Result<GitStatus, GitError> {
        let program = git_program()?;
        let args = vec![
            "-c".to_string(),
            "core.quotepath=false".to_string(),
            "status".to_string(),
            "--porcelain=v2".to_string(),
            "--branch".to_string(),
            "-z".to_string(),
        ];
        let output = run_program(&program, &args, &self.root, DEFAULT_TIMEOUT)?;
        if let Some(logs) = &self.logs {
            if let Ok(mut guard) = logs.lock() {
                guard.push(CommandLog {
                    args: "git status --porcelain=v2 --branch -z".to_string(),
                    success: output.success,
                    stdout: cap_log(&output.stdout),
                    stderr: cap_log(&output.stderr),
                });
            }
        }
        if !output.success {
            return Err(classify_error(&output.combined()));
        }
        Ok(parse_status(output.stdout.as_bytes()))
    }

    pub fn stage(&self, paths: &[String]) -> Result<(), GitError> {
        if paths.is_empty() {
            return Ok(());
        }
        let mut args: Vec<&str> = vec!["add", "--"];
        args.extend(paths.iter().map(String::as_str));
        self.run_checked(&args, DEFAULT_TIMEOUT)?;
        Ok(())
    }

    pub fn unstage(&self, paths: &[String]) -> Result<(), GitError> {
        if paths.is_empty() {
            return Ok(());
        }
        let has_head = self
            .run(&["rev-parse", "--verify", "HEAD"], DEFAULT_TIMEOUT)?
            .success;
        let mut args: Vec<&str> = if has_head {
            vec!["reset", "-q", "HEAD", "--"]
        } else {
            vec!["rm", "--cached", "-q", "--"]
        };
        args.extend(paths.iter().map(String::as_str));
        self.run_checked(&args, DEFAULT_TIMEOUT)?;
        Ok(())
    }

    /// Diff one path (staged or worktree). Untracked files get a synthesized
    /// new-file diff. Output is truncated at `DIFF_LIMIT` bytes.
    pub fn diff(&self, path: &str, staged: bool, untracked: bool) -> Result<DiffText, GitError> {
        if untracked {
            return self.diff_untracked(path);
        }
        let mut args: Vec<&str> = vec!["diff", "--no-color"];
        if staged {
            args.push("--cached");
        }
        args.push("--");
        args.push(path);
        let output = self.run(&args, DEFAULT_TIMEOUT)?;
        if !output.success {
            return Err(classify_error(&output.combined()));
        }
        Ok(make_diff(path, staged, false, output.stdout))
    }

    fn diff_untracked(&self, path: &str) -> Result<DiffText, GitError> {
        let full = self.root.join(path);
        let meta = std::fs::metadata(&full)
            .map_err(|error| GitError::Other(format!("Could not read {path}: {error}")))?;
        if meta.is_dir() {
            return Ok(DiffText {
                path: path.to_string(),
                staged: false,
                untracked: true,
                text: format!("{path}/ is an untracked folder.\n"),
                truncated: false,
                binary: false,
                byte_len: 0,
            });
        }
        let bytes = std::fs::read(&full)
            .map_err(|error| GitError::Other(format!("Could not read {path}: {error}")))?;
        let byte_len = bytes.len();
        let binary = bytes.iter().take(8000).any(|&byte| byte == 0);
        if binary {
            return Ok(DiffText {
                path: path.to_string(),
                staged: false,
                untracked: true,
                text: format!("Binary file {path} ({byte_len} bytes) is untracked.\n"),
                truncated: false,
                binary: true,
                byte_len,
            });
        }
        let text = String::from_utf8_lossy(&bytes);
        let line_count = text.lines().count();
        let mut out = String::new();
        out.push_str(&format!("diff --git a/{path} b/{path}\n"));
        out.push_str("new file mode 100644\n");
        out.push_str("--- /dev/null\n");
        out.push_str(&format!("+++ b/{path}\n"));
        out.push_str(&format!("@@ -0,0 +1,{line_count} @@\n"));
        for line in text.lines() {
            out.push('+');
            out.push_str(line);
            out.push('\n');
        }
        if !text.is_empty() && !text.ends_with('\n') {
            out.push_str("\\ No newline at end of file\n");
        }
        let mut diff = make_diff(path, false, true, out);
        diff.byte_len = byte_len;
        Ok(diff)
    }

    /// Commit the staged changes and return the new short hash.
    pub fn commit(&self, message: &str) -> Result<String, GitError> {
        if message.trim().is_empty() {
            return Err(GitError::Other("Commit message is empty".into()));
        }
        self.run_checked(&["commit", "-m", message], DEFAULT_TIMEOUT)?;
        let output = self.run_checked(&["rev-parse", "--short", "HEAD"], DEFAULT_TIMEOUT)?;
        Ok(output.stdout.trim().to_string())
    }

    /// Recent commits, newest first.
    pub fn log(&self, limit: usize) -> Result<Vec<CommitInfo>, GitError> {
        let count = format!("-n{}", limit.clamp(1, 500));
        let output = self.run(
            &[
                "log",
                &count,
                "--format=%H%x1f%h%x1f%an%x1f%ad%x1f%s",
                "--date=short",
            ],
            DEFAULT_TIMEOUT,
        )?;
        if !output.success {
            // A repository without commits is not an error for the UI.
            let message = output.combined().to_lowercase();
            if message.contains("does not have any commits")
                || message.contains("unknown revision")
                || message.contains("bad default revision")
            {
                return Ok(Vec::new());
            }
            return Err(classify_error(&output.combined()));
        }
        Ok(parse_log(&output.stdout))
    }

    /// Commits in `from..to`. Pass `to = "HEAD"` for "commits not in `from`".
    pub fn commits_between(&self, from: &str, to: &str) -> Result<Vec<CommitInfo>, GitError> {
        validate_ref_name(to).map_err(GitError::Other)?;
        if !from.is_empty() {
            validate_ref_name(from).map_err(GitError::Other)?;
        }
        let range = if from.is_empty() {
            to.to_string()
        } else {
            format!("{from}..{to}")
        };
        let output = self.run(
            &[
                "log",
                "--format=%H%x1f%h%x1f%an%x1f%ad%x1f%s",
                "--date=short",
                &range,
                "--",
            ],
            DEFAULT_TIMEOUT,
        )?;
        if !output.success {
            return Err(classify_error(&output.combined()));
        }
        Ok(parse_log(&output.stdout))
    }

    pub fn fetch(&self) -> Result<String, GitError> {
        let output = self.run(&["fetch", "--prune"], NETWORK_TIMEOUT)?;
        if output.success {
            Ok(if output.combined().trim().is_empty() {
                "Fetch complete".to_string()
            } else {
                output.combined()
            })
        } else {
            Err(classify_error(&output.combined()))
        }
    }

    /// Fetch branches without importing remote tags into the local tag list.
    /// Used by the release preflight so a remote-only tag is reported as a
    /// remote tag, not as a local one.
    pub fn fetch_no_tags(&self) -> Result<String, GitError> {
        let output = self.run(&["fetch", "--prune", "--no-tags"], NETWORK_TIMEOUT)?;
        if output.success {
            Ok(if output.combined().trim().is_empty() {
                "Fetch complete".to_string()
            } else {
                output.combined()
            })
        } else {
            Err(classify_error(&output.combined()))
        }
    }

    pub fn pull_ff_only(&self) -> Result<String, GitError> {
        let output = self.run(&["pull", "--ff-only"], NETWORK_TIMEOUT)?;
        if output.success {
            Ok(if output.combined().trim().is_empty() {
                "Already up to date".to_string()
            } else {
                output.combined()
            })
        } else {
            let message = output.combined();
            let lower = message.to_lowercase();
            if lower.contains("not possible to fast-forward")
                || lower.contains("diverging")
                || lower.contains("cannot fast-forward")
                || lower.contains("not a fast forward")
            {
                Err(GitError::Other(format!(
                    "Pull refused: branches have diverged and only fast-forward pulls are allowed. {message}"
                )))
            } else {
                Err(classify_error(&message))
            }
        }
    }

    /// Push the current branch. Never force and never `--tags`.
    pub fn push(&self, branch: &str, set_upstream: bool) -> Result<String, GitError> {
        validate_ref_name(branch).map_err(GitError::Other)?;
        if !set_upstream {
            let upstream_ref = format!("{branch}@{{upstream}}");
            let upstream = self.run(
                &[
                    "rev-parse",
                    "--abbrev-ref",
                    "--symbolic-full-name",
                    &upstream_ref,
                ],
                DEFAULT_TIMEOUT,
            )?;
            if !upstream.success || upstream.stdout.trim().is_empty() {
                return Err(GitError::NoUpstream);
            }
        }
        let mut args: Vec<&str> = vec!["push"];
        if set_upstream {
            args.push("-u");
        }
        args.push("origin");
        args.push(branch);
        let output = self.run(&args, NETWORK_TIMEOUT)?;
        if output.success {
            Ok(output.combined())
        } else {
            Err(classify_error(&output.combined()))
        }
    }

    /// Push one annotated tag by explicit ref name. Never `--tags`.
    pub fn push_tag(&self, tag: &str) -> Result<String, GitError> {
        validate_ref_name(tag).map_err(GitError::Other)?;
        let output = self.run(&["push", "origin", tag], NETWORK_TIMEOUT)?;
        if output.success {
            Ok(output.combined())
        } else {
            Err(classify_error(&output.combined()))
        }
    }

    pub fn branches(&self) -> Result<BranchList, GitError> {
        let output = self.run(
            &[
                "branch",
                "--format=%(refname:short)%09%(HEAD)%09%(upstream:short)%09%(objectname:short)",
            ],
            DEFAULT_TIMEOUT,
        )?;
        if !output.success {
            return Err(classify_error(&output.combined()));
        }
        let mut list = BranchList::default();
        for line in output.stdout.lines() {
            let parts: Vec<&str> = line.split('\t').collect();
            if parts.is_empty() || parts[0].trim().is_empty() {
                continue;
            }
            let current = parts.get(1).copied().unwrap_or("").trim() == "*";
            let info = BranchInfo {
                name: parts[0].trim().to_string(),
                current,
                upstream: parts
                    .get(2)
                    .map(|value| value.trim().to_string())
                    .filter(|value| !value.is_empty()),
                head: parts
                    .get(3)
                    .map(|value| value.trim().to_string())
                    .unwrap_or_default(),
            };
            if current {
                list.current = Some(info.name.clone());
            }
            list.local.push(info);
        }
        let remote = self.run(
            &["branch", "-r", "--format=%(refname:short)"],
            DEFAULT_TIMEOUT,
        )?;
        if remote.success {
            for line in remote.stdout.lines() {
                let name = line.trim();
                if name.is_empty() || name.ends_with("/HEAD") || name.contains(" -> ") {
                    continue;
                }
                list.remote.push(name.to_string());
            }
        }
        Ok(list)
    }

    /// Switch to a local branch. Refuses when the work tree is dirty.
    pub fn switch_branch(&self, name: &str) -> Result<(), GitError> {
        validate_ref_name(name).map_err(GitError::Other)?;
        let status = self.status()?;
        if status.is_dirty() {
            return Err(GitError::Dirty(format!(
                "Cannot switch to {name}: the working tree has uncommitted changes. Commit or discard them first."
            )));
        }
        let output = self.run(&["switch", name], DEFAULT_TIMEOUT)?;
        if output.success {
            Ok(())
        } else {
            Err(classify_error(&output.combined()))
        }
    }

    /// Create a branch at HEAD and switch to it.
    pub fn create_branch(&self, name: &str) -> Result<(), GitError> {
        validate_ref_name(name).map_err(GitError::Other)?;
        let output = self.run(&["switch", "-c", name], DEFAULT_TIMEOUT)?;
        if output.success {
            Ok(())
        } else {
            Err(classify_error(&output.combined()))
        }
    }

    pub fn remote_url(&self, remote: &str) -> Result<Option<String>, GitError> {
        let output = self.run(&["remote", "get-url", remote], DEFAULT_TIMEOUT)?;
        if output.success {
            let url = output.stdout.trim().to_string();
            Ok(if url.is_empty() { None } else { Some(url) })
        } else {
            Ok(None)
        }
    }

    /// The remote's default branch from `refs/remotes/origin/HEAD`, falling
    /// back to `main`/`master` when either exists.
    pub fn default_branch(&self) -> Result<Option<String>, GitError> {
        let head = self.run(
            &[
                "symbolic-ref",
                "--quiet",
                "--short",
                "refs/remotes/origin/HEAD",
            ],
            DEFAULT_TIMEOUT,
        )?;
        if head.success {
            let name = head.stdout.trim();
            let name = name.strip_prefix("origin/").unwrap_or(name);
            if !name.is_empty() {
                return Ok(Some(name.to_string()));
            }
        }
        let branches = self.branches()?;
        for candidate in ["main", "master"] {
            if branches.local.iter().any(|b| b.name == candidate)
                || branches
                    .remote
                    .iter()
                    .any(|name| name == &format!("origin/{candidate}"))
            {
                return Ok(Some(candidate.to_string()));
            }
        }
        Ok(None)
    }

    /// True when `refs/tags/<tag>` exists locally.
    pub fn local_tag_exists(&self, tag: &str) -> Result<bool, GitError> {
        validate_ref_name(tag).map_err(GitError::Other)?;
        let refname = format!("refs/tags/{tag}");
        let output = self.run(&["rev-parse", "-q", "--verify", &refname], DEFAULT_TIMEOUT)?;
        Ok(output.success)
    }

    /// True when the tag exists on `origin` (checks `git ls-remote --tags`).
    pub fn remote_tag_exists(&self, remote: &str, tag: &str) -> Result<bool, GitError> {
        validate_ref_name(tag).map_err(GitError::Other)?;
        let pattern = format!("refs/tags/{tag}");
        let output = self.run(&["ls-remote", "--tags", remote, &pattern], NETWORK_TIMEOUT)?;
        if !output.success {
            return Err(classify_error(&output.combined()));
        }
        let want = format!("refs/tags/{tag}");
        let peeled = format!("refs/tags/{tag}^{{}}");
        Ok(output.stdout.lines().any(|line| {
            line.split_whitespace()
                .nth(1)
                .is_some_and(|name| name == want || name == peeled)
        }))
    }

    /// Most recent `v*` tag reachable from HEAD, if any.
    pub fn last_tag(&self) -> Result<Option<String>, GitError> {
        let output = self.run(
            &["describe", "--tags", "--abbrev=0", "--match", "v*"],
            DEFAULT_TIMEOUT,
        )?;
        if output.success {
            let tag = output.stdout.trim().to_string();
            Ok(if tag.is_empty() { None } else { Some(tag) })
        } else {
            Ok(None)
        }
    }
}

/// Turn a git remote URL into a browser URL for the repository.
pub fn remote_web_url(remote: &str) -> Option<String> {
    let remote = remote.trim().trim_end_matches(".git");
    if remote.is_empty() {
        return None;
    }
    if let Some(rest) = remote.strip_prefix("git@") {
        let (host, path) = rest.split_once(':')?;
        return Some(format!("https://{host}/{path}"));
    }
    if let Some(rest) = remote.strip_prefix("ssh://") {
        let rest = rest.strip_prefix("git@").unwrap_or(rest);
        let (host, path) = rest.split_once('/')?;
        return Some(format!("https://{host}/{path}"));
    }
    if remote.starts_with("http://") || remote.starts_with("https://") {
        if let Some((scheme, rest)) = remote.split_once("://") {
            let rest = rest.split_once('@').map(|(_, after)| after).unwrap_or(rest);
            return Some(format!("{scheme}://{rest}"));
        }
    }
    None
}

fn classify_error(message: &str) -> GitError {
    let lower = message.to_lowercase();
    let auth_markers = [
        "authentication failed",
        "permission denied",
        "could not read username",
        "could not read password",
        "terminal prompts disabled",
        "host key verification failed",
        "access denied",
        "invalid username or password",
        "the requested url returned error: 401",
        "the requested url returned error: 403",
        "repository not found",
        "support for password authentication was removed",
        "authorization failed",
        "could not read from remote repository",
        "publickey",
    ];
    if auth_markers.iter().any(|marker| lower.contains(marker)) {
        return GitError::AuthFailed(message.trim().to_string());
    }
    if lower.contains("has no upstream branch")
        || lower.contains("no upstream configured")
        || lower.contains("no upstream branch")
        || lower.contains("has no upstream")
    {
        return GitError::NoUpstream;
    }
    if lower.contains("[rejected]")
        || lower.contains("non-fast-forward")
        || lower.contains("fetch first")
        || lower.contains("failed to push some refs")
        || lower.contains("updates were rejected")
    {
        return GitError::Rejected(message.trim().to_string());
    }
    GitError::Other(message.trim().to_string())
}

/// One changed file from `git status --porcelain=v2`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StatusEntry {
    pub path: String,
    pub orig_path: Option<String>,
    pub index_status: char,
    pub worktree_status: char,
    pub kind: ChangeKind,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChangeKind {
    Modified,
    Added,
    Deleted,
    Renamed,
    Copied,
    TypeChanged,
    Untracked,
    Conflicted,
}

impl ChangeKind {
    pub fn label(self) -> &'static str {
        match self {
            ChangeKind::Modified => "M",
            ChangeKind::Added => "A",
            ChangeKind::Deleted => "D",
            ChangeKind::Renamed => "R",
            ChangeKind::Copied => "C",
            ChangeKind::TypeChanged => "T",
            ChangeKind::Untracked => "?",
            ChangeKind::Conflicted => "U",
        }
    }
}

impl StatusEntry {
    pub fn is_conflicted(&self) -> bool {
        self.kind == ChangeKind::Conflicted
    }

    pub fn is_untracked(&self) -> bool {
        self.kind == ChangeKind::Untracked
    }

    /// Has staged changes in the index.
    pub fn is_staged(&self) -> bool {
        !self.is_untracked() && !self.is_conflicted() && self.index_status != '.'
    }

    /// Has worktree changes that are not staged yet.
    pub fn is_unstaged(&self) -> bool {
        !self.is_untracked() && !self.is_conflicted() && self.worktree_status != '.'
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct GitStatus {
    pub branch: Option<String>,
    pub detached: bool,
    pub oid: Option<String>,
    pub upstream: Option<String>,
    pub ahead: usize,
    pub behind: usize,
    pub entries: Vec<StatusEntry>,
}

impl GitStatus {
    pub fn is_dirty(&self) -> bool {
        !self.entries.is_empty()
    }

    pub fn has_head(&self) -> bool {
        self.oid
            .as_deref()
            .is_some_and(|oid| !oid.is_empty() && oid != "(initial)")
    }

    pub fn staged(&self) -> Vec<&StatusEntry> {
        self.entries.iter().filter(|e| e.is_staged()).collect()
    }

    pub fn unstaged(&self) -> Vec<&StatusEntry> {
        self.entries
            .iter()
            .filter(|e| e.is_unstaged() && !e.is_untracked())
            .collect()
    }

    pub fn untracked(&self) -> Vec<&StatusEntry> {
        self.entries.iter().filter(|e| e.is_untracked()).collect()
    }

    pub fn conflicted(&self) -> Vec<&StatusEntry> {
        self.entries.iter().filter(|e| e.is_conflicted()).collect()
    }

    pub fn staged_paths(&self) -> Vec<String> {
        self.staged().iter().map(|e| e.path.clone()).collect()
    }

    pub fn label(&self) -> String {
        match (&self.branch, self.detached) {
            (Some(branch), _) => branch.clone(),
            (None, true) => self
                .oid
                .as_deref()
                .map(|oid| format!("detached at {}", &oid[..oid.len().min(7)]))
                .unwrap_or_else(|| "detached HEAD".into()),
            (None, false) => "no branch".into(),
        }
    }
}

/// Parse `git status --porcelain=v2 --branch -z` output.
pub fn parse_status(bytes: &[u8]) -> GitStatus {
    let mut status = GitStatus::default();
    let tokens: Vec<&[u8]> = bytes
        .split(|&byte| byte == 0)
        .filter(|token| !token.is_empty())
        .collect();
    let mut index = 0;
    while index < tokens.len() {
        let token = String::from_utf8_lossy(tokens[index]).into_owned();
        index += 1;
        if let Some(rest) = token.strip_prefix("# branch.oid ") {
            status.oid = Some(rest.trim().to_string());
        } else if let Some(rest) = token.strip_prefix("# branch.head ") {
            let head = rest.trim();
            if head == "(detached)" {
                status.detached = true;
                status.branch = None;
            } else {
                status.branch = Some(head.to_string());
            }
        } else if let Some(rest) = token.strip_prefix("# branch.upstream ") {
            status.upstream = Some(rest.trim().to_string());
        } else if let Some(rest) = token.strip_prefix("# branch.ab ") {
            for part in rest.split_whitespace() {
                if let Some(value) = part.strip_prefix('+') {
                    status.ahead = value.parse().unwrap_or(0);
                } else if let Some(value) = part.strip_prefix('-') {
                    status.behind = value.parse().unwrap_or(0);
                }
            }
        } else if token.starts_with("1 ") {
            let parts: Vec<&str> = token.splitn(9, ' ').collect();
            if parts.len() >= 9 {
                let mut chars = parts[1].chars();
                let x = chars.next().unwrap_or('.');
                let y = chars.next().unwrap_or('.');
                status.entries.push(StatusEntry {
                    path: parts[8].to_string(),
                    orig_path: None,
                    index_status: x,
                    worktree_status: y,
                    kind: change_kind(x, y),
                });
            }
        } else if token.starts_with("2 ") {
            let parts: Vec<&str> = token.splitn(10, ' ').collect();
            if parts.len() >= 10 {
                let mut chars = parts[1].chars();
                let x = chars.next().unwrap_or('.');
                let y = chars.next().unwrap_or('.');
                let orig = tokens
                    .get(index)
                    .map(|raw| String::from_utf8_lossy(raw).into_owned());
                if orig.is_some() {
                    index += 1;
                }
                let mut kind = change_kind(x, y);
                if x == 'R' || y == 'R' {
                    kind = ChangeKind::Renamed;
                } else if x == 'C' || y == 'C' {
                    kind = ChangeKind::Copied;
                }
                status.entries.push(StatusEntry {
                    path: parts[9].to_string(),
                    orig_path: orig,
                    index_status: x,
                    worktree_status: y,
                    kind,
                });
            }
        } else if token.starts_with("u ") {
            let parts: Vec<&str> = token.splitn(11, ' ').collect();
            if parts.len() >= 11 {
                let mut chars = parts[1].chars();
                let x = chars.next().unwrap_or('U');
                let y = chars.next().unwrap_or('U');
                status.entries.push(StatusEntry {
                    path: parts[10].to_string(),
                    orig_path: None,
                    index_status: x,
                    worktree_status: y,
                    kind: ChangeKind::Conflicted,
                });
            }
        } else if let Some(rest) = token.strip_prefix("? ") {
            status.entries.push(StatusEntry {
                path: rest.to_string(),
                orig_path: None,
                index_status: '.',
                worktree_status: '?',
                kind: ChangeKind::Untracked,
            });
        }
    }
    status
}

fn change_kind(x: char, y: char) -> ChangeKind {
    match (x, y) {
        ('D', _) | (_, 'D') => ChangeKind::Deleted,
        ('R', _) | (_, 'R') => ChangeKind::Renamed,
        ('C', _) | (_, 'C') => ChangeKind::Copied,
        ('A', _) | (_, 'A') => ChangeKind::Added,
        ('T', _) | (_, 'T') => ChangeKind::TypeChanged,
        ('U', _) | (_, 'U') => ChangeKind::Conflicted,
        _ => ChangeKind::Modified,
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiffText {
    pub path: String,
    pub staged: bool,
    pub untracked: bool,
    pub text: String,
    pub truncated: bool,
    pub binary: bool,
    pub byte_len: usize,
}

fn make_diff(path: &str, staged: bool, untracked: bool, raw: String) -> DiffText {
    let binary = raw
        .lines()
        .any(|line| line.starts_with("Binary files ") || line.starts_with("GIT binary patch"));
    let byte_len = raw.len();
    if byte_len > DIFF_LIMIT {
        let mut cut = DIFF_LIMIT;
        while cut > 0 && !raw.is_char_boundary(cut) {
            cut -= 1;
        }
        let text = format!(
            "{}\n… diff truncated at 2 MB ({} bytes total) …\n",
            &raw[..cut],
            byte_len
        );
        DiffText {
            path: path.to_string(),
            staged,
            untracked,
            text,
            truncated: true,
            binary,
            byte_len,
        }
    } else {
        DiffText {
            path: path.to_string(),
            staged,
            untracked,
            text: raw,
            truncated: false,
            binary,
            byte_len,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommitInfo {
    pub hash: String,
    pub short: String,
    pub author: String,
    pub date: String,
    pub subject: String,
}

fn parse_log(text: &str) -> Vec<CommitInfo> {
    text.lines()
        .filter_map(|line| {
            let parts: Vec<&str> = line.splitn(5, '\x1f').collect();
            if parts.len() < 5 {
                return None;
            }
            Some(CommitInfo {
                hash: parts[0].to_string(),
                short: parts[1].to_string(),
                author: parts[2].to_string(),
                date: parts[3].to_string(),
                subject: parts[4].to_string(),
            })
        })
        .collect()
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct BranchInfo {
    pub name: String,
    pub current: bool,
    pub upstream: Option<String>,
    pub head: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct BranchList {
    pub local: Vec<BranchInfo>,
    pub remote: Vec<String>,
    pub current: Option<String>,
}

/// Which diff the Git panel is showing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiffSelection {
    pub path: String,
    pub staged: bool,
    pub untracked: bool,
}

/// One risky staged file found by `risky_files`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RiskyFile {
    pub path: String,
    pub reason: String,
}

/// Check staged paths for secrets, very large files, or generated folders.
pub fn risky_files(root: &Path, paths: &[String]) -> Vec<RiskyFile> {
    let mut found = Vec::new();
    for path in paths {
        let mut reason: Option<String> = None;
        let components: Vec<&str> = path.split(['/', '\\']).collect();
        let name = components.last().copied().unwrap_or(path.as_str());
        let lower_name = name.to_ascii_lowercase();
        if lower_name == ".env" || lower_name.starts_with(".env.") {
            reason = Some("environment file (.env)".into());
        } else if lower_name.ends_with(".pem") {
            reason = Some("PEM certificate or key (.pem)".into());
        } else if lower_name.starts_with("id_rsa") {
            reason = Some("SSH private key (id_rsa*)".into());
        } else if lower_name.ends_with(".key") {
            reason = Some("key file (.key)".into());
        } else if components.iter().any(|part| *part == "node_modules") {
            reason = Some("node_modules/ path".into());
        } else if components.iter().any(|part| *part == "target") {
            reason = Some("target/ path".into());
        }
        if reason.is_none() {
            if let Ok(meta) = std::fs::metadata(root.join(path)) {
                if meta.is_file() && meta.len() > BIG_FILE_BYTES {
                    reason = Some(format!(
                        "large file ({:.1} MB, limit 20 MB)",
                        meta.len() as f64 / (1024.0 * 1024.0)
                    ));
                }
            }
        }
        if let Some(reason) = reason {
            found.push(RiskyFile {
                path: path.clone(),
                reason,
            });
        }
    }
    found
}

#[cfg(test)]
pub(crate) mod test_support {
    use std::path::Path;
    use std::process::Command;

    /// Point every git process spawned by this test binary at an empty
    /// config and a fixed commit identity. Safe to call from many threads:
    /// the values are always the same.
    pub fn isolate() {
        let null = if cfg!(windows) { "NUL" } else { "/dev/null" };
        for (key, value) in [
            ("GIT_CONFIG_GLOBAL", null),
            ("GIT_CONFIG_SYSTEM", null),
            ("GIT_AUTHOR_NAME", "Test"),
            ("GIT_AUTHOR_EMAIL", "test@example.com"),
            ("GIT_COMMITTER_NAME", "Test"),
            ("GIT_COMMITTER_EMAIL", "test@example.com"),
            ("GIT_TERMINAL_PROMPT", "0"),
        ] {
            if std::env::var_os(key).as_deref() != Some(std::ffi::OsStr::new(value)) {
                std::env::set_var(key, value);
            }
        }
    }

    /// Isolated git invocation for tests: no user/system config, fixed identity.
    pub fn git(dir: &Path, args: &[&str]) -> std::process::Output {
        isolate();
        let mut command = Command::new("git");
        command
            .args(["-c", "user.name=Test", "-c", "user.email=test@example.com"])
            .args(args)
            .current_dir(dir)
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_CONFIG_SYSTEM", "/dev/null")
            .env("GIT_TERMINAL_PROMPT", "0")
            .env("LC_ALL", "C");
        command.output().expect("run git in test")
    }

    pub fn git_ok(dir: &Path, args: &[&str]) -> String {
        let output = git(dir, args);
        assert!(
            output.status.success(),
            "git {:?} failed: {}{}",
            args,
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        String::from_utf8_lossy(&output.stdout).into_owned()
    }

    /// Create a repo with `main` checked out and one initial commit.
    pub fn init_repo(dir: &Path) {
        isolate();
        std::fs::create_dir_all(dir).unwrap();
        git_ok(dir, &["init", "-b", "main"]);
        std::fs::write(dir.join("README.md"), "hello\n").unwrap();
        git_ok(dir, &["add", "--", "README.md"]);
        git_ok(dir, &["commit", "-m", "initial commit"]);
    }

    /// Create an empty bare repository used as "origin".
    pub fn init_bare(dir: &Path) {
        isolate();
        std::fs::create_dir_all(dir).unwrap();
        git_ok(dir, &["init", "--bare", "-b", "main"]);
    }
}

#[cfg(test)]
mod tests {
    use super::test_support::*;
    use super::*;

    #[test]
    fn parses_porcelain_v2_records() {
        // Fixture written by hand from git's documented format.
        let raw = "# branch.oid 0123456789abcdef0123456789abcdef01234567\0\
# branch.head main\0\
# branch.upstream origin/main\0\
# branch.ab +2 -1\0\
1 .M N... 100644 100644 100644 aaaa bbbb src/app main.rs\0\
1 M. N... 100644 100644 100644 aaaa bbbb staged file.txt\0\
1 D. N... 100644 000000 000000 aaaa 0000 removed.txt\0\
2 R. N... 100644 100644 100644 aaaa bbbb R100 new name.txt\0old name.txt\0\
u UU N... 100644 100644 100644 100644 aaaa bbbb cccc conflict.txt\0\
? untracked dir/ünïcode file.txt\0";
        let status = parse_status(raw.as_bytes());
        assert_eq!(status.branch.as_deref(), Some("main"));
        assert_eq!(status.upstream.as_deref(), Some("origin/main"));
        assert_eq!(status.ahead, 2);
        assert_eq!(status.behind, 1);
        assert_eq!(status.entries.len(), 6);
        assert_eq!(status.unstaged().len(), 1);
        assert_eq!(status.unstaged()[0].path, "src/app main.rs");
        assert_eq!(status.staged().len(), 3);
        assert_eq!(status.staged()[1].kind, ChangeKind::Deleted);
        assert_eq!(status.staged()[2].kind, ChangeKind::Renamed);
        assert_eq!(status.staged()[2].path, "new name.txt");
        assert_eq!(
            status.staged()[2].orig_path.as_deref(),
            Some("old name.txt")
        );
        assert_eq!(status.conflicted().len(), 1);
        assert_eq!(status.conflicted()[0].path, "conflict.txt");
        assert_eq!(status.untracked().len(), 1);
        assert_eq!(status.untracked()[0].path, "untracked dir/ünïcode file.txt");
    }

    #[test]
    fn parses_detached_and_unborn_headers() {
        let unborn = b"# branch.oid (initial)\0# branch.head main\0? a.txt\0";
        let status = parse_status(unborn);
        assert_eq!(status.branch.as_deref(), Some("main"));
        assert!(!status.has_head());
        let detached = b"# branch.oid abc123\0# branch.head (detached)\0";
        let status = parse_status(detached);
        assert!(status.detached);
        assert!(status.branch.is_none());
        assert!(status.label().starts_with("detached at"));
    }

    #[test]
    fn classifies_errors() {
        assert!(matches!(
            classify_error("fatal: Authentication failed for 'https://x'"),
            GitError::AuthFailed(_)
        ));
        assert!(matches!(
            classify_error("fatal: The current branch main has no upstream branch."),
            GitError::NoUpstream
        ));
        assert!(matches!(
            classify_error(" ! [rejected] main -> main (non-fast-forward)"),
            GitError::Rejected(_)
        ));
        assert!(matches!(
            classify_error("fatal: something else"),
            GitError::Other(_)
        ));
    }

    #[test]
    fn validates_ref_names() {
        assert!(validate_ref_name("feature/ok-name").is_ok());
        assert!(validate_ref_name("v1.2.3-rc.1").is_ok());
        assert!(validate_ref_name("--force").is_err());
        assert!(validate_ref_name("a b").is_err());
        assert!(validate_ref_name("a..b").is_err());
        assert!(validate_ref_name("").is_err());
    }

    #[test]
    fn remote_web_urls() {
        assert_eq!(
            remote_web_url("git@github.com:Nothing-central/IDE.git").as_deref(),
            Some("https://github.com/Nothing-central/IDE")
        );
        assert_eq!(
            remote_web_url("https://user@github.com/a/b.git").as_deref(),
            Some("https://github.com/a/b")
        );
        assert_eq!(
            remote_web_url("ssh://git@gitlab.com/group/proj.git").as_deref(),
            Some("https://gitlab.com/group/proj")
        );
        assert_eq!(remote_web_url("/tmp/bare.git"), None);
    }

    #[test]
    fn status_groups_modified_staged_untracked_renamed_deleted_unicode_space() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        init_repo(root);
        std::fs::write(root.join("modified.txt"), "one\n").unwrap();
        std::fs::write(root.join("staged.txt"), "new\n").unwrap();
        std::fs::write(root.join("delete me.txt"), "bye\n").unwrap();
        std::fs::write(root.join("old name.txt"), "rename me\n").unwrap();
        std::fs::write(root.join("ünïcode file.txt"), "unicode\n").unwrap();
        git_ok(
            root,
            &[
                "add",
                "--",
                "modified.txt",
                "staged.txt",
                "delete me.txt",
                "old name.txt",
                "ünïcode file.txt",
            ],
        );
        git_ok(root, &["commit", "-m", "files"]);
        std::fs::write(root.join("modified.txt"), "two\n").unwrap();
        std::fs::write(root.join("staged.txt"), "changed\n").unwrap();
        git_ok(root, &["add", "--", "staged.txt"]);
        git_ok(root, &["mv", "old name.txt", "new name.txt"]);
        std::fs::remove_file(root.join("delete me.txt")).unwrap();
        std::fs::write(root.join("untracked with space.txt"), "x\n").unwrap();
        std::fs::write(root.join("ünïcode untracked.txt"), "y\n").unwrap();

        let repo = GitRepo::open(root).unwrap();
        let status = repo.status().unwrap();
        assert_eq!(status.branch.as_deref(), Some("main"));
        assert!(status.is_dirty());
        let staged_paths = status.staged_paths();
        assert!(staged_paths.contains(&"staged.txt".to_string()));
        assert!(staged_paths.contains(&"new name.txt".to_string()));
        let renamed = status
            .entries
            .iter()
            .find(|e| e.path == "new name.txt")
            .unwrap();
        assert_eq!(renamed.kind, ChangeKind::Renamed);
        assert_eq!(renamed.orig_path.as_deref(), Some("old name.txt"));
        let unstaged: Vec<&str> = status.unstaged().iter().map(|e| e.path.as_str()).collect();
        assert!(unstaged.contains(&"modified.txt"));
        assert!(unstaged.contains(&"delete me.txt"));
        let untracked: Vec<&str> = status.untracked().iter().map(|e| e.path.as_str()).collect();
        assert!(untracked.contains(&"untracked with space.txt"));
        assert!(untracked.contains(&"ünïcode untracked.txt"));
        assert_eq!(status.ahead, 0);
        assert_eq!(status.behind, 0);

        // Stage and unstage round trip.
        repo.stage(&["modified.txt".to_string(), "delete me.txt".to_string()])
            .unwrap();
        let status = repo.status().unwrap();
        assert!(status.staged_paths().contains(&"modified.txt".to_string()));
        repo.unstage(&["staged.txt".to_string()]).unwrap();
        let status = repo.status().unwrap();
        assert!(!status.staged_paths().contains(&"staged.txt".to_string()));
        assert!(status.unstaged().iter().any(|e| e.path == "staged.txt"));
    }

    #[test]
    fn commit_log_diff_and_branches() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        init_repo(root);
        std::fs::write(root.join("app.txt"), "α\nβ\n").unwrap();
        let repo = GitRepo::open(root).unwrap();
        repo.stage(&["app.txt".to_string()]).unwrap();
        let untracked = repo.diff("app.txt", false, true).unwrap();
        assert!(untracked.untracked);
        assert!(untracked.text.contains("@@ -0,0 +1,2 @@"));
        assert!(untracked.text.contains("+α"));
        let staged = repo.diff("app.txt", true, false).unwrap();
        assert!(staged.text.contains("+α"), "{}", staged.text);
        let hash = repo.commit("feat: add app file\n\nbody line").unwrap();
        assert!(!hash.is_empty());
        let log = repo.log(10).unwrap();
        assert_eq!(log.len(), 2);
        assert_eq!(log[0].subject, "feat: add app file");
        assert_eq!(log[0].author, "Test");
        let branches = repo.branches().unwrap();
        assert_eq!(branches.current.as_deref(), Some("main"));
        assert_eq!(branches.local.len(), 1);
        repo.create_branch("feature/thing").unwrap();
        let branches = repo.branches().unwrap();
        assert_eq!(branches.current.as_deref(), Some("feature/thing"));
        repo.switch_branch("main").unwrap();
        assert_eq!(repo.status().unwrap().branch.as_deref(), Some("main"));
        let commit = repo.commit("").unwrap_err();
        assert!(commit.to_string().contains("empty"));
    }

    #[test]
    fn binary_and_large_diffs() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        init_repo(root);
        std::fs::write(root.join("blob.bin"), [0u8, 1, 2, 3, 0, 4]).unwrap();
        std::fs::write(root.join("big.txt"), "x".repeat(DIFF_LIMIT + 5000)).unwrap();
        let repo = GitRepo::open(root).unwrap();
        let binary = repo.diff("blob.bin", false, true).unwrap();
        assert!(binary.binary);
        assert!(binary.text.contains("Binary file"));
        repo.stage(&["big.txt".to_string()]).unwrap();
        let big = repo.diff("big.txt", true, false).unwrap();
        assert!(big.truncated);
        assert!(big.text.contains("diff truncated at 2 MB"));
        assert!(big.text.len() < DIFF_LIMIT + 200);
    }

    #[test]
    fn ahead_behind_push_rejection_and_ff_only_pull() {
        let base = tempfile::tempdir().unwrap();
        let origin = base.path().join("origin.git");
        let work = base.path().join("work");
        let other = base.path().join("other");
        init_repo(&work);
        init_bare(&origin);
        git_ok(
            &work,
            &["remote", "add", "origin", origin.to_str().unwrap()],
        );
        git_ok(&work, &["push", "-u", "origin", "main"]);

        let repo = GitRepo::open(&work).unwrap();
        assert_eq!(
            repo.remote_url("origin").unwrap().as_deref(),
            origin.to_str()
        );
        let status = repo.status().unwrap();
        assert_eq!(status.upstream.as_deref(), Some("origin/main"));
        assert_eq!(status.ahead, 0);
        assert_eq!(status.behind, 0);
        assert_eq!(repo.default_branch().unwrap().as_deref(), Some("main"));

        // Clone to a second working copy and push a commit.
        git_ok(
            base.path(),
            &["clone", origin.to_str().unwrap(), other.to_str().unwrap()],
        );
        std::fs::write(other.join("other.txt"), "from other\n").unwrap();
        git_ok(&other, &["add", "--", "other.txt"]);
        git_ok(&other, &["commit", "-m", "other change"]);
        git_ok(&other, &["push", "origin", "main"]);

        // Fetch updates behind count.
        repo.fetch().unwrap();
        let status = repo.status().unwrap();
        assert_eq!(status.behind, 1);
        assert_eq!(status.ahead, 0);
        // Behind but clean: ff-only pull works.
        repo.pull_ff_only().unwrap();
        assert!(work.join("other.txt").exists());
        assert_eq!(repo.status().unwrap().behind, 0);

        // Push a different commit from work, then a conflicting one from other.
        std::fs::write(work.join("work.txt"), "from work\n").unwrap();
        repo.stage(&["work.txt".to_string()]).unwrap();
        repo.commit("work change").unwrap();
        let status = repo.status().unwrap();
        assert_eq!(status.ahead, 1);
        assert_eq!(status.behind, 0);
        let ahead = repo.commits_between("origin/main", "HEAD").unwrap();
        assert_eq!(ahead.len(), 1);
        assert_eq!(ahead[0].subject, "work change");

        repo.push("main", false).unwrap();
        git_ok(&other, &["pull", "--ff-only"]);

        // Now diverge: each side has a new different commit.
        std::fs::write(work.join("diverge-work.txt"), "w\n").unwrap();
        repo.stage(&["diverge-work.txt".to_string()]).unwrap();
        repo.commit("work diverge").unwrap();
        std::fs::write(other.join("diverge-other.txt"), "o\n").unwrap();
        git_ok(&other, &["add", "--", "diverge-other.txt"]);
        git_ok(&other, &["commit", "-m", "other diverge"]);
        git_ok(&other, &["push", "origin", "main"]);

        // Push is rejected as non-fast-forward.
        let push_error = repo.push("main", false).unwrap_err();
        assert!(
            matches!(push_error, GitError::Rejected(_)),
            "{push_error:?}"
        );
        // ff-only pull refuses divergence.
        repo.fetch().unwrap();
        let status = repo.status().unwrap();
        assert_eq!(status.ahead, 1);
        assert_eq!(status.behind, 1);
        let pull_error = repo.pull_ff_only().unwrap_err();
        assert!(
            pull_error.to_string().contains("fast-forward")
                || pull_error.to_string().contains("diverged"),
            "{pull_error}"
        );
    }

    #[test]
    fn push_without_upstream_sets_it() {
        let base = tempfile::tempdir().unwrap();
        let origin = base.path().join("origin.git");
        let work = base.path().join("work");
        init_repo(&work);
        init_bare(&origin);
        git_ok(
            &work,
            &["remote", "add", "origin", origin.to_str().unwrap()],
        );
        let repo = GitRepo::open(&work).unwrap();
        assert_eq!(repo.push("main", false).unwrap_err(), GitError::NoUpstream);
        repo.push("main", true).unwrap();
        let status = repo.status().unwrap();
        assert_eq!(status.upstream.as_deref(), Some("origin/main"));
    }

    #[test]
    fn dirty_tree_switch_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        init_repo(root);
        let repo = GitRepo::open(root).unwrap();
        repo.create_branch("other").unwrap();
        repo.switch_branch("main").unwrap();
        std::fs::write(root.join("README.md"), "dirty\n").unwrap();
        let error = repo.switch_branch("other").unwrap_err();
        assert!(matches!(error, GitError::Dirty(_)), "{error:?}");
        assert!(error.to_string().contains("uncommitted changes"));
        // Clean the tree and the switch succeeds.
        std::fs::write(root.join("README.md"), "hello\n").unwrap();
        repo.switch_branch("other").unwrap();
        assert_eq!(repo.status().unwrap().branch.as_deref(), Some("other"));
    }

    #[test]
    fn not_a_repo_and_missing_git() {
        let dir = tempfile::tempdir().unwrap();
        let error = GitRepo::open(dir.path()).unwrap_err();
        assert!(matches!(error, GitError::NotARepo(_)), "{error:?}");
        assert!(GitError::GitMissing.to_string().contains("git-scm.com"));
    }

    #[test]
    fn detects_risky_staged_files() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        std::fs::create_dir_all(root.join("node_modules/pkg")).unwrap();
        std::fs::create_dir_all(root.join("target/debug")).unwrap();
        std::fs::create_dir_all(root.join("src")).unwrap();
        std::fs::write(root.join("node_modules/pkg/index.js"), "x").unwrap();
        std::fs::write(root.join("target/debug/out"), "x").unwrap();
        std::fs::write(root.join(".env"), "SECRET=1").unwrap();
        std::fs::write(root.join(".env.local"), "SECRET=2").unwrap();
        std::fs::write(root.join("cert.pem"), "pem").unwrap();
        std::fs::write(root.join("id_rsa"), "ssh").unwrap();
        std::fs::write(root.join("id_rsa.pub"), "ssh pub").unwrap();
        std::fs::write(root.join("server.key"), "key").unwrap();
        std::fs::write(root.join("src/main.rs"), "fn main() {}").unwrap();
        let big = root.join("big.bin");
        let file = std::fs::File::create(&big).unwrap();
        file.set_len(BIG_FILE_BYTES + 1).unwrap();

        let paths = vec![
            "node_modules/pkg/index.js".to_string(),
            "target/debug/out".to_string(),
            ".env".to_string(),
            ".env.local".to_string(),
            "cert.pem".to_string(),
            "id_rsa".to_string(),
            "id_rsa.pub".to_string(),
            "server.key".to_string(),
            "src/main.rs".to_string(),
            "big.bin".to_string(),
        ];
        let risky = risky_files(root, &paths);
        let flagged: Vec<&str> = risky.iter().map(|item| item.path.as_str()).collect();
        assert!(flagged.contains(&"node_modules/pkg/index.js"));
        assert!(flagged.contains(&"target/debug/out"));
        assert!(flagged.contains(&".env"));
        assert!(flagged.contains(&".env.local"));
        assert!(flagged.contains(&"cert.pem"));
        assert!(flagged.contains(&"id_rsa"));
        assert!(flagged.contains(&"id_rsa.pub"));
        assert!(flagged.contains(&"server.key"));
        assert!(flagged.contains(&"big.bin"));
        assert!(!flagged.contains(&"src/main.rs"));
        let big_item = risky.iter().find(|item| item.path == "big.bin").unwrap();
        assert!(big_item.reason.contains("large file"));
    }

    #[test]
    fn tags_local_remote_and_last_tag() {
        let base = tempfile::tempdir().unwrap();
        let origin = base.path().join("origin.git");
        let work = base.path().join("work");
        init_repo(&work);
        init_bare(&origin);
        git_ok(
            &work,
            &["remote", "add", "origin", origin.to_str().unwrap()],
        );
        git_ok(&work, &["push", "-u", "origin", "main"]);
        let repo = GitRepo::open(&work).unwrap();
        assert!(!repo.local_tag_exists("v1.0.0").unwrap());
        assert!(!repo.remote_tag_exists("origin", "v1.0.0").unwrap());
        assert_eq!(repo.last_tag().unwrap(), None);
        git_ok(&work, &["tag", "-a", "v1.0.0", "-m", "Release v1.0.0"]);
        git_ok(&work, &["push", "origin", "v1.0.0"]);
        assert!(repo.local_tag_exists("v1.0.0").unwrap());
        assert!(repo.remote_tag_exists("origin", "v1.0.0").unwrap());
        assert!(!repo.remote_tag_exists("origin", "v1.0").unwrap());
        assert_eq!(repo.last_tag().unwrap().as_deref(), Some("v1.0.0"));
        repo.push_tag("v1.0.0").unwrap();
    }
}
