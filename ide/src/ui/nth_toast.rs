use crate::app::IdeApp;
use crate::theme;
use eframe::egui::{self, Align2, RichText};

/// Bottom-right notification from the README. Never steals focus.
/// Static mock data for now; nth will drive this later.
pub fn show(app: &mut IdeApp, ctx: &egui::Context) {
    if !app.show_nth_toast || !app.settings.nth.enable_auto_sync {
        return;
    }
    egui::Area::new(egui::Id::unique("nth_toast"))
        .anchor(Align2::RIGHT_BOTTOM, [-16.0, -40.0])
        .interactable(true)
        .order(egui::Order::Foreground)
        .show(ctx, |ui| {
            egui::Frame::new()
                .fill(theme::BG_PANEL)
                .stroke(egui::Stroke::new(1.0, theme::GOLD_DIM))
                .corner_radius(8.0)
                .inner_margin(12.0)
                .show(ui, |ui| {
                    ui.set_width(300.0);
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new("📦 Found dependencies in 3 ecosystems")
                                .strong()
                                .color(theme::GOLD_BRIGHT),
                        );
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui.small_button("×").clicked() {
                                app.show_nth_toast = false;
                            }
                        });
                    });
                    ui.add_space(4.0);
                    egui::Grid::new("nth_grid")
                        .num_columns(3)
                        .spacing([14.0, 3.0])
                        .show(ui, |ui| {
                            for (eco, n, status, ok) in [
                                ("npm", 24, "✅ 24 from cache", true),
                                ("maven", 18, "⬇ 3 downloading", false),
                                ("python", 8, "✅ 8 from cache", true),
                            ] {
                                ui.label(RichText::new(eco).monospace());
                                ui.label(
                                    RichText::new(format!("{n} packages")).color(theme::TEXT_MUTED),
                                );
                                ui.label(RichText::new(status).color(if ok {
                                    theme::OK
                                } else {
                                    theme::WARN
                                }));
                                ui.end_row();
                            }
                        });
                    ui.add_space(4.0);
                    ui.label(
                        RichText::new("You can start coding. nth handles the rest.")
                            .small()
                            .color(theme::TEXT_MUTED),
                    );
                });
        });
}
