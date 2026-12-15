use crate::app::{IdeApp, SettingsSection};
use crate::theme;
use eframe::egui::{self, RichText};

pub fn show(app: &mut IdeApp, ctx: &egui::Context) {
    let mut open = app.show_settings;
    egui::Window::new(RichText::new("Settings").strong().color(theme::GOLD_BRIGHT))
        .open(&mut open)
        .default_size([640.0, 420.0])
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
                        let n = &mut app.settings.nth;
                        ui.checkbox(&mut n.enable_auto_sync, "Enable automatic sync");
                        ui.checkbox(&mut n.run_in_background, "Run in background");
                        ui.checkbox(&mut n.show_status_indicator, "Show status bar indicator");
                        ui.add_space(6.0);
                        ui.label(
                            RichText::new("When off, nth does nothing: no file watching, no network, no touching node_modules.")
                                .small()
                                .color(theme::TEXT_MUTED),
                        );
                    }
                    SettingsSection::Editor => {
                        theme::section_label(ui, "Editor");
                        ui.add_space(6.0);
                        let e = &mut app.settings.editor;
                        ui.add(egui::Slider::new(&mut e.font_size, 10.0..=28.0).text("Font size"));
                        ui.add(egui::Slider::new(&mut e.tab_width, 2..=8).text("Tab width"));
                        ui.checkbox(&mut e.line_numbers, "Line numbers");
                        ui.checkbox(&mut e.word_wrap, "Word wrap");
                    }
                    SettingsSection::Appearance => {
                        theme::section_label(ui, "Appearance");
                        ui.add_space(6.0);
                        ui.label("Theme: Cinema Noir Gold");
                        ui.label(RichText::new("More themes later.").small().color(theme::TEXT_MUTED));
                    }
                });
            });
        });
    if app.show_settings && !open {
        app.settings.save();
    }
    app.show_settings = open;
}
