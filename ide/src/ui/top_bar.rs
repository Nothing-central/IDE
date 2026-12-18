use crate::app::{IdeApp, SidebarTab};
use crate::theme;
use eframe::egui::{self, RichText};

pub fn show(app: &mut IdeApp, ui: &mut egui::Ui) {
    egui::Panel::top("top_bar")
        .exact_size(44.0)
        .frame(
            egui::Frame::new()
                .fill(theme::bg_deepest())
                .inner_margin(egui::Margin::symmetric(12, 6)),
        )
        .show(ui, |ui| {
            ui.horizontal_centered(|ui| {
                ui.label(RichText::new("◆").size(16.0).color(theme::gold_bright()));
                ui.label(
                    RichText::new("NOTHING")
                        .strong()
                        .color(theme::text())
                        .size(14.0),
                );
                ui.label(
                    RichText::new("IDE")
                        .strong()
                        .color(theme::gold_dim())
                        .size(12.0),
                );
                ui.add_space(10.0);
                let project_name = app
                    .project_root
                    .file_name()
                    .map(|name| name.to_string_lossy().to_string())
                    .unwrap_or_else(|| "No project".into());
                egui::Frame::new()
                    .fill(theme::bg_raised())
                    .stroke(egui::Stroke::new(1.0, theme::border()))
                    .corner_radius(6.0)
                    .inner_margin(egui::Margin::symmetric(8, 3))
                    .show(ui, |ui| {
                        ui.label(RichText::new(project_name).small().color(theme::text_muted()));
                    });
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.button("Settings").clicked() {
                        app.show_settings = true;
                    }
                    let theme_label = match crate::theme::mode() {
                        crate::theme::ThemeMode::Dark => "Light mode",
                        crate::theme::ThemeMode::Light => "Dark mode",
                    };
                    if ui
                        .button(theme_label)
                        .on_hover_text("Toggle light and dark theme")
                        .clicked()
                    {
                        app.toggle_theme();
                    }
                    let can_sync = app.settings.nth.enable_auto_sync
                        && app.nth_snapshot.has_package_json
                        && !app.nth_busy;
                    if ui
                        .add_enabled(can_sync, egui::Button::new("Sync"))
                        .on_hover_text("Run nth install for this project")
                        .clicked()
                    {
                        app.start_nth_sync("Sync project");
                    }
                    if ui.button("Packages").clicked() {
                        app.sidebar_tab = SidebarTab::Packages;
                        app.settings.layout.sidebar_visible = true;
                    }
                    if ui
                        .button("Commands")
                        .on_hover_text("Open command palette (Ctrl+Shift+P)")
                        .clicked()
                    {
                        app.show_palette = true;
                    }
                });
            });
        });
}
