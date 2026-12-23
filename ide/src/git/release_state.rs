//! UI state and background jobs for the Release helper.
//!
//! Preflight (with the optional test command), the dry run, and the real
//! release all run on a worker thread. Events carry a generation number so a
//! result from an old folder or version is ignored.

use super::release::{
    self, BumpKind, Check, ProjectInfo, ReleaseOutcome, ReleasePlan, ReleaseSettings,
};
use super::GitRepo;
use std::path::Path;
use std::sync::mpsc::{self, Receiver, Sender};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReleaseJob {
    Preflight,
    DryRun,
    Execute,
}

impl ReleaseJob {
    pub fn label(self) -> &'static str {
        match self {
            ReleaseJob::Preflight => "release preflight",
            ReleaseJob::DryRun => "release dry run",
            ReleaseJob::Execute => "release",
        }
    }
}

pub enum ReleaseEventKind {
    Log(String),
    Preflight {
        checks: Vec<Check>,
        draft: Result<String, String>,
        version: String,
    },
    Plan {
        result: Result<ReleasePlan, String>,
    },
    Executed {
        outcome: ReleaseOutcome,
    },
}

pub struct ReleaseEvent {
    pub generation: u64,
    pub kind: ReleaseEventKind,
}

pub struct ReleaseState {
    pub project: Option<Result<ProjectInfo, String>>,
    pub bump_kind: BumpKind,
    pub custom_version: String,
    pub checks: Vec<Check>,
    pub checks_version: Option<String>,
    pub changelog: String,
    pub changelog_edited: bool,
    pub plan: Option<ReleasePlan>,
    pub outcome: Option<ReleaseOutcome>,
    pub log: String,
    pub busy: Option<ReleaseJob>,
    pub error: Option<String>,
    pub confirm_input: String,
    pub show_confirm: bool,
    generation: u64,
    tx: Sender<ReleaseEvent>,
    rx: Receiver<ReleaseEvent>,
}

impl Default for ReleaseState {
    fn default() -> Self {
        Self::new()
    }
}

impl ReleaseState {
    pub fn new() -> Self {
        let (tx, rx) = mpsc::channel();
        ReleaseState {
            project: None,
            bump_kind: BumpKind::Patch,
            custom_version: String::new(),
            checks: Vec::new(),
            checks_version: None,
            changelog: String::new(),
            changelog_edited: false,
            plan: None,
            outcome: None,
            log: String::new(),
            busy: None,
            error: None,
            confirm_input: String::new(),
            show_confirm: false,
            generation: 0,
            tx,
            rx,
        }
    }

    /// Re-detect the project when the folder changes. Stale worker events are
    /// dropped through the generation counter.
    pub fn reset_for_root(&mut self, root: &Path) {
        self.generation += 1;
        self.project = Some(release::detect_project(root));
        self.checks.clear();
        self.checks_version = None;
        self.changelog.clear();
        self.changelog_edited = false;
        self.plan = None;
        self.outcome = None;
        self.log.clear();
        self.busy = None;
        self.error = None;
        self.confirm_input.clear();
        self.show_confirm = false;
    }

    pub fn project_info(&self) -> Option<&ProjectInfo> {
        self.project
            .as_ref()
            .and_then(|result| result.as_ref().ok())
    }

    /// Version that the selected bump would produce.
    pub fn preview_version(&self) -> Result<String, String> {
        let project = self
            .project
            .as_ref()
            .ok_or_else(|| "No project detected yet".to_string())?
            .as_ref()
            .map_err(|error| error.clone())?;
        match self.bump_kind {
            BumpKind::Custom => release::bump_version(
                &project.current_version,
                &self.bump_kind,
                Some(&self.custom_version),
            ),
            _ => release::bump_version(&project.current_version, &self.bump_kind, None),
        }
    }

    /// Call when the bump kind or custom version changes.
    pub fn invalidate_for_version_change(&mut self) {
        let new_version = self.preview_version().ok();
        if self.checks_version != new_version {
            self.checks.clear();
            self.checks_version = None;
            self.plan = None;
            self.outcome = None;
            self.changelog.clear();
            self.changelog_edited = false;
            self.confirm_input.clear();
        }
    }

    pub fn preflight_passed(&self) -> bool {
        !self.checks.is_empty() && release::preflight_passed(&self.checks)
    }

    fn send_event(&self, event: ReleaseEvent) {
        let _ = self.tx.send(event);
    }

    fn start(&mut self, job: ReleaseJob) -> Option<u64> {
        if self.busy.is_some() {
            return None;
        }
        self.busy = Some(job);
        self.error = None;
        Some(self.generation)
    }

    /// Run preflight checks on a worker thread and draft the changelog.
    pub fn start_preflight(&mut self, root: &Path, settings: &ReleaseSettings, date: &str) -> bool {
        let Some(generation) = self.start(ReleaseJob::Preflight) else {
            return false;
        };
        let Ok(version) = self.preview_version() else {
            self.busy = None;
            return false;
        };
        let Some(project) = self.project_info().cloned() else {
            self.busy = None;
            return false;
        };
        let root = root.to_path_buf();
        let settings = settings.clone();
        let date = date.to_string();
        let tx = self.tx.clone();
        std::thread::spawn(move || {
            let log_tx = tx.clone();
            let log = move |line: String| {
                let _ = log_tx.send(ReleaseEvent {
                    generation,
                    kind: ReleaseEventKind::Log(line),
                });
            };
            let checks = release::preflight(&root, &project, &version, &settings, &log);
            let draft = match GitRepo::open(&root) {
                Ok(repo) => release::draft_changelog(&repo, &version, &date),
                Err(error) => Err(error.to_string()),
            };
            let _ = tx.send(ReleaseEvent {
                generation,
                kind: ReleaseEventKind::Preflight {
                    checks,
                    draft,
                    version,
                },
            });
        });
        true
    }

    /// Build the plan without changing anything (dry run).
    pub fn start_dry_run(&mut self, root: &Path, date: &str) -> bool {
        let Some(generation) = self.start(ReleaseJob::DryRun) else {
            return false;
        };
        let Ok(version) = self.preview_version() else {
            self.busy = None;
            return false;
        };
        let Some(project) = self.project_info().cloned() else {
            self.busy = None;
            return false;
        };
        let root = root.to_path_buf();
        let edited = self.changelog_edited && !self.changelog.trim().is_empty();
        let changelog = self.changelog.clone();
        let date = date.to_string();
        let tx = self.tx.clone();
        std::thread::spawn(move || {
            let result = (|| -> Result<ReleasePlan, String> {
                let entry = if edited {
                    changelog
                } else {
                    let repo = GitRepo::open(&root).map_err(|error| error.to_string())?;
                    release::draft_changelog(&repo, &version, &date)?
                };
                release::build_plan(&root, &project, &version, &entry)
            })();
            let _ = tx.send(ReleaseEvent {
                generation,
                kind: ReleaseEventKind::Plan { result },
            });
        });
        true
    }

    /// Execute the current plan. The plan is never undone automatically.
    pub fn start_execute(&mut self, root: &Path) -> bool {
        let Some(plan) = self.plan.clone() else {
            self.error = Some("Run a dry run first to build the release plan".into());
            return false;
        };
        let Some(generation) = self.start(ReleaseJob::Execute) else {
            return false;
        };
        let Some(project) = self.project_info().cloned() else {
            self.busy = None;
            return false;
        };
        let root = root.to_path_buf();
        let tx = self.tx.clone();
        std::thread::spawn(move || {
            let log_tx = tx.clone();
            let log = move |line: String| {
                let _ = log_tx.send(ReleaseEvent {
                    generation,
                    kind: ReleaseEventKind::Log(line),
                });
            };
            let outcome = release::execute_plan(&root, &project, &plan, &log);
            let _ = tx.send(ReleaseEvent {
                generation,
                kind: ReleaseEventKind::Executed { outcome },
            });
        });
        true
    }

    /// Drain worker events. Returns true when a repaint is needed.
    pub fn poll(&mut self) -> bool {
        let mut changed = false;
        while let Ok(event) = self.rx.try_recv() {
            changed = true;
            if event.generation != self.generation {
                continue;
            }
            match event.kind {
                ReleaseEventKind::Log(line) => {
                    self.push_log(&line);
                }
                ReleaseEventKind::Preflight {
                    checks,
                    draft,
                    version,
                } => {
                    self.busy = None;
                    self.checks_version = Some(version);
                    self.checks = checks;
                    match draft {
                        Ok(draft) => {
                            if !self.changelog_edited {
                                self.changelog = draft;
                            }
                        }
                        Err(error) => {
                            if !self.changelog_edited {
                                self.changelog.clear();
                            }
                            self.push_log(&format!("Changelog draft failed: {error}"));
                        }
                    }
                }
                ReleaseEventKind::Plan { result } => {
                    self.busy = None;
                    match result {
                        Ok(plan) => {
                            if !self.changelog_edited {
                                self.changelog = plan.changelog_entry.clone();
                            }
                            // The GitHub release URL is useful even when the
                            // step itself was skipped.
                            if plan.release_url.is_none() && !plan.gh_available {
                                self.push_log(
                                    "gh is not available: create the GitHub release by hand.",
                                );
                            }
                            self.plan = Some(plan);
                            self.error = None;
                        }
                        Err(error) => {
                            self.plan = None;
                            self.error = Some(error);
                        }
                    }
                }
                ReleaseEventKind::Executed { outcome } => {
                    self.busy = None;
                    if let Some(error) = &outcome.error {
                        self.push_log(&format!("Release failed: {error}"));
                    }
                    if outcome.failed {
                        for line in &outcome.manual_undo {
                            self.push_log(&format!("manual undo: {line}"));
                        }
                    }
                    self.outcome = Some(outcome);
                }
            }
        }
        changed
    }

    fn push_log(&mut self, line: &str) {
        self.log.push_str(line);
        if !self.log.ends_with('\n') {
            self.log.push('\n');
        }
        const LIMIT: usize = 60_000;
        if self.log.len() > LIMIT {
            let mut cut = self.log.len() - LIMIT;
            while cut < self.log.len() && !self.log.is_char_boundary(cut) {
                cut += 1;
            }
            self.log.drain(..cut);
        }
    }
}
