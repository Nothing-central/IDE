use crate::app::{IdeApp, SettingsSection};
use crate::theme;
use eframe::egui::{self, RichText};

pub fn show(app: &mut IdeApp, ctx: &egui::Context) {
    let mut open = app.show_settings;
    egui::Window::new(RichText::new("Settings").strong().color(theme::gold_bright()))
        .open(&mut open)
        .default_size([640.0, 460.0])
        .collapsible(false)
        .show(ctx, |ui| {
            ui.horizontal_top(|ui| {
                ui.vertical(|ui| {
                    ui.set_width(130.0);
                    for (sec, label) in [
                        (SettingsSection::Editor, "Editor"),
                        (SettingsSection::Nth, "nth"),
                        (SettingsSection::Appearance, "Appearance"),
                    ] {
                        if ui.selectable_label(app.settings_section == sec, label).clicked() {
                            app.settings_section = sec;
                        }
                    }
                });
                ui.separator();
                ui.vertical(|ui| match app.settings_section {
                    SettingsSection::Nth => {
                        theme::section_label(ui, "nth · Nothing Package Manager");
                        ui.add_space(6.0);
                        let was_enabled = app.settings.nth.enable_auto_sync;
                        let mut auto_sync = was_enabled;
                        let mut run_in_background = app.settings.nth.run_in_background;
                        let mut show_indicator = app.settings.nth.show_status_indicator;
                        ui.checkbox(&mut auto_sync, "Enable automatic sync");
                        ui.checkbox(&mut run_in_background, "Run in background")
                            .on_hover_text(
                                "Stored setting only. nth operations always run on a worker thread.",
                            );
                        ui.checkbox(&mut show_indicator, "Show status bar indicator");
                        app.settings.nth.enable_auto_sync = auto_sync;
                        app.settings.nth.run_in_background = run_in_background;
                        app.settings.nth.show_status_indicator = show_indicator;
                        ui.label(
                            RichText::new(
                                "When off, nth starts no new work: no network, no searching, no touching node_modules. A running job finishes normally.",
                            )
                            .small()
                            .color(theme::text_muted()),
                        );
                        ui.label(
                            RichText::new(
                                "nth operations always run on a worker thread so the editor stays responsive.",
                            )
                            .small()
                            .color(theme::text_muted()),
                        );

                        let snapshot = app.nth_snapshot.clone();
                        let operation = app.nth_operation.clone();
                        let error = app.nth_error.clone();
                        let last_message = app.nth_last_message.clone();
                        let busy = app.nth_busy;
                        let enabled = app.settings.nth.enable_auto_sync;

                        ui.add_space(8.0);
                        ui.separator();
                        ui.add_space(4.0);
                        ui.label(
                            RichText::new(format!("Embedded nth · npm {}", nth::api::VERSION))
                                .strong()
                                .color(theme::text()),
                        );
                        let node_line = if app.node.available {
                            format!(
                                "Node.js {} · NTH_PROCESS_VERSION set",
                                app.node.version.as_deref().unwrap_or("unknown")
                            )
                        } else {
                            "Node.js not found · install Node from https://nodejs.org".to_string()
                        };
                        ui.label(RichText::new(node_line).small().color(theme::text_muted()));
                        ui.label(
                            RichText::new(format!(
                                "Project: {}",
                                snapshot.dir.display()
                            ))
                            .small()
                            .color(theme::text_muted()),
                        );
                        ui.label(
                            RichText::new(format!(
                                "Default cache: {}",
                                snapshot.dir.join(".nth-cache").display()
                            ))
                            .small()
                            .color(theme::text_muted()),
                        );
                        ui.label(
                            RichText::new(format!(
                                "{} / {} direct dependencies installed · {} top-level packages in node_modules",
                                snapshot.installed_count(),
                                snapshot.dependencies.len(),
                                snapshot.package_count
                            ))
                            .small()
                            .color(theme::text_muted()),
                        );
                        if let Some(operation) = operation {
                            ui.label(
                                RichText::new(format!("Running: {operation}…"))
                                    .small()
                                    .color(theme::warn()),
                            );
                        } else if let Some(error) = error {
                            ui.label(RichText::new(error).small().color(theme::err()));
                        } else if let Some(message) = last_message {
                            ui.label(RichText::new(message).small().color(theme::ok()));
                        }
                        ui.horizontal(|ui| {
                            let can_sync =
                                enabled && snapshot.has_package_json && !busy;
                            if ui
                                .add_enabled(can_sync, egui::Button::new("Sync project now"))
                                .clicked()
                            {
                                app.start_nth_sync("Sync project");
                            }
                            if ui
                                .add_enabled(!busy, egui::Button::new("Refresh status"))
                                .clicked()
                            {
                                app.refresh_nth_snapshot();
                            }
                        });
                        if !was_enabled
                            && auto_sync
                            && snapshot.has_package_json
                            && !snapshot.is_synced()
                            && !busy
                        {
                            app.start_nth_sync("Auto sync");
                        }
                    }
                    SettingsSection::Editor => {
                        theme::section_label(ui, "Editor");
                        ui.add_space(6.0);
                        let e = &mut app.settings.editor;
                        ui.add(egui::Slider::new(&mut e.font_size, 10.0..=28.0).text("Font size"));
                        ui.add(egui::Slider::new(&mut e.tab_width, 2..=8).text("Tab width"));
                        ui.checkbox(&mut e.line_numbers, "Line numbers");
                        ui.checkbox(&mut e.word_wrap, "Word wrap");
                        ui.checkbox(&mut e.lint_on_save, "Run ESLint on save");
                    }
                    SettingsSection::Appearance => {
                        theme::section_label(ui, "Appearance");
                        ui.add_space(6.0);
                        let current = theme::mode();
                        let mut chosen = current;
                        ui.radio_value(
                            &mut chosen,
                            crate::theme::ThemeMode::Dark,
                            format!("Dark · {}", crate::theme::Theme::dark().name),
                        );
                        ui.radio_value(
                            &mut chosen,
                            crate::theme::ThemeMode::Light,
                            format!("Light · {}", crate::theme::Theme::light().name),
                        );
                        if chosen != current {
                            app.settings.theme = chosen;
                            theme::set_mode(chosen);
                            app.settings.save();
                        }
                        ui.add_space(6.0);
                        ui.label(
                            RichText::new(
                                "The theme covers editor, panels, borders, text, and the terminal ANSI palette. The choice is saved in settings.toml.",
                            )
                            .small()
                            .color(theme::text_muted()),
                        );
                        let label = if current == crate::theme::ThemeMode::Dark {
                            "Switch to light mode"
                        } else {
                            "Switch to dark mode"
                        };
                        if ui.button(label).clicked() {
                            app.toggle_theme();
                        }
                    }
                });
            });
        });
    if app.show_settings && !open {
        app.settings.save();
    }
    app.show_settings = open;
}
