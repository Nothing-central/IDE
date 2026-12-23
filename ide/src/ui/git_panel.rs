//! Git panel, push/commit/release confirmation dialogs.
//!
//! The panel is intentionally thin: every git call is queued on the git
//! worker through `git_bridge.rs`, and all parsing lives in `git/mod.rs`.

use crate::app::IdeApp;
use crate::git::release::{self, BumpKind, CheckStatus, ProjectKind};
use crate::git::worker::GitRequest;
use crate::git::{ChangeKind, GitError, StatusEntry};
use crate::theme;
use eframe::egui::{self, Align2, RichText};

pub fn show(app: &mut IdeApp, ui: &mut egui::Ui) {
    theme::section_label(ui, "Git");
    ui.add_space(4.0);
    if !app.git_available {
        ui.label(
            RichText::new("Git is not installed or not on PATH.")
                .small()
                .color(theme::text_muted()),
        );
        ui.add_space(4.0);
        if ui.button("Download Git").clicked() {
            open_browser(app, "https://git-scm.com/downloads");
        }
        return;
    }
    if matches!(app.git_status_error, Some(GitError::NotARepo(_))) {
        let folder = app.project_root.display().to_string();
        ui.label(
            RichText::new(format!("{folder} is not a git repository."))
                .small()
                .color(theme::text_muted()),
        );
        ui.add_space(4.0);
        if ui.button("Initialize repository").clicked() {
            app.git_error_banner = None;
            let root = app.project_root.clone();
            app.git_worker.send(&root, GitRequest::InitRepo);
        }
        return;
    }
    if let Some(error) = &app.git_status_error {
        ui.label(RichText::new(error.to_string()).small().color(theme::err()));
        if ui.small_button("Retry").clicked() {
            app.git_refresh();
        }
        return;
    }
    if app.git_status.is_none() {
        ui.horizontal(|ui| {
            ui.spinner();
            ui.label(
                RichText::new("Reading git status…")
                    .small()
                    .color(theme::text_muted()),
            );
        });
        return;
    }

    egui::ScrollArea::vertical()
        .id_salt("git_panel_scroll")
        .auto_shrink([false, false])
        .show(ui, |ui| {
            toolbar(app, ui);
            ui.add_space(6.0);
            commit_box(app, ui);
            ui.add_space(6.0);
            changes(app, ui);
            ui.add_space(6.0);
            history(app, ui);
            ui.add_space(6.0);
            release_section(app, ui);
        });
}

fn open_browser(app: &mut IdeApp, url: &str) {
    match crate::process::open_in_browser(url) {
        Ok(()) => app.status_message = Some((format!("Opened {url} in browser"), false)),
        Err(error) => app.status_message = Some((error, true)),
    }
}

fn toolbar(app: &mut IdeApp, ui: &mut egui::Ui) {
    let busy = app.git_worker.is_busy();
    let status = app.git_status.clone();
    let current_branch = status.as_ref().and_then(|status| status.branch.clone());
    let dirty = status.as_ref().is_some_and(|status| status.is_dirty());

    ui.horizontal(|ui| {
        let label = current_branch
            .clone()
            .unwrap_or_else(|| status.as_ref().map(|s| s.label()).unwrap_or_default());
        egui::ComboBox::from_id_salt("git_branch_picker")
            .width(150.0)
            .selected_text(RichText::new(format!("⑂ {label}")).small().color(theme::text()))
            .show_ui(ui, |ui| {
                let branches = app.git_branches.clone();
                let mut switch_to: Option<String> = None;
                for branch in &branches.local {
                    let text = if branch.current {
                        format!("{} (current)", branch.name)
                    } else {
                        branch.name.clone()
                    };
                    if ui.selectable_label(branch.current, text).clicked() && !branch.current {
                        switch_to = Some(branch.name.clone());
                        ui.close();
                    }
                }
                if !branches.remote.is_empty() {
                    ui.separator();
                    ui.label(RichText::new("Remote branches").small().color(theme::text_muted()));
                    for remote in &branches.remote {
                        if ui.selectable_label(false, remote).clicked() {
                            let local = remote
                                .split_once('/')
                                .map(|(_, name)| name.to_string())
                                .unwrap_or_else(|| remote.clone());
                            switch_to = Some(local);
                            ui.close();
                        }
                    }
                }
                if let Some(target) = switch_to {
                    if dirty {
                        app.git_error_banner = Some(GitError::Dirty(format!(
                            "Cannot switch to {target}: the working tree has uncommitted changes. Commit or discard them first."
                        )));
                    } else {
                        app.git_error_banner = None;
                        let root = app.project_root.clone();
                        app.git_worker.send(&root, GitRequest::Switch(target));
                    }
                }
            });
        if busy {
            ui.spinner();
        }
    });

    ui.horizontal(|ui| {
        if ui
            .add_enabled(!busy, egui::Button::new("Fetch").small())
            .on_hover_text("git fetch --prune")
            .clicked()
        {
            app.git_error_banner = None;
            app.git_message = None;
            let root = app.project_root.clone();
            app.git_worker.send(&root, GitRequest::Fetch);
        }
        if ui
            .add_enabled(!busy, egui::Button::new("Pull").small())
            .on_hover_text("git pull --ff-only")
            .clicked()
        {
            app.git_error_banner = None;
            app.git_message = None;
            let root = app.project_root.clone();
            app.git_worker.send(&root, GitRequest::Pull);
        }
        if ui
            .add_enabled(!busy, egui::Button::new("Push…").small())
            .on_hover_text("Review branch, remote and commits before pushing")
            .clicked()
        {
            app.git_request_push_preview();
        }
        if ui
            .add_enabled(!busy, egui::Button::new("Refresh").small())
            .clicked()
        {
            app.git_refresh();
        }
    });

    ui.add_space(4.0);
    ui.horizontal(|ui| {
        let response = ui.add(
            egui::TextEdit::singleline(&mut app.git_branch_new)
                .hint_text("New branch name")
                .desired_width(140.0),
        );
        let create = ui
            .add_enabled(
                !busy && !app.git_branch_new.trim().is_empty(),
                egui::Button::new("Create").small(),
            )
            .on_hover_text("git switch -c <name> from the current HEAD")
            .clicked()
            || (response.lost_focus()
                && ui.input(|i| i.key_pressed(egui::Key::Enter))
                && !app.git_branch_new.trim().is_empty());
        if create {
            let name = app.git_branch_new.trim().to_string();
            app.git_branch_new.clear();
            app.git_error_banner = None;
            let root = app.project_root.clone();
            app.git_worker.send(&root, GitRequest::CreateBranch(name));
        }
    });

    if let Some(message) = app.git_message.clone() {
        ui.label(RichText::new(message).small().color(theme::ok()));
    }
    if let Some(error) = app.git_error_banner.clone() {
        ui.label(RichText::new(error.to_string()).small().color(theme::err()));
        if matches!(error, GitError::AuthFailed(_)) {
            if ui.small_button("Open terminal here").clicked() {
                app.settings.layout.bottom_panel_visible = true;
                app.bottom_tab = crate::app::BottomTab::Terminal;
            }
        }
    }
}

fn commit_box(app: &mut IdeApp, ui: &mut egui::Ui) {
    let status = app.git_status.clone();
    let staged_paths = status
        .as_ref()
        .map(|status| status.staged_paths())
        .unwrap_or_default();
    let has_staged = !staged_paths.is_empty();
    let busy = app.git_worker.is_busy();
    theme::section_label(ui, "Commit");
    ui.add(
        egui::TextEdit::multiline(&mut app.git_commit_message)
            .hint_text("Commit message")
            .desired_rows(2)
            .desired_width(f32::INFINITY),
    );
    ui.horizontal(|ui| {
        let can_commit = has_staged && !app.git_commit_message.trim().is_empty() && !busy;
        if ui
            .add_enabled(can_commit, egui::Button::new("Commit"))
            .on_hover_text("Commit the staged changes")
            .clicked()
        {
            let risky = crate::git::risky_files(&app.project_root, &staged_paths);
            if risky.is_empty() {
                app.git_error_banner = None;
                app.git_message = None;
                let message = app.git_commit_message.clone();
                let root = app.project_root.clone();
                app.git_worker.send(&root, GitRequest::Commit(message));
            } else {
                app.commit_confirm = Some(risky);
            }
        }
        ui.label(
            RichText::new(if has_staged {
                format!("{} staged file(s)", staged_paths.len())
            } else {
                "Stage files to commit".to_string()
            })
            .small()
            .color(theme::text_muted()),
        );
    });
}

fn kind_color(kind: ChangeKind) -> egui::Color32 {
    match kind {
        ChangeKind::Added | ChangeKind::Untracked => theme::ok(),
        ChangeKind::Deleted => theme::err(),
        ChangeKind::Conflicted => theme::err(),
        ChangeKind::Renamed | ChangeKind::Copied => theme::gold_bright(),
        ChangeKind::Modified | ChangeKind::TypeChanged => theme::warn(),
    }
}

fn changes(app: &mut IdeApp, ui: &mut egui::Ui) {
    let Some(status) = app.git_status.clone() else {
        return;
    };
    let staged: Vec<StatusEntry> = status.staged().into_iter().cloned().collect();
    let unstaged: Vec<StatusEntry> = status.unstaged().into_iter().cloned().collect();
    let untracked: Vec<StatusEntry> = status.untracked().into_iter().cloned().collect();
    let conflicted: Vec<StatusEntry> = status.conflicted().into_iter().cloned().collect();
    let groups: [(&str, Vec<StatusEntry>); 4] = [
        ("Staged", staged),
        ("Changes", unstaged),
        ("Untracked", untracked),
        ("Conflicted", conflicted),
    ];
    let busy = app.git_worker.is_busy();
    let mut select: Option<(String, bool, bool)> = None;
    let mut stage: Vec<String> = Vec::new();
    let mut unstage: Vec<String> = Vec::new();

    if status.entries.is_empty() {
        ui.label(
            RichText::new("No changes. The working tree is clean.")
                .small()
                .color(theme::text_muted()),
        );
    }

    for (title, entries) in &groups {
        if entries.is_empty() {
            continue;
        }
        ui.add_space(4.0);
        ui.label(
            RichText::new(format!("{title} ({})", entries.len()))
                .small()
                .strong()
                .color(theme::gold_dim()),
        );
        for entry in entries {
            let entry_staged = entry.is_staged();
            let selected = app.git_selected.as_ref().is_some_and(|selection| {
                selection.path == entry.path
                    && selection.staged == entry_staged
                    && selection.untracked == entry.is_untracked()
            });
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new(entry.kind.label())
                        .small()
                        .strong()
                        .color(kind_color(entry.kind)),
                );
                if ui
                    .selectable_label(
                        selected,
                        RichText::new(&entry.path)
                            .small()
                            .monospace()
                            .color(if selected {
                                theme::gold_bright()
                            } else {
                                theme::text()
                            }),
                    )
                    .on_hover_text("Show diff")
                    .clicked()
                {
                    select = Some((entry.path.clone(), entry_staged, entry.is_untracked()));
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if entry.is_staged() {
                        if ui
                            .add_enabled(!busy, egui::Button::new("Unstage").small())
                            .clicked()
                        {
                            unstage.push(entry.path.clone());
                        }
                    }
                    if !entry.is_staged() {
                        if ui
                            .add_enabled(!busy, egui::Button::new("Stage").small())
                            .on_hover_text(if entry.is_conflicted() {
                                "Mark the conflict as resolved (git add)"
                            } else {
                                "git add"
                            })
                            .clicked()
                        {
                            stage.push(entry.path.clone());
                        }
                    }
                });
            });
            if let Some(orig) = &entry.orig_path {
                ui.label(
                    RichText::new(format!("from {orig}"))
                        .small()
                        .color(theme::text_muted()),
                );
            }
            if entry_staged && entry.is_unstaged() {
                ui.label(
                    RichText::new("has both staged and unstaged changes")
                        .small()
                        .color(theme::text_muted()),
                );
            }
        }
    }

    if let Some((path, staged, untracked)) = select {
        app.git_select_path(path, staged, untracked);
    }
    if !stage.is_empty() {
        app.git_error_banner = None;
        let root = app.project_root.clone();
        app.git_worker.send(&root, GitRequest::Stage(stage));
    }
    if !unstage.is_empty() {
        app.git_error_banner = None;
        let root = app.project_root.clone();
        app.git_worker.send(&root, GitRequest::Unstage(unstage));
    }

    if let Some(selection) = app.git_selected.clone() {
        ui.add_space(6.0);
        ui.separator();
        ui.horizontal(|ui| {
            let label = format!(
                "Diff · {} · {}",
                selection.path,
                if selection.untracked {
                    "untracked"
                } else if selection.staged {
                    "staged"
                } else {
                    "worktree"
                }
            );
            ui.label(RichText::new(label).small().strong().color(theme::text()));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui.small_button("×").on_hover_text("Close diff").clicked() {
                    app.git_selected = None;
                    app.git_diff = None;
                }
                let can_open = app.project_root.join(&selection.path).is_file();
                if ui
                    .add_enabled(can_open, egui::Button::new("Open").small())
                    .clicked()
                {
                    let path = app.project_root.join(&selection.path);
                    app.open_file(&path);
                }
            });
        });
        match app.git_diff.clone() {
            Some(diff)
                if diff.path == selection.path
                    && diff.staged == selection.staged
                    && diff.untracked == selection.untracked =>
            {
                if diff.text.trim().is_empty() {
                    ui.label(
                        RichText::new("No diff text (empty file or no changes).")
                            .small()
                            .color(theme::text_muted()),
                    );
                }
                egui::ScrollArea::vertical()
                    .id_salt("git_diff_scroll")
                    .max_height(240.0)
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        for line in diff.text.lines() {
                            let color = if line.starts_with("+++") || line.starts_with("---") {
                                theme::text_muted()
                            } else if line.starts_with("@@") || line.starts_with("diff --git") {
                                theme::gold_bright()
                            } else if line.starts_with('+') {
                                theme::ok()
                            } else if line.starts_with('-') {
                                theme::err()
                            } else {
                                theme::text()
                            };
                            ui.add(
                                egui::Label::new(
                                    RichText::new(line).monospace().small().color(color),
                                )
                                .selectable(true),
                            );
                        }
                    });
                ui.label(
                    RichText::new(format!(
                        "{} bytes{}",
                        diff.byte_len,
                        if diff.truncated {
                            " · truncated at 2 MB"
                        } else {
                            ""
                        }
                    ))
                    .small()
                    .color(theme::text_muted()),
                );
            }
            Some(_) => {
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label(
                        RichText::new("Loading diff…")
                            .small()
                            .color(theme::text_muted()),
                    );
                });
            }
            None => {
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label(
                        RichText::new("Loading diff…")
                            .small()
                            .color(theme::text_muted()),
                    );
                });
            }
        }
    }
}

fn history(app: &mut IdeApp, ui: &mut egui::Ui) {
    let commits = app.git_history.clone();
    egui::CollapsingHeader::new(
        RichText::new(format!("Recent commits ({})", commits.len()))
            .small()
            .color(theme::text_muted()),
    )
    .id_salt("git_recent_commits")
    .default_open(false)
    .show(ui, |ui| {
        if commits.is_empty() {
            ui.label(
                RichText::new("No commits yet.")
                    .small()
                    .color(theme::text_muted()),
            );
        }
        for commit in &commits {
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new(&commit.short)
                        .small()
                        .monospace()
                        .color(theme::gold_bright()),
                );
                ui.label(RichText::new(&commit.subject).small().color(theme::text()));
            });
        }
    });

    let logs = app.git_command_log.clone();
    egui::CollapsingHeader::new(
        RichText::new(format!("Git log · {} command(s)", logs.len()))
            .small()
            .color(theme::text_muted()),
    )
    .id_salt("git_command_log")
    .default_open(false)
    .show(ui, |ui| {
        if logs.is_empty() {
            ui.label(
                RichText::new("No git commands yet.")
                    .small()
                    .color(theme::text_muted()),
            );
        }
        egui::ScrollArea::vertical()
            .id_salt("git_command_log_scroll")
            .max_height(220.0)
            .auto_shrink([false, false])
            .show(ui, |ui| {
                for entry in logs.iter().rev() {
                    ui.label(
                        RichText::new(format!("$ {}", entry.args))
                            .small()
                            .monospace()
                            .color(if entry.success {
                                theme::text_muted()
                            } else {
                                theme::err()
                            }),
                    );
                    if !entry.stdout.trim().is_empty() {
                        ui.add(
                            egui::Label::new(
                                RichText::new(entry.stdout.trim())
                                    .small()
                                    .monospace()
                                    .color(theme::text()),
                            )
                            .selectable(true),
                        );
                    }
                    if !entry.stderr.trim().is_empty() {
                        ui.add(
                            egui::Label::new(
                                RichText::new(entry.stderr.trim())
                                    .small()
                                    .monospace()
                                    .color(theme::err()),
                            )
                            .selectable(true),
                        );
                    }
                    ui.add_space(2.0);
                }
            });
    });
}

fn release_section(app: &mut IdeApp, ui: &mut egui::Ui) {
    egui::CollapsingHeader::new(
        RichText::new("Release helper")
            .small()
            .strong()
            .color(theme::gold_dim()),
    )
    .id_salt("release_helper")
    .default_open(false)
    .show(ui, |ui| {
        match app.release.project.clone() {
            None => {
                ui.label(
                    RichText::new("No project detected yet.")
                        .small()
                        .color(theme::text_muted()),
                );
                return;
            }
            Some(Err(error)) => {
                ui.label(RichText::new(error).small().color(theme::text_muted()));
                return;
            }
            Some(Ok(info)) => {
                let kind = match info.kind {
                    ProjectKind::Node => "Node project",
                    ProjectKind::Cargo => "Cargo project",
                    ProjectKind::NodeAndCargo => "Node + Cargo project",
                };
                ui.label(
                    RichText::new(format!(
                        "{} · {} {}",
                        kind, info.name, info.current_version
                    ))
                    .small()
                    .color(theme::text()),
                );
                if info.node_workspace {
                    ui.label(
                        RichText::new("package.json workspaces: the root version is bumped.")
                            .small()
                            .color(theme::text_muted()),
                    );
                }
                if info.cargo_workspace_version {
                    ui.label(
                        RichText::new("Cargo workspace: [workspace.package] version is bumped.")
                            .small()
                            .color(theme::text_muted()),
                    );
                }
            }
        }

        let busy = app.release.busy;
        let mut version_changed = false;
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            ui.label(RichText::new("Bump").small());
            egui::ComboBox::from_id_salt("release_bump_kind")
                .selected_text(app.release.bump_kind.label())
                .show_ui(ui, |ui| {
                    for kind in [
                        BumpKind::Patch,
                        BumpKind::Minor,
                        BumpKind::Major,
                        BumpKind::Prerelease,
                        BumpKind::Custom,
                    ] {
                        if ui
                            .selectable_label(app.release.bump_kind == kind, kind.label())
                            .clicked()
                        {
                            app.release.bump_kind = kind;
                            version_changed = true;
                        }
                    }
                });
            if app.release.bump_kind == BumpKind::Custom {
                if ui
                    .add(
                        egui::TextEdit::singleline(&mut app.release.custom_version)
                            .hint_text("1.2.3-rc.1")
                            .desired_width(110.0),
                    )
                    .changed()
                {
                    version_changed = true;
                }
            }
        });
        if version_changed {
            app.release.invalidate_for_version_change();
        }
        let preview = app.release.preview_version();
        match (&preview, app.release.project_info()) {
            (Ok(next), Some(info)) => {
                ui.label(
                    RichText::new(format!("{} → {next}", info.current_version))
                        .small()
                        .monospace()
                        .color(theme::gold_bright()),
                );
            }
            (Err(error), _) => {
                ui.label(RichText::new(error).small().color(theme::err()));
            }
            _ => {}
        }

        let can_preflight = preview.is_ok() && busy.is_none();
        ui.horizontal(|ui| {
            let label = if app.release.checks.is_empty() {
                "Run preflight"
            } else {
                "Re-check"
            };
            if ui
                .add_enabled(can_preflight, egui::Button::new(label).small())
                .clicked()
            {
                let settings = app.release_settings();
                let root = app.project_root.clone();
                app.release
                    .start_preflight(&root, &settings, &release::today_utc());
            }
            if ui
                .add_enabled(can_preflight, egui::Button::new("Dry run").small())
                .on_hover_text("Build the release plan without changing any file")
                .clicked()
            {
                let root = app.project_root.clone();
                app.release.start_dry_run(&root, &release::today_utc());
            }
            if let Some(job) = busy {
                ui.spinner();
                ui.label(
                    RichText::new(format!("{}…", job.label()))
                        .small()
                        .color(theme::warn()),
                );
            }
        });

        if !app.release.checks.is_empty() {
            ui.add_space(4.0);
            for check in &app.release.checks {
                let (mark, color) = match check.status {
                    CheckStatus::Pass => ("✓", theme::ok()),
                    CheckStatus::Warn => ("!", theme::warn()),
                    CheckStatus::Fail => ("✕", theme::err()),
                };
                ui.horizontal_wrapped(|ui| {
                    ui.label(RichText::new(mark).strong().color(color));
                    ui.label(RichText::new(&check.title).small().strong().color(theme::text()));
                    ui.label(RichText::new(&check.detail).small().color(theme::text_muted()));
                });
            }
            if !release::preflight_passed(&app.release.checks) {
                ui.label(
                    RichText::new("Fix the failed checks before releasing.")
                        .small()
                        .color(theme::err()),
                );
            }
        }

        ui.add_space(4.0);
        ui.label(
            RichText::new("Changelog draft (editable, written to CHANGELOG.md)")
                .small()
                .strong()
                .color(theme::text_muted()),
        );
        let response = ui.add(
            egui::TextEdit::multiline(&mut app.release.changelog)
                .desired_rows(6)
                .desired_width(f32::INFINITY)
                .font(egui::TextStyle::Monospace),
        );
        if response.changed() {
            app.release.changelog_edited = true;
        }

        if let Some(error) = app.release.error.clone() {
            ui.label(RichText::new(error).small().color(theme::err()));
        }

        if let Some(plan) = app.release.plan.clone() {
            ui.add_space(4.0);
            ui.label(
                RichText::new("Plan (dry run changes nothing)")
                    .small()
                    .strong()
                    .color(theme::text_muted()),
            );
            for (index, step) in plan.steps.iter().enumerate() {
                ui.horizontal_wrapped(|ui| {
                    ui.label(
                        RichText::new(format!("{}.", index + 1))
                            .small()
                            .color(theme::text_muted()),
                    );
                    ui.label(
                        RichText::new(&step.title)
                            .small()
                            .strong()
                            .color(if step.optional {
                                theme::text_muted()
                            } else {
                                theme::text()
                            }),
                    );
                });
                ui.add(
                    egui::Label::new(
                        RichText::new(&step.display)
                            .small()
                            .monospace()
                            .color(if step.command.is_empty() {
                                theme::text_muted()
                            } else {
                                theme::gold_bright()
                            }),
                    )
                    .selectable(true),
                );
            }
            if let Some(url) = &plan.release_url {
                if !plan.gh_available {
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new("gh missing: create the release by hand")
                                .small()
                                .color(theme::text_muted()),
                        );
                        if ui.small_button("Open GitHub release page").clicked() {
                            open_browser(app, url);
                        }
                    });
                }
            }
            let version_matches = app
                .release
                .preview_version()
                .map(|version| version == plan.version)
                .unwrap_or(false);
            let can_release = app.release.preflight_passed()
                && version_matches
                && busy.is_none();
            ui.add_space(4.0);
            let release_label = format!("Release v{}…", plan.version);
            if ui
                .add_enabled(
                    can_release,
                    egui::Button::new(
                        RichText::new(release_label)
                            .strong()
                            .color(theme::on_accent()),
                    )
                    .fill(theme::gold()),
                )
                .on_hover_text(
                    "Runs the plan above. Preflight must pass. You will type the version to confirm.",
                )
                .clicked()
            {
                app.release.confirm_input.clear();
                app.release.show_confirm = true;
            }
            if !can_release && busy.is_none() {
                ui.label(
                    RichText::new(if !app.release.preflight_passed() {
                        "Run preflight with no failed checks to enable Release."
                    } else {
                        "Run Dry run again for the current version to enable Release."
                    })
                    .small()
                    .color(theme::text_muted()),
                );
            }
        }

        if let Some(outcome) = app.release.outcome.clone() {
            ui.add_space(4.0);
            ui.label(
                RichText::new(if outcome.failed {
                    "Release stopped at the first failure"
                } else {
                    "Release finished"
                })
                .small()
                .strong()
                .color(if outcome.failed {
                    theme::err()
                } else {
                    theme::ok()
                }),
            );
            for step in &outcome.steps {
                let color = if step.skipped {
                    theme::text_muted()
                } else if step.success {
                    theme::ok()
                } else {
                    theme::err()
                };
                let mark = if step.skipped {
                    "–"
                } else if step.success {
                    "✓"
                } else {
                    "✕"
                };
                ui.label(
                    RichText::new(format!("{mark} {}", step.title))
                        .small()
                        .color(color),
                );
            }
            if let Some(hash) = &outcome.commit_hash {
                ui.label(
                    RichText::new(format!("Release commit: {hash}"))
                        .small()
                        .monospace()
                        .color(theme::text_muted()),
                );
            }
            if outcome.failed {
                if !outcome.manual_undo.is_empty() {
                    ui.label(
                        RichText::new("Nothing was undone automatically. Manual undo steps:")
                            .small()
                            .color(theme::warn()),
                    );
                    for line in &outcome.manual_undo {
                        ui.add(
                            egui::Label::new(
                                RichText::new(line)
                                    .small()
                                    .monospace()
                                    .color(theme::text()),
                            )
                            .selectable(true),
                        );
                    }
                }
            } else if let Some(url) = &outcome.release_url {
                if ui.small_button("Open GitHub release page").clicked() {
                    open_browser(app, url);
                }
            }
        }

        if !app.release.log.is_empty() {
            ui.add_space(4.0);
            ui.label(RichText::new("Release output").small().strong().color(theme::text_muted()));
            egui::ScrollArea::vertical()
                .id_salt("release_log_scroll")
                .max_height(120.0)
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    ui.add(
                        egui::Label::new(
                            RichText::new(app.release.log.clone())
                                .small()
                                .monospace()
                                .color(theme::text()),
                        )
                        .selectable(true),
                    );
                });
        }
    });
}

/// Confirmation dialogs: commit risk warning, push review, release confirm.
pub fn dialogs(app: &mut IdeApp, ctx: &egui::Context) {
    commit_confirm(app, ctx);
    push_dialog(app, ctx);
    release_confirm(app, ctx);
}

fn commit_confirm(app: &mut IdeApp, ctx: &egui::Context) {
    let Some(risky) = app.commit_confirm.clone() else {
        return;
    };
    let mut action = 0;
    egui::Window::new(
        RichText::new("Commit risky files?")
            .strong()
            .color(theme::warn()),
    )
    .collapsible(false)
    .resizable(false)
    .anchor(Align2::CENTER_CENTER, [0.0, 0.0])
    .show(ctx, |ui| {
        ui.set_width(420.0);
        ui.label("These staged files need a second look:");
        for item in &risky {
            ui.horizontal_wrapped(|ui| {
                ui.label(
                    RichText::new(&item.path)
                        .small()
                        .monospace()
                        .color(theme::gold_bright()),
                );
                ui.label(
                    RichText::new(format!("· {}", item.reason))
                        .small()
                        .color(theme::warn()),
                );
            });
        }
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            if ui.button("Cancel").clicked() {
                action = 1;
            }
            if ui
                .add(
                    egui::Button::new(RichText::new("Commit anyway").color(theme::on_accent()))
                        .fill(theme::warn()),
                )
                .clicked()
            {
                action = 2;
            }
        });
    });
    match action {
        1 => {
            app.commit_confirm = None;
        }
        2 => {
            app.commit_confirm = None;
            app.git_error_banner = None;
            app.git_message = None;
            let message = app.git_commit_message.clone();
            let root = app.project_root.clone();
            app.git_worker.send(&root, GitRequest::Commit(message));
        }
        _ => {}
    }
}

fn push_dialog(app: &mut IdeApp, ctx: &egui::Context) {
    let Some(mut dialog) = app.push_dialog.take() else {
        return;
    };
    let mut action = 0;
    let info = dialog.info.clone();
    egui::Window::new(
        RichText::new("Push branch")
            .strong()
            .color(theme::gold_bright()),
    )
    .collapsible(false)
    .resizable(true)
    .default_width(480.0)
    .anchor(Align2::CENTER_CENTER, [0.0, 0.0])
    .show(ctx, |ui| {
        egui::Grid::new("push_dialog_grid")
            .num_columns(2)
            .spacing([10.0, 4.0])
            .show(ui, |ui| {
                ui.label(RichText::new("Branch").small().color(theme::text_muted()));
                ui.label(RichText::new(&info.branch).strong().color(theme::text()));
                ui.end_row();
                ui.label(RichText::new("Remote").small().color(theme::text_muted()));
                ui.add(
                    egui::Label::new(
                        RichText::new(info.remote_url.as_deref().unwrap_or("(no origin remote)"))
                            .small()
                            .monospace()
                            .color(theme::text()),
                    )
                    .selectable(true),
                );
                ui.end_row();
                ui.label(RichText::new("Upstream").small().color(theme::text_muted()));
                ui.label(
                    RichText::new(info.upstream.as_deref().unwrap_or("(none yet)"))
                        .small()
                        .color(theme::text()),
                );
                ui.end_row();
            });
        ui.add_space(4.0);
        if info.is_default_branch() {
            let default = info.default_branch.clone().unwrap_or_default();
            ui.label(
                RichText::new(format!(
                    "This is the default branch ({default}). Pushing to it is visible to everyone."
                ))
                .small()
                .color(theme::warn()),
            );
            ui.checkbox(
                &mut dialog.confirm_default,
                format!("I understand this pushes to the default branch {default}"),
            );
        }
        if info.upstream.is_none() {
            ui.checkbox(
                &mut dialog.set_upstream,
                format!("Set upstream to origin/{}", info.branch),
            );
        }
        ui.add_space(4.0);
        ui.label(
            RichText::new(format!("Commits going out ({})", info.commits.len()))
                .small()
                .strong()
                .color(theme::text_muted()),
        );
        egui::ScrollArea::vertical()
            .id_salt("push_dialog_commits")
            .max_height(180.0)
            .auto_shrink([false, false])
            .show(ui, |ui| {
                if info.commits.is_empty() {
                    ui.label(
                        RichText::new("No local commits to push. The branch ref will be updated.")
                            .small()
                            .color(theme::text_muted()),
                    );
                }
                for commit in &info.commits {
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new(&commit.short)
                                .small()
                                .monospace()
                                .color(theme::gold_bright()),
                        );
                        ui.label(RichText::new(&commit.subject).small().color(theme::text()));
                    });
                }
            });
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            if ui.button("Cancel").clicked() {
                action = 1;
            }
            let blocked = info.is_default_branch() && !dialog.confirm_default;
            if ui
                .add_enabled(
                    !blocked,
                    egui::Button::new(
                        RichText::new(format!("Push {}", info.branch))
                            .strong()
                            .color(theme::on_accent()),
                    )
                    .fill(theme::gold()),
                )
                .clicked()
            {
                action = 2;
            }
            if blocked {
                ui.label(
                    RichText::new("Confirm the default branch first")
                        .small()
                        .color(theme::warn()),
                );
            }
        });
    });
    match action {
        1 => {}
        2 => {
            app.git_error_banner = None;
            app.git_message = None;
            let set_upstream = dialog.set_upstream;
            let branch = dialog.info.branch.clone();
            let root = app.project_root.clone();
            app.git_worker.send(
                &root,
                GitRequest::Push {
                    branch,
                    set_upstream,
                },
            );
        }
        _ => {
            app.push_dialog = Some(dialog);
        }
    }
}

fn release_confirm(app: &mut IdeApp, ctx: &egui::Context) {
    if !app.release.show_confirm {
        return;
    }
    let Some(plan) = app.release.plan.clone() else {
        app.release.show_confirm = false;
        return;
    };
    let mut action = 0;
    egui::Window::new(
        RichText::new(format!("Release v{}", plan.version))
            .strong()
            .color(theme::gold_bright()),
    )
    .collapsible(false)
    .resizable(false)
    .anchor(Align2::CENTER_CENTER, [0.0, 0.0])
    .show(ctx, |ui| {
        ui.set_width(440.0);
        ui.label(
            RichText::new(format!(
                "This writes the version files and CHANGELOG.md, commits, tags, and pushes {} and {} to origin.",
                plan.branch, plan.tag
            ))
            .small()
            .color(theme::text()),
        );
        ui.add_space(6.0);
        ui.label(
            RichText::new(format!("Type {} to confirm", plan.version)).small().strong(),
        );
        ui.add(
            egui::TextEdit::singleline(&mut app.release.confirm_input)
                .hint_text(&plan.version)
                .desired_width(200.0),
        );
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            if ui.button("Cancel").clicked() {
                action = 1;
            }
            let confirmed = app.release.confirm_input.trim() == plan.version;
            if ui
                .add_enabled(
                    confirmed,
                    egui::Button::new(RichText::new("Run release").strong().color(theme::on_accent()))
                        .fill(theme::gold()),
                )
                .clicked()
            {
                action = 2;
            }
        });
    });
    match action {
        1 => app.release.show_confirm = false,
        2 => {
            app.release.show_confirm = false;
            let root = app.project_root.clone();
            app.release.start_execute(&root);
        }
        _ => {}
    }
}
