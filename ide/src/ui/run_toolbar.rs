use crate::app::IdeApp;
use crate::theme;
use eframe::egui::{self, RichText};

pub fn show(app: &mut IdeApp, ui: &mut egui::Ui) {
    if app.run_configs.is_empty() {
        return;
    }
    let idx = app.run_config_index.min(app.run_configs.len() - 1);
    let current_name = app
        .run_configs
        .get(idx)
        .map(|config| config.name.clone())
        .unwrap_or_default();
    egui::ComboBox::from_id_salt("run_config_combo")
        .width(110.0)
        .selected_text(RichText::new(current_name).small().color(theme::text()))
        .show_ui(ui, |ui| {
            for (index, config) in app.run_configs.iter().enumerate() {
                if ui
                    .selectable_label(index == idx, &config.name)
                    .clicked()
                {
                    app.run_config_index = index;
                }
            }
        });
    if app.selected_config_running() {
        if ui
            .add(egui::Button::new(RichText::new("■ Stop").color(theme::err())))
            .on_hover_text("Stop the running process and its child processes")
            .clicked()
        {
            app.stop_selected_process();
        }
    } else if ui
        .add(egui::Button::new(RichText::new("▶ Run").color(theme::ok())))
        .on_hover_text("Run the selected configuration")
        .clicked()
    {
        app.run_selected_config();
    }
    if ui
        .add_enabled(
            app.build_config_index().is_some(),
            egui::Button::new("Build"),
        )
        .on_hover_text("Run the build configuration")
        .clicked()
    {
        app.run_build_config();
    }
    if app.selected_config_url().is_some() && ui.button("Open in browser").clicked() {
        app.open_process_url();
    }
}
