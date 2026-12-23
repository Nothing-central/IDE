//! Background worker for Git operations.
//!
//! The UI sends a [`GitRequest`] and gets a [`GitEvent`] back. Every request
//! runs on one worker thread; each git call inside has its own timeout. The
//! UI thread therefore never blocks on git or on the network.

use super::{
    run_program, BranchList, CommandLog, CommitInfo, DiffText, GitError, GitRepo, GitStatus,
};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GitRequest {
    InitRepo,
    Status,
    Stage(Vec<String>),
    Unstage(Vec<String>),
    Diff {
        path: String,
        staged: bool,
        untracked: bool,
    },
    Commit(String),
    Fetch,
    Pull,
    Push {
        branch: String,
        set_upstream: bool,
    },
    PushTag(String),
    Branches,
    Switch(String),
    CreateBranch(String),
    PushInfo,
    Log,
}

impl GitRequest {
    /// Short label for the spinner and status bar.
    pub fn label(&self) -> &'static str {
        match self {
            GitRequest::InitRepo => "git init",
            GitRequest::Status => "git status",
            GitRequest::Stage(_) => "git add",
            GitRequest::Unstage(_) => "git restore --staged",
            GitRequest::Diff { .. } => "git diff",
            GitRequest::Commit(_) => "git commit",
            GitRequest::Fetch => "git fetch",
            GitRequest::Pull => "git pull --ff-only",
            GitRequest::Push { .. } => "git push",
            GitRequest::PushTag(_) => "git push tag",
            GitRequest::Branches => "git branch",
            GitRequest::Switch(_) => "git switch",
            GitRequest::CreateBranch(_) => "git switch -c",
            GitRequest::PushInfo => "git push preview",
            GitRequest::Log => "git log",
        }
    }
}

/// Everything the push confirmation dialog needs.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PushInfo {
    pub branch: String,
    pub upstream: Option<String>,
    pub remote_url: Option<String>,
    pub default_branch: Option<String>,
    pub commits: Vec<CommitInfo>,
}

impl PushInfo {
    pub fn is_default_branch(&self) -> bool {
        self.default_branch
            .as_deref()
            .is_some_and(|default| default == self.branch)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GitResponse {
    Status(Result<GitStatus, GitError>),
    Unit(Result<(), GitError>),
    Text(Result<String, GitError>),
    Diff(Result<DiffText, GitError>),
    Branches(Result<BranchList, GitError>),
    PushInfo(Result<PushInfo, GitError>),
    Log(Result<Vec<CommitInfo>, GitError>),
}

#[derive(Debug, Clone)]
pub struct GitEvent {
    pub request: GitRequest,
    pub response: GitResponse,
    pub logs: Vec<CommandLog>,
}

/// Execute one request synchronously. Used by the worker and by tests.
pub fn run_request(root: &Path, request: &GitRequest) -> GitEvent {
    let logs = Arc::new(Mutex::new(Vec::new()));
    if matches!(request, GitRequest::InitRepo) {
        let result = (|| {
            let program = super::git_program()?;
            let output = run_program(
                &program,
                &["init".to_string()],
                root,
                super::DEFAULT_TIMEOUT,
            )?;
            if let Ok(mut guard) = logs.lock() {
                guard.push(CommandLog {
                    args: "git init".to_string(),
                    success: output.success,
                    stdout: super::cap_log(&output.stdout),
                    stderr: super::cap_log(&output.stderr),
                });
            }
            if output.success {
                Ok(())
            } else {
                Err(GitError::Other(output.combined()))
            }
        })();
        let logs = logs.lock().map(|guard| guard.clone()).unwrap_or_default();
        return GitEvent {
            request: request.clone(),
            response: GitResponse::Unit(result),
            logs,
        };
    }
    let repo_result = GitRepo::open_with_log(root, Some(logs.clone()));
    let response = match repo_result {
        Err(error) => error_response(request, error),
        Ok(repo) => match request {
            GitRequest::Status => GitResponse::Status(repo.status()),
            GitRequest::Stage(paths) => GitResponse::Unit(repo.stage(paths)),
            GitRequest::Unstage(paths) => GitResponse::Unit(repo.unstage(paths)),
            GitRequest::Diff {
                path,
                staged,
                untracked,
            } => GitResponse::Diff(repo.diff(path, *staged, *untracked)),
            GitRequest::Commit(message) => GitResponse::Text(repo.commit(message)),
            GitRequest::Fetch => GitResponse::Text(repo.fetch()),
            GitRequest::Pull => GitResponse::Text(repo.pull_ff_only()),
            GitRequest::Push {
                branch,
                set_upstream,
            } => GitResponse::Text(repo.push(branch, *set_upstream)),
            GitRequest::PushTag(tag) => GitResponse::Text(repo.push_tag(tag)),
            GitRequest::Branches => GitResponse::Branches(repo.branches()),
            GitRequest::Switch(name) => GitResponse::Unit(repo.switch_branch(name)),
            GitRequest::CreateBranch(name) => GitResponse::Unit(repo.create_branch(name)),
            GitRequest::PushInfo => GitResponse::PushInfo(push_info(&repo)),
            GitRequest::Log => GitResponse::Log(repo.log(50)),
            GitRequest::InitRepo => {
                unreachable!("InitRepo is handled before opening an existing repo")
            }
        },
    };
    let logs = logs.lock().map(|guard| guard.clone()).unwrap_or_default();
    GitEvent {
        request: request.clone(),
        response,
        logs,
    }
}

fn error_response(request: &GitRequest, error: GitError) -> GitResponse {
    match request {
        GitRequest::InitRepo | GitRequest::Status => GitResponse::Status(Err(error)),
        GitRequest::Stage(_)
        | GitRequest::Unstage(_)
        | GitRequest::Switch(_)
        | GitRequest::CreateBranch(_) => GitResponse::Unit(Err(error)),
        GitRequest::Diff { .. } => GitResponse::Diff(Err(error)),
        GitRequest::Branches => GitResponse::Branches(Err(error)),
        GitRequest::PushInfo => GitResponse::PushInfo(Err(error)),
        GitRequest::Log => GitResponse::Log(Err(error)),
        GitRequest::Commit(_)
        | GitRequest::Fetch
        | GitRequest::Pull
        | GitRequest::Push { .. }
        | GitRequest::PushTag(_) => GitResponse::Text(Err(error)),
    }
}

fn push_info(repo: &GitRepo) -> Result<PushInfo, GitError> {
    let status = repo.status()?;
    let branches = repo.branches()?;
    let branch = status.branch.clone().or(branches.current).ok_or_else(|| {
        GitError::Dirty("Cannot push a detached HEAD. Check out a branch.".into())
    })?;
    let remote_url = repo.remote_url("origin")?;
    let default_branch = repo.default_branch()?;
    let commits = if let Some(upstream) = &status.upstream {
        // Local refs are present without a fetch; the upstream may be one
        // fetch behind, which is fine for a preview.
        repo.commits_between(upstream, "HEAD").unwrap_or_default()
    } else {
        repo.commits_between("", "HEAD")
            .unwrap_or_else(|_| repo.log(50).unwrap_or_default())
    };
    Ok(PushInfo {
        branch,
        upstream: status.upstream,
        remote_url,
        default_branch,
        commits,
    })
}

struct Job {
    root: PathBuf,
    request: GitRequest,
}

/// Worker that runs git requests off the UI thread. Requests are queued in
/// order so the UI can ask for a status refresh right after an action.
pub struct GitWorker {
    tx: Sender<Job>,
    rx: Receiver<GitEvent>,
    pending: usize,
}

impl GitWorker {
    pub fn new() -> Self {
        let (job_tx, job_rx) = mpsc::channel::<Job>();
        let (event_tx, event_rx) = mpsc::channel::<GitEvent>();
        std::thread::spawn(move || {
            while let Ok(job) = job_rx.recv() {
                let event = run_request(&job.root, &job.request);
                if event_tx.send(event).is_err() {
                    break;
                }
            }
        });
        GitWorker {
            tx: job_tx,
            rx: event_rx,
            pending: 0,
        }
    }

    /// Queue a request. The worker runs queued requests in order.
    pub fn send(&mut self, root: &Path, request: GitRequest) -> bool {
        let job = Job {
            root: root.to_path_buf(),
            request,
        };
        if self.tx.send(job).is_err() {
            return false;
        }
        self.pending += 1;
        true
    }

    pub fn is_busy(&self) -> bool {
        self.pending > 0
    }

    /// Collect finished events.
    pub fn poll(&mut self) -> Vec<GitEvent> {
        let mut events = Vec::new();
        while let Ok(event) = self.rx.try_recv() {
            self.pending = self.pending.saturating_sub(1);
            events.push(event);
        }
        events
    }
}

impl Default for GitWorker {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::super::test_support::*;
    use super::*;

    fn wait_for(worker: &mut GitWorker) -> GitEvent {
        for _ in 0..400 {
            let events = worker.poll();
            if let Some(event) = events.into_iter().next() {
                return event;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        panic!("git worker did not answer");
    }

    #[test]
    fn worker_runs_requests_and_reports_errors() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        init_repo(root);
        let mut worker = GitWorker::new();
        assert!(worker.send(root, GitRequest::Status));
        // A second request is queued and does not get refused.
        assert!(worker.send(root, GitRequest::Log));
        let first = wait_for(&mut worker);
        let second = wait_for(&mut worker);
        let mut seen = vec![first.request.clone(), second.request.clone()];
        seen.sort_by_key(|request| match request {
            GitRequest::Status => 0,
            _ => 1,
        });
        assert_eq!(seen, vec![GitRequest::Status, GitRequest::Log]);
        assert!(!worker.is_busy());
        // Re-run the status event checks below.
        assert!(worker.send(root, GitRequest::Status));
        let event = wait_for(&mut worker);
        assert_eq!(event.request, GitRequest::Status);
        match event.response {
            GitResponse::Status(Ok(status)) => {
                assert_eq!(status.branch.as_deref(), Some("main"));
                assert!(!status.is_dirty());
            }
            other => panic!("unexpected response: {other:?}"),
        }
        assert!(!event.logs.is_empty());
        assert!(event.logs[0].args.contains("status --porcelain=v2"));

        // Non-repo folder gives a structured error.
        let other = tempfile::tempdir().unwrap();
        assert!(worker.send(other.path(), GitRequest::Status));
        let event = wait_for(&mut worker);
        assert!(matches!(
            event.response,
            GitResponse::Status(Err(GitError::NotARepo(_)))
        ));

        // Push info on a repo without origin works and lists commits.
        assert!(worker.send(root, GitRequest::PushInfo));
        let event = wait_for(&mut worker);
        match event.response {
            GitResponse::PushInfo(Ok(info)) => {
                assert_eq!(info.branch, "main");
                assert_eq!(info.commits.len(), 1);
                assert_eq!(info.default_branch.as_deref(), Some("main"));
                assert!(info.is_default_branch());
            }
            other => panic!("unexpected response: {other:?}"),
        }

        // InitRepo initializes an empty folder, after which Status works.
        let empty = tempfile::tempdir().unwrap();
        assert!(worker.send(empty.path(), GitRequest::InitRepo));
        let event = wait_for(&mut worker);
        assert!(
            matches!(event.response, GitResponse::Unit(Ok(()))),
            "{:?}",
            event.response
        );
        assert!(worker.send(empty.path(), GitRequest::Status));
        let event = wait_for(&mut worker);
        assert!(matches!(event.response, GitResponse::Status(Ok(_))));
    }
}
