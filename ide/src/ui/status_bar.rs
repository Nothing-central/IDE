use crate::app::IdeApp;
use crate::theme;
use eframe::egui::{self, RichText};

pub fn show(app: &mut IdeApp, ui: &mut egui::Ui) {
    egui::Panel::bottom("status_bar")
        .exact_size(26.0)
        .frame(
            egui::Frame::new()
                .fill(theme::bg_deepest())
                .inner_margin(egui::Margin::symmetric(12, 4)),
        )
        .show(ui, |ui| {
            ui.horizontal_centered(|ui| {
                let s = |t: &str| {
                    RichText::new(t.to_string())
                        .small()
                        .color(theme::text_muted())
                };
                ui.label(s(&format!(
                    "▤ {}",
                    app.project_root
                        .file_name()
                        .unwrap_or_default()
                        .to_string_lossy()
                )));
                if app.git_available {
                    if let Some(status) = &app.git_status {
                        ui.separator();
                        if app.git_worker.is_busy() {
                            ui.label(RichText::new("◌").small().color(theme::warn()))
                                .on_hover_text("Git command running");
                        }
                        ui.label(
                            RichText::new(format!("⑂ {}", status.label()))
                                .small()
                                .color(theme::text()),
                        );
                        if status.ahead > 0 {
                            ui.label(
                                RichText::new(format!("↑{}", status.ahead))
                                    .small()
                                    .color(theme::ok()),
                            )
                            .on_hover_text(format!("{} commit(s) to push", status.ahead));
                        }
                        if status.behind > 0 {
                            ui.label(
                                RichText::new(format!("↓{}", status.behind))
                                    .small()
                                    .color(theme::warn()),
                            )
                            .on_hover_text(format!("{} commit(s) to pull", status.behind));
                        }
                        if status.is_dirty() {
                            ui.label(RichText::new("●").small().color(theme::warn()))
                                .on_hover_text(format!(
                                    "{} uncommitted change(s)",
                                    status.entries.len()
                                ));
                        }
                    }
                }
                if let Some((message, error)) = &app.status_message {
                    let color = if *error { theme::err() } else { theme::ok() };
                    ui.separator();
                    ui.label(RichText::new(message).small().color(color));
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if app.settings.nth.show_status_indicator {
                        let (txt, col) = if !app.settings.nth.enable_auto_sync {
                            ("nth ○ off", theme::text_muted())
                        } else if app.nth_busy {
                            ("nth ● working", theme::warn())
                        } else if app.nth_error.is_some() {
                            ("nth ✕ error", theme::err())
                        } else if !app.nth_snapshot.has_package_json {
                            ("nth ○ no package.json", theme::text_muted())
                        } else if app.nth_snapshot.is_synced() {
                            ("nth ● synced", theme::ok())
                        } else {
                            ("nth ○ needs sync", theme::warn())
                        };
                        egui::Frame::new()
                            .fill(theme::bg_raised())
                            .corner_radius(5.0)
                            .inner_margin(egui::Margin::symmetric(7, 2))
                            .show(ui, |ui| {
                                ui.label(RichText::new(txt).small().color(col));
                            });
                        ui.add_space(4.0);
                    }
                    ui.label(s("UTF-8"));
                    let position = match &app.editor_cursor {
                        Some(cursor) if !app.files.is_empty() => {
                            format!("Ln {}, Col {}", cursor.line, cursor.column + 1)
                        }
                        _ => "Ln 1, Col 1".to_string(),
                    };
                    ui.label(s(&position));
                });
            });
        });
}
