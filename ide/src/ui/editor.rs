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
            let show_numbers = app.settings.editor.line_numbers;
            let word_wrap = app.settings.editor.word_wrap;
            let tab_width = app.settings.editor.tab_width.clamp(1, 16) as usize;
            let active = app.active_file.min(app.files.len().saturating_sub(1));
            app.active_file = active;
            let text_edit_id = egui::Id::new(("editor_text", active));
            let previous_cursor = app.editor_cursor;
            let mut new_cursor: Option<crate::app::EditorCursor> = None;
            egui::Frame::new()
                .fill(theme::bg_base())
                .inner_margin(egui::Margin::symmetric(10, 6))
                .show(ui, |ui| {
                    let scroll = if word_wrap {
                        egui::ScrollArea::vertical()
                    } else {
                        egui::ScrollArea::both()
                    };
                    scroll.auto_shrink(false).show(ui, |ui| {
                        let focused = ui.memory(|memory| memory.has_focus(text_edit_id));
                        let file = &mut app.files[active];
                        if focused
                            && ui.input_mut(|input| {
                                input.consume_key(egui::Modifiers::NONE, egui::Key::Tab)
                            })
                        {
                            let char_count = file.text.chars().count();
                            let cursor_char = previous_cursor
                                .map(|cursor| cursor.char_index.min(char_count))
                                .unwrap_or(0);
                            let column = previous_cursor.map(|cursor| cursor.column).unwrap_or(0);
                            let spaces = tab_width - (column % tab_width);
                            let byte_index = file
                                .text
                                .char_indices()
                                .nth(cursor_char)
                                .map(|(index, _)| index)
                                .unwrap_or(file.text.len());
                            file.text.insert_str(byte_index, &" ".repeat(spaces));
                            file.dirty = true;
                            let new_index = cursor_char + spaces;
                            if let Some(mut state) =
                                egui::text_edit::TextEditState::load(ui.ctx(), text_edit_id)
                            {
                                state
                                    .cursor
                                    .set_char_range(Some(egui::text::CCursorRange::one(
                                        egui::text::CCursor::new(new_index),
                                    )));
                                state.store(ui.ctx(), text_edit_id);
                            }
                            new_cursor = Some(crate::app::EditorCursor {
                                char_index: new_index,
                                line: previous_cursor.map(|cursor| cursor.line).unwrap_or(1),
                                column: column + spaces,
                            });
                        }
                        let line_count = file.text.split('\n').count().max(1);
                        ui.horizontal_top(|ui| {
                            if show_numbers {
                                ui.vertical(|ui| {
                                    ui.spacing_mut().item_spacing.y = 0.0;
                                    for number in 1..=line_count {
                                        ui.label(
                                            RichText::new(format!("{number:>4}"))
                                                .font(font.clone())
                                                .color(theme::text_muted()),
                                        );
                                    }
                                });
                                ui.add_space(6.0);
                            }
                            let desired_width = if word_wrap {
                                ui.available_width().max(120.0)
                            } else {
                                ui.available_width().max(120.0)
                            };
                            let output = egui::TextEdit::multiline(&mut file.text)
                                .id(text_edit_id)
                                .font(font.clone())
                                .lock_focus(false)
                                .text_color(theme::text())
                                .frame(egui::Frame::NONE)
                                .desired_width(desired_width)
                                .desired_rows(line_count.max(24))
                                .show(ui);
                            if output.response.changed() {
                                file.dirty = true;
                            }
                            if let Some(range) = output.cursor_range {
                                let char_index = range.primary.index.0;
                                let (line, column) = cursor_line_column(&file.text, char_index);
                                new_cursor = Some(crate::app::EditorCursor {
                                    char_index,
                                    line,
                                    column,
                                });
                            }
                        });
                    });
                });
            if new_cursor.is_some() {
                app.editor_cursor = new_cursor;
            }
        });
}

fn cursor_line_column(text: &str, char_index: usize) -> (usize, usize) {
    let mut line = 1usize;
    let mut column = 0usize;
    for (index, ch) in text.chars().enumerate() {
        if index >= char_index {
            break;
        }
        if ch == '\n' {
            line += 1;
            column = 0;
        } else {
            column += 1;
        }
    }
    (line, column)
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
                                ui.label(RichText::new(badge).small().strong().color(badge_color));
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
    let icon = app.icons.file_icon(ui.ctx(), &name, light, 16.0);
    let header_ctx = ui.ctx().clone();
    let _ = &header_ctx;
    egui::Frame::new()
        .fill(theme::bg_base())
        .inner_margin(egui::Margin::symmetric(12, 8))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                if let Some(texture) = &icon {
                    ui.add(egui::Image::new(texture).fit_to_exact_size(egui::vec2(16.0, 16.0)));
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
