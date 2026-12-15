use crate::app::IdeApp;
use crate::theme;
use eframe::egui::{self, RichText};

pub fn show(app: &mut IdeApp, ui: &mut egui::Ui) {
    egui::Panel::bottom("status_bar")
        .exact_size(24.0)
        .frame(
            egui::Frame::new()
                .fill(theme::BG_DEEPEST)
                .inner_margin(egui::Margin::symmetric(10, 3)),
        )
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                let s = |t: &str| {
                    RichText::new(t.to_string())
                        .small()
                        .color(theme::TEXT_MUTED)
                };
                ui.label(s(&format!(
                    "📁 {}",
                    app.project_root
                        .file_name()
                        .unwrap_or_default()
                        .to_string_lossy()
                )));
                if let Some((message, error)) = &app.status_message {
                    let color = if *error { theme::ERR } else { theme::OK };
                    ui.label(RichText::new(message).small().color(color));
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if app.settings.nth.show_status_indicator {
                        let (txt, col) = if app.settings.nth.enable_auto_sync {
                            ("nth ● synced", theme::OK)
                        } else {
                            ("nth ○ off", theme::TEXT_MUTED)
                        };
                        ui.label(RichText::new(txt).small().color(col));
                    }
                    ui.label(s("UTF-8"));
                    ui.label(s("Ln 1, Col 1"));
                });
            });
        });
}
