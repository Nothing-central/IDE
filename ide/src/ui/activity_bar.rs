use crate::app::{IdeApp, SidebarTab};
use crate::theme;
use eframe::egui::{self, RichText};

pub fn show(app: &mut IdeApp, ui: &mut egui::Ui) {
    egui::Panel::left("activity_bar")
        .exact_size(52.0)
        .resizable(false)
        .frame(
            egui::Frame::new()
                .fill(theme::bg_deepest())
                .inner_margin(egui::Margin::symmetric(7, 8)),
        )
        .show(ui, |ui| {
            ui.vertical_centered(|ui| {
                let items = [
                    (SidebarTab::Files, "▤", "Files"),
                    (SidebarTab::Search, "⌕", "Search"),
                    (SidebarTab::Git, "⑂", "Git"),
                    (SidebarTab::Packages, "◈", "Packages (nth)"),
                    (SidebarTab::Android, "△", "Android"),
                ];
                for (tab, icon, tip) in items {
                    let active = app.sidebar_tab == tab && app.settings.layout.sidebar_visible;
                    let color = if active {
                        theme::gold_bright()
                    } else {
                        theme::text_muted()
                    };
                    let fill = if active {
                        theme::bg_raised()
                    } else {
                        egui::Color32::TRANSPARENT
                    };
                    let stroke = if active {
                        egui::Stroke::new(1.0, theme::border())
                    } else {
                        egui::Stroke::new(0.0, egui::Color32::TRANSPARENT)
                    };
                    let resp = ui
                        .add_sized(
                            [38.0, 38.0],
                            egui::Button::new(RichText::new(icon).size(18.0).color(color))
                                .fill(fill)
                                .stroke(stroke)
                                .frame(false),
                        )
                        .on_hover_text(tip);
                    if active {
                        let r = resp.rect;
                        ui.painter().rect_filled(
                            egui::Rect::from_min_size(
                                egui::pos2(r.left() - 4.0, r.top() + 8.0),
                                egui::vec2(2.0, r.height() - 16.0),
                            ),
                            1.0,
                            theme::gold(),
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
                if ui
                    .add_sized(
                        [38.0, 38.0],
                        egui::Button::new(RichText::new("⚙").size(18.0).color(theme::text_muted()))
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
