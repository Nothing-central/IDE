//! Bridge between `IdeApp` state and the Git worker / Release state.
//!
//! The UI calls the small `git_*` helpers here. All git work is queued on the
//! worker thread in `git::worker`; responses are applied in `poll_git`.

use crate::app::IdeApp;
use crate::git::release::ReleaseSettings;
use crate::git::worker::{GitEvent, GitRequest, GitResponse, PushInfo};
use crate::git::{BranchList, DiffSelection, GitError};
use std::time::{Duration, Instant};

/// State for the push confirmation dialog.
#[derive(Debug, Clone)]
pub struct PushDialog {
    pub info: PushInfo,
    pub set_upstream: bool,
    pub confirm_default: bool,
}

impl IdeApp {
    /// Clear git state when the open folder changes.
    pub fn reset_git_state_for_root(&mut self) {
        self.git_available = crate::git::git_available();
        self.git_status = None;
        self.git_status_error = None;
        self.git_branches = BranchList::default();
        self.git_diff = None;
        self.git_selected = None;
        self.git_history.clear();
        self.git_command_log.clear();
        self.git_error_banner = None;
        self.git_message = None;
        self.commit_confirm = None;
        self.push_dialog = None;
        self.push_preview_pending = false;
        self.git_last_refresh = Instant::now() - Duration::from_secs(60);
        self.release.reset_for_root(&self.project_root);
    }

    /// Queue a status, branches and log refresh. Debounced by the caller.
    pub fn git_refresh(&mut self) {
        self.git_last_refresh = Instant::now();
        if !self.git_available {
            return;
        }
        let root = self.project_root.clone();
        self.git_worker.send(&root, GitRequest::Status);
        self.git_worker.send(&root, GitRequest::Branches);
        self.git_worker.send(&root, GitRequest::Log);
    }

    /// Called from the UI loop when the Git tab is visible.
    pub fn maybe_auto_refresh_git(&mut self, focused: bool) {
        if self.sidebar_tab != crate::app::SidebarTab::Git
            || !self.settings.layout.sidebar_visible
            || !self.git_available
        {
            return;
        }
        if self.git_worker.is_busy() {
            return;
        }
        let elapsed = self.git_last_refresh.elapsed();
        // On focus: at most once per second. While focused and visible: at
        // most once every 5 seconds.
        if (focused && elapsed >= Duration::from_secs(1)) || elapsed >= Duration::from_secs(5) {
            self.git_refresh();
        }
    }

    /// Show the diff for one changed path.
    pub fn git_select_path(&mut self, path: String, staged: bool, untracked: bool) {
        self.git_selected = Some(DiffSelection {
            path: path.clone(),
            staged,
            untracked,
        });
        self.git_diff = None;
        let root = self.project_root.clone();
        self.git_worker.send(
            &root,
            GitRequest::Diff {
                path,
                staged,
                untracked,
            },
        );
    }

    /// Ask the worker for the push preview (branch, remote, commits going out).
    pub fn git_request_push_preview(&mut self) {
        self.git_error_banner = None;
        self.git_message = None;
        if !self.git_available {
            return;
        }
        self.push_preview_pending = true;
        let root = self.project_root.clone();
        self.git_worker.send(&root, GitRequest::PushInfo);
    }

    /// Settings section for the release helper.
    pub fn release_settings(&self) -> ReleaseSettings {
        self.settings.release.clone()
    }

    /// Drain worker events and apply them to the UI state.
    pub fn poll_git(&mut self) {
        let events = self.git_worker.poll();
        for event in events {
            self.apply_git_event(event);
        }
    }

    fn apply_git_event(&mut self, event: GitEvent) {
        for log in event.logs {
            self.git_command_log.push(log);
        }
        const LOG_ENTRIES: usize = 80;
        if self.git_command_log.len() > LOG_ENTRIES {
            let remove = self.git_command_log.len() - LOG_ENTRIES;
            self.git_command_log.drain(..remove);
        }
        match event.response {
            GitResponse::Status(result) => match result {
                Ok(status) => {
                    self.git_status = Some(status);
                    self.git_status_error = None;
                }
                Err(error) => {
                    self.git_status = None;
                    self.git_status_error = Some(error);
                    self.git_branches = BranchList::default();
                    self.git_history.clear();
                }
            },
            GitResponse::Unit(result) => match result {
                Ok(()) => {
                    let initialized = matches!(event.request, GitRequest::InitRepo);
                    self.git_error_banner = None;
                    if initialized {
                        self.git_status_error = None;
                        self.git_message = Some("Initialized empty git repository".into());
                    }
                    self.after_git_action();
                }
                Err(error) => {
                    self.git_message = None;
                    self.git_error_banner = Some(error);
                }
            },
            GitResponse::Text(result) => {
                let is_commit = matches!(event.request, GitRequest::Commit(_));
                let is_push = matches!(event.request, GitRequest::Push { .. });
                match result {
                    Ok(text) => {
                        self.git_error_banner = None;
                        if is_commit {
                            self.git_commit_message.clear();
                            let hash = text.trim();
                            self.git_message = Some(format!("Committed {hash}"));
                        } else {
                            let first = text
                                .lines()
                                .find(|line| !line.trim().is_empty())
                                .unwrap_or("Done")
                                .trim()
                                .to_string();
                            self.git_message = Some(if is_push {
                                format!("Push finished: {first}")
                            } else {
                                first
                            });
                        }
                        if is_push {
                            self.push_dialog = None;
                        }
                        self.after_git_action();
                    }
                    Err(error) => {
                        self.git_message = None;
                        self.git_error_banner = Some(error);
                        if is_push || is_commit {
                            // Keep the dialogs closed; the error banner is
                            // shown in the panel with the terminal button.
                            self.push_dialog = None;
                        }
                    }
                }
            }
            GitResponse::Diff(result) => match result {
                Ok(diff) => {
                    let matches_selection = self.git_selected.as_ref().is_some_and(|selection| {
                        selection.path == diff.path
                            && selection.staged == diff.staged
                            && selection.untracked == diff.untracked
                    });
                    if matches_selection {
                        self.git_diff = Some(diff);
                    }
                }
                Err(error) => {
                    self.git_diff = None;
                    self.git_error_banner = Some(error);
                }
            },
            GitResponse::Branches(result) => {
                if let Ok(list) = result {
                    self.git_branches = list;
                }
            }
            GitResponse::PushInfo(result) => {
                if self.push_preview_pending {
                    self.push_preview_pending = false;
                    match result {
                        Ok(info) => {
                            self.push_dialog = Some(PushDialog {
                                set_upstream: info.upstream.is_none(),
                                info,
                                confirm_default: false,
                            });
                        }
                        Err(error) => {
                            self.git_error_banner = Some(error);
                        }
                    }
                }
            }
            GitResponse::Log(result) => {
                if let Ok(commits) = result {
                    self.git_history = commits;
                }
            }
        }
    }

    /// Refresh everything that can change after a git action.
    fn after_git_action(&mut self) {
        let root = self.project_root.clone();
        if let Some(selection) = self.git_selected.clone() {
            self.git_worker.send(
                &root,
                GitRequest::Diff {
                    path: selection.path,
                    staged: selection.staged,
                    untracked: selection.untracked,
                },
            );
        }
        self.git_last_refresh = Instant::now();
        self.git_worker.send(&root, GitRequest::Status);
        self.git_worker.send(&root, GitRequest::Branches);
        self.git_worker.send(&root, GitRequest::Log);
    }

    /// Drain release worker events.
    pub fn poll_release(&mut self) -> bool {
        self.release.poll()
    }
}
