use crate::app::IdeApp;
use crate::theme;
use eframe::egui::{self, RichText};

pub fn show(app: &mut IdeApp, ui: &mut egui::Ui) {
    egui::CentralPanel::default()
        .frame(egui::Frame::new().fill(theme::BG_BASE))
        .show(ui, |ui| {
            // Tab strip
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 2.0;
                let mut close: Option<usize> = None;
                for (i, f) in app.files.iter().enumerate() {
                    let active = i == app.active_file;
                    let (badge, badge_color) = theme::file_badge(&f.name);
                    let label = if f.dirty {
                        format!("● {}", f.name)
                    } else {
                        f.name.clone()
                    };
                    let color = if active {
                        theme::GOLD_BRIGHT
                    } else {
                        theme::TEXT_MUTED
                    };
                    let tab_response = ui
                        .horizontal(|ui| {
                            ui.label(RichText::new(badge).small().strong().color(badge_color));
                            ui.selectable_label(active, RichText::new(label).color(color))
                        })
                        .inner;
                    if tab_response.clicked() {
                        app.active_file = i;
                    }
                    if ui.small_button("×").on_hover_text("Close tab").clicked() {
                        close = Some(i);
                    }
                    ui.add_space(6.0);
                }
                if let Some(i) = close {
                    if app.files[i].dirty {
                        app.status_message = Some((
                            format!("Save {} before closing it", app.files[i].name),
                            true,
                        ));
                    } else {
                        app.files.remove(i);
                        app.active_file = app.active_file.min(app.files.len().saturating_sub(1));
                    }
                }
            });
            ui.separator();

            if app.files.is_empty() {
                ui.centered_and_justified(|ui| {
                    ui.vertical_centered(|ui| {
                        ui.label(
                            RichText::new("Open a folder to start editing")
                                .size(24.0)
                                .strong()
                                .color(theme::GOLD_DIM),
                        );
                        ui.label(
                            RichText::new("Use Explorer → Open folder to choose a project.")
                                .color(theme::TEXT_MUTED),
                        );
                    });
                });
                return;
            }

            let name = app.files[app.active_file].name.clone();
            let relative = app.files[app.active_file]
                .path
                .as_ref()
                .and_then(|path| path.strip_prefix(&app.project_root).ok())
                .map(|path| path.display().to_string())
                .unwrap_or_else(|| name.clone());
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new(format!(
                        "{} › {relative}",
                        app.project_root
                            .file_name()
                            .unwrap_or_default()
                            .to_string_lossy()
                    ))
                    .small()
                    .color(theme::TEXT_MUTED),
                );
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui
                        .add_enabled(app.files[app.active_file].dirty, egui::Button::new("Save"))
                        .clicked()
                    {
                        app.save_active_file();
                    }
                });
            });
            ui.add_space(4.0);

            // TODO: replace TextEdit with the real editor widget (tree-sitter highlighting, LSP).
            let font = egui::FontId::monospace(app.settings.editor.font_size);
            let file = &mut app.files[app.active_file];
            egui::ScrollArea::both().auto_shrink(false).show(ui, |ui| {
                let resp = ui.add_sized(
                    ui.available_size(),
                    egui::TextEdit::multiline(&mut file.text)
                        .font(font)
                        .code_editor()
                        .frame(egui::Frame::NONE)
                        .desired_width(f32::INFINITY),
                );
                if resp.changed() {
                    file.dirty = true;
                }
            });
        });
}
