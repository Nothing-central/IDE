use crate::app::IdeApp;
use crate::theme;
use eframe::egui::{self, Align2, RichText};

/// Bottom-right notification driven by the embedded nth project snapshot.
pub fn show(app: &mut IdeApp, ctx: &egui::Context) {
    if !app.show_nth_toast || !app.settings.nth.enable_auto_sync {
        return;
    }
    let snapshot = app.nth_snapshot.clone();
    let operation = app.nth_operation.clone();
    let error = app.nth_error.clone();
    let last_message = app.nth_last_message.clone();
    let can_sync = snapshot.has_package_json && !app.nth_busy && app.settings.nth.enable_auto_sync;
    egui::Area::new(egui::Id::unique("nth_toast"))
        .anchor(Align2::RIGHT_BOTTOM, [-16.0, -40.0])
        .interactable(true)
        .order(egui::Order::Foreground)
        .show(ctx, |ui| {
            egui::Frame::new()
                .fill(theme::bg_panel())
                .stroke(egui::Stroke::new(1.0, theme::gold_dim()))
                .corner_radius(8.0)
                .inner_margin(12.0)
                .show(ui, |ui| {
                    ui.set_width(340.0);
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new("📦 nth · npm dependencies")
                                .strong()
                                .color(theme::gold_bright()),
                        );
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui.small_button("×").clicked() {
                                app.show_nth_toast = false;
                            }
                        });
                    });
                    ui.add_space(4.0);
                    egui::Grid::new("nth_grid")
                        .num_columns(2)
                        .spacing([14.0, 3.0])
                        .show(ui, |ui| {
                            ui.label(RichText::new("package.json").monospace());
                            ui.label(
                                RichText::new(if snapshot.has_package_json {
                                    "found"
                                } else {
                                    "not found"
                                })
                                .color(
                                    if snapshot.has_package_json {
                                        theme::text_muted()
                                    } else {
                                        theme::warn()
                                    },
                                ),
                            );
                            ui.end_row();
                            ui.label(RichText::new("dependencies").monospace());
                            ui.label(
                                RichText::new(format!(
                                    "{} / {} installed",
                                    snapshot.installed_count(),
                                    snapshot.dependencies.len()
                                ))
                                .color(
                                    if snapshot.installed_count() == snapshot.dependencies.len() {
                                        theme::ok()
                                    } else {
                                        theme::warn()
                                    },
                                ),
                            );
                            ui.end_row();
                            ui.label(RichText::new("lockfile").monospace());
                            ui.label(
                                RichText::new(if snapshot.has_lockfile {
                                    "package-lock.json found"
                                } else {
                                    "package-lock.json missing"
                                })
                                .color(if snapshot.has_lockfile {
                                    theme::ok()
                                } else {
                                    theme::text_muted()
                                }),
                            );
                            ui.end_row();
                            ui.label(RichText::new("node_modules").monospace());
                            ui.label(
                                RichText::new(format!(
                                    "{} top-level packages",
                                    snapshot.package_count
                                ))
                                .color(theme::text_muted()),
                            );
                            ui.end_row();
                        });
                    ui.add_space(6.0);
                    if let Some(operation) = operation {
                        ui.label(
                            RichText::new(format!("nth is running: {operation}…"))
                                .small()
                                .color(theme::warn()),
                        );
                    } else if let Some(error) = error {
                        ui.label(RichText::new(error).small().color(theme::err()));
                    } else if let Some(message) = last_message {
                        ui.label(RichText::new(message).small().color(theme::ok()));
                    } else if !snapshot.has_package_json {
                        ui.label(
                            RichText::new("Open a folder with package.json to use nth.")
                                .small()
                                .color(theme::text_muted()),
                        );
                    } else if snapshot.is_synced() {
                        ui.label(
                            RichText::new("Dependencies are in sync.")
                                .small()
                                .color(theme::ok()),
                        );
                    } else {
                        ui.label(
                            RichText::new("Dependencies need sync. Use Sync project.")
                                .small()
                                .color(theme::warn()),
                        );
                    }
                    ui.add_space(6.0);
                    ui.horizontal(|ui| {
                        if ui
                            .add_enabled(can_sync, egui::Button::new("Sync project"))
                            .clicked()
                        {
                            app.start_nth_sync("Sync project");
                        }
                        ui.label(
                            RichText::new("nth handles the rest.")
                                .small()
                                .color(theme::text_muted()),
                        );
                    });
                });
        });
}
