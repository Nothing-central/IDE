use crate::app::{IdeApp, SidebarTab};
use crate::theme;
use eframe::egui::{self, RichText};

pub fn show(app: &mut IdeApp, ui: &mut egui::Ui) {
    egui::Panel::left("activity_bar")
        .exact_size(46.0)
        .resizable(false)
        .frame(egui::Frame::new().fill(theme::BG_DEEPEST))
        .show(ui, |ui| {
            ui.add_space(8.0);
            ui.vertical_centered(|ui| {
                let items = [
                    (SidebarTab::Files, "📁", "Files"),
                    (SidebarTab::Search, "🔍", "Search"),
                    (SidebarTab::Git, "🔀", "Git"),
                    (SidebarTab::Packages, "📦", "Packages (nth)"),
                    (SidebarTab::Android, "🤖", "Android"),
                ];
                for (tab, icon, tip) in items {
                    let active = app.sidebar_tab == tab && app.settings.layout.sidebar_visible;
                    let color = if active {
                        theme::GOLD_BRIGHT
                    } else {
                        theme::TEXT_MUTED
                    };
                    let resp = ui
                        .add_sized(
                            [38.0, 38.0],
                            egui::Button::new(RichText::new(icon).size(18.0).color(color))
                                .frame(false),
                        )
                        .on_hover_text(tip);
                    if active {
                        let r = resp.rect;
                        ui.painter().rect_filled(
                            egui::Rect::from_min_size(
                                r.left_top() - egui::vec2(4.0, 0.0),
                                egui::vec2(2.0, r.height()),
                            ),
                            0.0,
                            theme::GOLD,
                        );
                    }
                    if resp.clicked() {
                        if active {
                            app.settings.layout.sidebar_visible = false;
                        } else {
                            app.sidebar_tab = tab;
                            app.settings.layout.sidebar_visible = true;
                        }
                    }
                }
            });
            ui.with_layout(egui::Layout::bottom_up(egui::Align::Center), |ui| {
                ui.add_space(8.0);
                if ui
                    .add_sized(
                        [38.0, 38.0],
                        egui::Button::new(RichText::new("⚙").size(18.0).color(theme::TEXT_MUTED))
                            .frame(false),
                    )
                    .on_hover_text("Settings (Ctrl+,)")
                    .clicked()
                {
                    app.show_settings = true;
                }
            });
        });
}
