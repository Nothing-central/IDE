use crate::app::IdeApp;
use crate::theme;
use eframe::egui::{self, Align2, RichText};
use std::path::PathBuf;

pub fn show(app: &mut IdeApp, ctx: &egui::Context) {
    if !app.show_quick_open {
        return;
    }
    if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
        app.show_quick_open = false;
        return;
    }
    let light = theme::mode() == crate::theme::ThemeMode::Light;
    let query = app.quick_open_query.trim().to_lowercase();
    let root = app.project_root.clone();
    let matches: Vec<(PathBuf, String, String)> = app
        .quick_open_files
        .iter()
        .filter_map(|path| {
            let relative = path.strip_prefix(&root).unwrap_or(path);
            let rel = relative.display().to_string();
            if !rel.to_lowercase().contains(&query) {
                return None;
            }
            let name = path
                .file_name()
                .map(|name| name.to_string_lossy().to_string())
                .unwrap_or_default();
            Some((path.clone(), name, rel))
        })
        .take(60)
        .collect();
    let icon_names: Vec<String> = matches.iter().map(|(_, name, _)| name.clone()).collect();
    let icons: Vec<Option<egui::TextureHandle>> = icon_names
        .iter()
        .map(|name| app.icons.file_icon(ctx, name, light, 15.0))
        .collect();

    let mut chosen: Option<PathBuf> = None;
    let mut close = false;
    egui::Window::new("quick_open")
        .title_bar(false)
        .anchor(Align2::CENTER_TOP, [0.0, 70.0])
        .fixed_size([560.0, 0.0])
        .collapsible(false)
        .show(ctx, |ui| {
            let response = ui.add(
                egui::TextEdit::singleline(&mut app.quick_open_query)
                    .hint_text("Search files by name…")
                    .desired_width(f32::INFINITY),
            );
            response.request_focus();
            ui.add_space(4.0);
            let enter = ui.input(|i| i.key_pressed(egui::Key::Enter));
            egui::ScrollArea::vertical()
                .max_height(360.0)
                .show(ui, |ui| {
                    for (index, (_, name, rel)) in matches.iter().enumerate() {
                        let row = ui
                            .horizontal(|ui| {
                                if let Some(texture) = &icons[index] {
                                    ui.add(
                                        egui::Image::new(texture)
                                            .fit_to_exact_size(egui::vec2(15.0, 15.0)),
                                    );
                                } else {
                                    let (badge, color) = theme::file_badge(name);
                                    ui.label(
                                        RichText::new(badge).small().strong().color(color),
                                    );
                                }
                                ui.selectable_label(
                                    false,
                                    RichText::new(format!("{name}  ·  {rel}"))
                                        .color(theme::text()),
                                )
                            })
                            .inner;
                        if row.clicked() {
                            chosen = matches[index].0.clone().into();
                        }
                    }
                });
            if enter {
                if let Some((path, _, _)) = matches.first() {
                    chosen = Some(path.clone());
                }
            }
            ui.label(
                RichText::new(format!("{} matching files", matches.len()))
                    .small()
                    .color(theme::text_muted()),
            );
        });
    if chosen.is_some() {
        close = true;
    }
    if close {
        app.show_quick_open = false;
        app.quick_open_query.clear();
    }
    if let Some(path) = chosen {
        app.open_file(&path);
    }
}
