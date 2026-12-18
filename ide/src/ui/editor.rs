use crate::app::IdeApp;
use crate::theme;
use eframe::egui::{self, RichText};

pub fn show(app: &mut IdeApp, ui: &mut egui::Ui) {
    egui::CentralPanel::default()
        .frame(
            egui::Frame::new()
                .fill(theme::bg_base())
                .inner_margin(egui::Margin::same(0)),
        )
        .show(ui, |ui| {
            if app.files.is_empty() {
                welcome(app, ui);
                return;
            }
            tab_strip(app, ui);
            ui.separator();
            header(app, ui);
            ui.add_space(4.0);

            let font = egui::FontId::monospace(app.settings.editor.font_size);
            let file = &mut app.files[app.active_file];
            egui::Frame::new()
                .fill(theme::bg_base())
                .inner_margin(egui::Margin::symmetric(10, 6))
                .show(ui, |ui| {
                    egui::ScrollArea::both().auto_shrink(false).show(ui, |ui| {
                        let resp = ui.add_sized(
                            ui.available_size(),
                            egui::TextEdit::multiline(&mut file.text)
                                .font(font)
                                .code_editor()
                                .text_color(theme::text())
                                .frame(egui::Frame::NONE)
                                .desired_width(f32::INFINITY),
                        );
                        if resp.changed() {
                            file.dirty = true;
                        }
                    });
                });
        });
}

fn tab_strip(app: &mut IdeApp, ui: &mut egui::Ui) {
    egui::Frame::new()
        .fill(theme::bg_panel())
        .inner_margin(egui::Margin::symmetric(8, 4))
        .show(ui, |ui| {
            let light = theme::mode() == crate::theme::ThemeMode::Light;
            let tab_names: Vec<String> = app.files.iter().map(|f| f.name.clone()).collect();
            let tab_icons: Vec<Option<egui::TextureHandle>> = tab_names
                .iter()
                .map(|name| app.icons.file_icon(ui.ctx(), name, light, 15.0))
                .collect();
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 4.0;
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
                        theme::gold_bright()
                    } else {
                        theme::text_muted()
                    };
                    let tab_response = ui
                        .horizontal(|ui| {
                            if let Some(texture) = &tab_icons[i] {
                                ui.add(
                                    egui::Image::new(texture)
                                        .fit_to_exact_size(egui::vec2(15.0, 15.0)),
                                );
                            } else {
                                ui.label(
                                    RichText::new(badge).small().strong().color(badge_color),
                                );
                            }
                            ui.selectable_label(active, RichText::new(label).color(color))
                        })
                        .inner;
                    if tab_response.clicked() {
                        app.active_file = i;
                    }
                    if ui.small_button("×").on_hover_text("Close tab").clicked() {
                        close = Some(i);
                    }
                    ui.add_space(4.0);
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
        });
}

fn header(app: &mut IdeApp, ui: &mut egui::Ui) {
    let name = app.files[app.active_file].name.clone();
    let line_count = app.files[app.active_file].text.lines().count().max(1);
    let relative = app.files[app.active_file]
        .path
        .as_ref()
        .and_then(|path| path.strip_prefix(&app.project_root).ok())
        .map(|path| path.display().to_string())
        .unwrap_or_else(|| name.clone());
    let (badge, badge_color) = theme::file_badge(&name);
    let light = theme::mode() == crate::theme::ThemeMode::Light;
    let icon = app
        .icons
        .file_icon(ui.ctx(), &name, light, 16.0);
    let header_ctx = ui.ctx().clone();
    let _ = &header_ctx;
    egui::Frame::new()
        .fill(theme::bg_base())
        .inner_margin(egui::Margin::symmetric(12, 8))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                if let Some(texture) = &icon {
                    ui.add(
                        egui::Image::new(texture).fit_to_exact_size(egui::vec2(16.0, 16.0)),
                    );
                } else {
                    ui.label(RichText::new(badge).small().strong().color(badge_color));
                }
                ui.label(RichText::new(&name).strong().color(theme::text()));
                ui.label(
                    RichText::new(format!("· {relative}"))
                        .small()
                        .color(theme::text_muted()),
                );
                ui.label(
                    RichText::new(format!("· {line_count} lines"))
                        .small()
                        .color(theme::text_muted()),
                );
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let dirty = app.files[app.active_file].dirty;
                    if ui
                        .add_enabled(dirty, egui::Button::new("Save"))
                        .on_hover_text("Save file (Ctrl+S)")
                        .clicked()
                    {
                        app.save_active_file();
                    }
                    let lintable = app
                        .files
                        .get(app.active_file)
                        .and_then(|file| file.path.as_deref())
                        .is_some_and(crate::lint::is_lintable);
                    if ui
                        .add_enabled(lintable && !app.lint_busy, egui::Button::new("Lint"))
                        .on_hover_text("Run project ESLint on this file")
                        .clicked()
                    {
                        app.lint_active_file();
                    }
                });
            });
        });
}

fn welcome(app: &mut IdeApp, ui: &mut egui::Ui) {
    ui.centered_and_justified(|ui| {
        ui.vertical_centered(|ui| {
            ui.add_space(48.0);
            ui.label(
                RichText::new("NOTHING IDE")
                    .size(34.0)
                    .strong()
                    .color(theme::gold_bright()),
            );
            ui.add_space(4.0);
            ui.label(
                RichText::new("A fast Rust workspace for web and Android projects")
                    .size(15.0)
                    .color(theme::text_muted()),
            );
            ui.add_space(24.0);
            egui::Frame::new()
                .fill(theme::bg_panel())
                .stroke(egui::Stroke::new(1.0, theme::border()))
                .corner_radius(12.0)
                .inner_margin(20.0)
                .show(ui, |ui| {
                    ui.set_width(560.0);
                    ui.label(
                        RichText::new("GET STARTED")
                            .small()
                            .strong()
                            .color(theme::gold_dim()),
                    );
                    ui.add_space(8.0);
                    if ui
                        .add(
                            egui::Button::new(
                                RichText::new("Open folder…").strong().color(theme::bg_deepest()),
                            )
                            .fill(theme::gold_bright()),
                        )
                        .clicked()
                    {
                        if let Some(path) = rfd::FileDialog::new()
                            .set_directory(&app.project_root)
                            .pick_folder()
                        {
                            app.open_folder(&path);
                        }
                    }
                    ui.add_space(6.0);
                    if ui.button("New project…").clicked() {
                        app.open_new_project();
                    }
                    ui.add_space(14.0);
                    ui.separator();
                    ui.add_space(8.0);
                    for (title, detail) in [
                        ("nth", "Install, sync, and search npm packages without leaving the editor."),
                        ("ESLint", "Save a JavaScript or TypeScript file to see problems in the Problems panel."),
                        ("Terminal", "Run shell commands in the project folder with Ctrl+J."),
                        ("Command palette", "Press Ctrl+Shift+P to search every action."),
                    ] {
                        ui.horizontal(|ui| {
                            ui.label(
                                RichText::new(format!("{title:<16}"))
                                    .small()
                                    .strong()
                                    .color(theme::gold_bright()),
                            );
                            ui.label(RichText::new(detail).small().color(theme::text_muted()));
                        });
                    }
                    ui.add_space(8.0);
                    ui.label(
                        RichText::new("Ctrl+O open folder  ·  Ctrl+S save  ·  Ctrl+, settings")
                            .small()
                            .color(theme::text_muted()),
                    );
                });
        });
    });
}
