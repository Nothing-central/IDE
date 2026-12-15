use crate::app::{BottomTab, IdeApp};
use crate::theme;
use eframe::egui::{self, RichText};

pub fn show(app: &mut IdeApp, ui: &mut egui::Ui) {
    let resp = egui::Panel::bottom("bottom_panel")
        .default_size(app.settings.layout.bottom_panel_height)
        .size_range(80.0..=600.0)
        .frame(egui::Frame::new().fill(theme::BG_PANEL).inner_margin(8.0))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                for (tab, label) in [
                    (BottomTab::Terminal, "Terminal"),
                    (BottomTab::Problems, "Problems"),
                    (BottomTab::Gradle, "Gradle"),
                    (BottomTab::Logcat, "Logcat"),
                ] {
                    let active = app.bottom_tab == tab;
                    let color = if active {
                        theme::GOLD_BRIGHT
                    } else {
                        theme::TEXT_MUTED
                    };
                    if ui
                        .selectable_label(active, RichText::new(label).color(color))
                        .clicked()
                    {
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
                            .color(theme::TEXT_MUTED),
                    );
                    egui::ScrollArea::vertical()
                        .stick_to_bottom(true)
                        .auto_shrink([false, false])
                        .show(ui, |ui| {
                            ui.add(
                                egui::TextEdit::multiline(&mut app.terminal_output)
                                    .font(egui::TextStyle::Monospace)
                                    .desired_width(f32::INFINITY)
                                    .interactive(false),
                            );
                        });
                    ui.horizontal(|ui| {
                        ui.label(RichText::new("›").monospace().color(theme::GOLD));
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
                    ui.label(RichText::new("No problems detected.").color(theme::OK));
                }
                BottomTab::Gradle => {
                    ui.label(
                        RichText::new("Gradle task output streams here.").color(theme::TEXT_MUTED),
                    );
                }
                BottomTab::Logcat => {
                    ui.label(
                        RichText::new("Logcat filtered to your app appears here.")
                            .color(theme::TEXT_MUTED),
                    );
                }
            }
        });
    app.settings.layout.bottom_panel_height = resp.response.rect.height();
}
