use crate::app::{BottomTab, IdeApp};
use crate::lint::Severity;
use crate::theme;
use eframe::egui::{self, RichText};

pub fn show(app: &mut IdeApp, ui: &mut egui::Ui) {
    let resp = egui::Panel::bottom("bottom_panel")
        .default_size(app.settings.layout.bottom_panel_height)
        .size_range(80.0..=640.0)
        .frame(
            egui::Frame::new()
                .fill(theme::bg_panel())
                .inner_margin(egui::Margin::symmetric(10, 8)),
        )
        .show(ui, |ui| {
            let error_count = app
                .lint_diagnostics
                .iter()
                .filter(|item| item.severity == Severity::Error)
                .count();
            let warning_count = app.lint_diagnostics.len().saturating_sub(error_count);
            ui.horizontal(|ui| {
                let problems_label = if app.lint_diagnostics.is_empty() {
                    "Problems".to_string()
                } else {
                    format!("Problems ({})", app.lint_diagnostics.len())
                };
                let tabs: [(&str, BottomTab, Option<egui::Color32>); 4] = [
                    ("Terminal", BottomTab::Terminal, None),
                    (
                        &problems_label,
                        BottomTab::Problems,
                        if error_count > 0 {
                            Some(theme::err())
                        } else if warning_count > 0 {
                            Some(theme::warn())
                        } else {
                            None
                        },
                    ),
                    ("Gradle", BottomTab::Gradle, None),
                    ("Logcat", BottomTab::Logcat, None),
                ];
                for (label, tab, tone) in tabs {
                    let active = app.bottom_tab == tab;
                    let color = tone.unwrap_or(if active {
                        theme::gold_bright()
                    } else {
                        theme::text_muted()
                    });
                    let response = ui
                        .add(
                            egui::Button::new(RichText::new(label).color(color))
                                .frame(false),
                        );
                    if active {
                        ui.painter().line_segment(
                            [
                                response.rect.left_bottom(),
                                response.rect.right_bottom() + egui::vec2(0.0, 2.0),
                            ],
                            egui::Stroke::new(2.0, theme::gold()),
                        );
                    }
                    if response.clicked() {
                        app.bottom_tab = tab;
                    }
                }
            });
            ui.separator();
            match app.bottom_tab {
                BottomTab::Terminal => {
                    ui.label(
                        RichText::new(format!("Working directory: {}", app.project_root.display()))
                            .small()
                            .color(theme::text_muted()),
                    );
                    egui::Frame::new()
                        .fill(theme::bg_base())
                        .stroke(egui::Stroke::new(1.0, theme::border_soft()))
                        .corner_radius(6.0)
                        .inner_margin(6.0)
                        .show(ui, |ui| {
                            egui::ScrollArea::vertical()
                                .stick_to_bottom(true)
                                .auto_shrink([false, false])
                                .show(ui, |ui| {
                                    ui.add(
                                        egui::TextEdit::multiline(&mut app.terminal_output)
                                            .font(egui::TextStyle::Monospace)
                                            .text_color(theme::text_muted())
                                            .desired_width(f32::INFINITY)
                                            .interactive(false),
                                    );
                                });
                        });
                    ui.horizontal(|ui| {
                        ui.label(RichText::new("›").monospace().color(theme::gold_bright()));
                        let response = ui.add_enabled(
                            !app.terminal_running,
                            egui::TextEdit::singleline(&mut app.terminal_input)
                                .font(egui::TextStyle::Monospace)
                                .desired_width(f32::INFINITY)
                                .hint_text("Run a shell command in the project folder"),
                        );
                        let run = if app.terminal_running {
                            if ui.button("Stop").clicked() {
                                app.stop_terminal_command();
                            }
                            false
                        } else {
                            ui.button("Run").clicked()
                        };
                        if (run
                            || response.lost_focus()
                                && ui.input(|i| i.key_pressed(egui::Key::Enter)))
                            && !app.terminal_running
                        {
                            app.run_terminal_command();
                        }
                    });
                }
                BottomTab::Problems => {
                    let mut start_project = false;
                    let mut start_active = false;
                    let has_active = app.files.get(app.active_file).is_some();
                    ui.horizontal(|ui| {
                        if ui
                            .add_enabled(!app.lint_busy && has_active, egui::Button::new("Lint file"))
                            .on_hover_text("Run project ESLint on the active file")
                            .clicked()
                        {
                            start_active = true;
                        }
                        if ui
                            .add_enabled(!app.lint_busy, egui::Button::new("Lint project"))
                            .on_hover_text("Run project ESLint on the whole folder")
                            .clicked()
                        {
                            start_project = true;
                        }
                        if app.lint_busy {
                            ui.spinner();
                            ui.label(RichText::new("ESLint is running…").small().color(theme::warn()));
                        } else {
                            ui.label(
                                RichText::new(format!(
                                    "{error_count} errors · {warning_count} warnings"
                                ))
                                .small()
                                .color(if error_count > 0 {
                                    theme::err()
                                } else if warning_count > 0 {
                                    theme::warn()
                                } else {
                                    theme::ok()
                                }),
                            );
                        }
                    });
                    if start_active {
                        app.lint_active_file();
                    }
                    if start_project {
                        app.start_eslint(None);
                    }
                    if let Some(error) = &app.lint_error {
                        ui.add_space(4.0);
                        ui.label(RichText::new(error).small().color(theme::err()));
                    }
                    ui.add_space(4.0);
                    if app.lint_diagnostics.is_empty() && !app.lint_busy {
                        ui.label(
                            RichText::new(if app.lint_error.is_some() {
                                "Fix the ESLint setup, then run lint again."
                            } else if app.nth_snapshot.has_package_json {
                                "No problems reported. Use Lint file or Lint project. Saving a JavaScript or TypeScript file also runs ESLint when Run ESLint on save is on."
                            } else {
                                "Open a JavaScript or TypeScript project to run ESLint."
                            })
                            .small()
                            .color(theme::text_muted()),
                        );
                    }
                    let diagnostics = app.lint_diagnostics.clone();
                    let mut open_file: Option<std::path::PathBuf> = None;
                    egui::ScrollArea::vertical()
                        .auto_shrink([false, false])
                        .show(ui, |ui| {
                            for diagnostic in &diagnostics {
                                let relative = diagnostic
                                    .file
                                    .strip_prefix(&app.project_root)
                                    .unwrap_or(&diagnostic.file)
                                    .display();
                                let severity_color = match diagnostic.severity {
                                    Severity::Error => theme::err(),
                                    Severity::Warning => theme::warn(),
                                };
                                let severity_label = match diagnostic.severity {
                                    Severity::Error => "error",
                                    Severity::Warning => "warning",
                                };
                                let location = format!(
                                    "{}:{}:{}",
                                    relative, diagnostic.line, diagnostic.column
                                );
                                ui.horizontal(|ui| {
                                    ui.label(
                                        RichText::new(severity_label)
                                            .small()
                                            .strong()
                                            .color(severity_color),
                                    );
                                    if ui
                                        .selectable_label(
                                            false,
                                            RichText::new(location)
                                                .small()
                                                .monospace()
                                                .color(theme::gold_bright()),
                                        )
                                        .on_hover_text("Open this file")
                                        .clicked()
                                    {
                                        open_file = Some(diagnostic.file.clone());
                                    }
                                    ui.label(
                                        RichText::new(&diagnostic.message)
                                            .small()
                                            .color(theme::text()),
                                    );
                                    if let Some(rule) = &diagnostic.rule {
                                        ui.label(
                                            RichText::new(rule)
                                                .small()
                                                .monospace()
                                                .color(theme::text_muted()),
                                        );
                                    }
                                });
                            }
                        });
                    if let Some(path) = open_file {
                        app.open_file(&path);
                    }
                }
                BottomTab::Gradle => {
                    ui.label(
                        RichText::new("Gradle task output streams here.").color(theme::text_muted()),
                    );
                }
                BottomTab::Logcat => {
                    ui.label(
                        RichText::new("Logcat filtered to your app appears here.")
                            .color(theme::text_muted()),
                    );
                }
            }
        });
    app.settings.layout.bottom_panel_height = resp.response.rect.height();
}
