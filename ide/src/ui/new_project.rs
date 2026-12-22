use crate::app::IdeApp;
use crate::theme;
use eframe::egui::{self, Align2, RichText};

pub fn show(app: &mut IdeApp, ctx: &egui::Context) {
    if !app.wizard.open {
        return;
    }
    if ctx.input(|i| i.key_pressed(egui::Key::Escape)) && !app.wizard.creating {
        app.wizard.reset();
        return;
    }
    let templates = app.templates.clone();
    egui::Window::new(RichText::new("New Project").strong().color(theme::gold_bright()))
        .collapsible(false)
        .resizable(true)
        .default_size([660.0, 540.0])
        .anchor(Align2::CENTER_CENTER, [0.0, 0.0])
        .show(ctx, |ui| {
            if let Some(dir) = app.wizard.created_dir.clone() {
                ui.label(
                    RichText::new("Project created")
                        .strong()
                        .color(theme::ok()),
                );
                ui.label(RichText::new(dir.display().to_string()).monospace());
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    if ui.button("Close").clicked() {
                        app.wizard.reset();
                    }
                });
                ui.add_space(6.0);
                scroll_log(ui, &app.wizard.log);
                return;
            }
            if app.wizard.creating {
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label("Creating project…");
                });
                ui.label(
                    RichText::new(format!(
                        "{} in {}",
                        app.wizard.project_name, app.wizard.parent_dir
                    ))
                    .small()
                    .color(theme::text_muted()),
                );
                ui.add_space(6.0);
                scroll_log(ui, &app.wizard.log);
                return;
            }
            if let Some(template_id) = app.wizard.template_id.clone() {
                let Some(template) = templates.iter().find(|t| t.id == template_id).cloned()
                else {
                    app.wizard.back();
                    return;
                };
                wizard_form(app, ui, &template);
            } else {
                template_picker(app, ui, &templates);
            }
        });
}

fn scroll_log(ui: &mut egui::Ui, log: &str) {
    egui::ScrollArea::vertical()
        .auto_shrink([false, false])
        .max_height(360.0)
        .stick_to_bottom(true)
        .show(ui, |ui| {
            ui.add(
                egui::Label::new(
                    RichText::new(log)
                        .monospace()
                        .small()
                        .color(theme::text()),
                )
                .selectable(true),
            );
        });
}

fn template_picker(app: &mut IdeApp, ui: &mut egui::Ui, templates: &[crate::templates::TemplateManifest]) {
    let categories = crate::templates::categories(templates);
    ui.label(
        RichText::new("Choose a category")
            .small()
            .color(theme::text_muted()),
    );
    ui.horizontal_wrapped(|ui| {
        for category in &categories {
            let active = app.wizard.category.as_deref() == Some(category.as_str());
            if ui.selectable_label(active, category).clicked() {
                app.wizard.category = Some(category.clone());
            }
        }
    });
    ui.separator();
    let selected_category = app
        .wizard
        .category
        .clone()
        .or_else(|| categories.first().cloned());
    let mut chosen: Option<String> = None;
    egui::ScrollArea::vertical()
        .auto_shrink([false, false])
        .max_height(380.0)
        .show(ui, |ui| {
            for template in templates
                .iter()
                .filter(|template| Some(&template.category) == selected_category.as_ref())
            {
                egui::Frame::new()
                    .fill(theme::bg_raised())
                    .stroke(egui::Stroke::new(1.0, theme::border()))
                    .corner_radius(6.0)
                    .inner_margin(egui::Margin::symmetric(10, 8))
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.horizontal(|ui| {
                            ui.label(
                                RichText::new(&template.name)
                                    .strong()
                                    .color(theme::gold_bright()),
                            );
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                if ui.button("Use template").clicked() {
                                    chosen = Some(template.id.clone());
                                }
                            });
                        });
                        ui.add(egui::Label::new(
                            RichText::new(&template.description)
                                .small()
                                .color(theme::text_muted()),
                        ));
                    });
                ui.add_space(4.0);
            }
        });
    if let Some(id) = chosen {
        if let Some(template) = templates.iter().find(|template| template.id == id) {
            app.wizard.select_template(template);
        }
    }
}

fn wizard_form(app: &mut IdeApp, ui: &mut egui::Ui, template: &crate::templates::TemplateManifest) {
    ui.horizontal(|ui| {
        if ui.button("← Back").clicked() {
            app.wizard.back();
        }
        ui.label(
            RichText::new(&template.name)
                .strong()
                .color(theme::text()),
        );
    });
    ui.label(
        RichText::new(&template.description)
            .small()
            .color(theme::text_muted()),
    );
    ui.add_space(6.0);
    egui::Grid::new("new_project_fields")
        .num_columns(2)
        .spacing([10.0, 6.0])
        .show(ui, |ui| {
            ui.label("Project name");
            ui.text_edit_singleline(&mut app.wizard.project_name);
            ui.end_row();
            ui.label("Parent folder");
            ui.horizontal(|ui| {
                ui.add(
                    egui::TextEdit::singleline(&mut app.wizard.parent_dir)
                        .desired_width(320.0),
                );
                if ui.button("Browse…").clicked() {
                    if let Some(dir) = rfd::FileDialog::new()
                        .set_directory(&app.wizard.parent_dir)
                        .pick_folder()
                    {
                        app.wizard.parent_dir = dir.display().to_string();
                    }
                }
            });
            ui.end_row();
        });
    ui.add_space(8.0);
    ui.separator();
    ui.label(
        RichText::new("Options")
            .small()
            .strong()
            .color(theme::text_muted()),
    );
    ui.add_space(4.0);
    for question in &template.questions {
        match question.kind {
            crate::templates::QuestionType::Bool => {
                let mut value = matches!(
                    app.wizard.answers.get(&question.id),
                    Some(crate::templates::Answer::Bool(true))
                );
                if ui.checkbox(&mut value, &question.prompt).changed() {
                    app.wizard
                        .answers
                        .insert(question.id.clone(), crate::templates::Answer::Bool(value));
                }
            }
            crate::templates::QuestionType::Choice => {
                let current = app
                    .wizard
                    .answers
                    .get(&question.id)
                    .map(|answer| answer.text())
                    .unwrap_or_default();
                let current_label = question
                    .options
                    .iter()
                    .find(|option| option.value == current)
                    .map(|option| option.label.clone())
                    .unwrap_or_else(|| current.clone());
                ui.horizontal(|ui| {
                    ui.label(&question.prompt);
                    egui::ComboBox::from_id_salt(format!("wizard_q_{}", question.id))
                        .selected_text(current_label)
                        .show_ui(ui, |ui| {
                            for option in &question.options {
                                let selected = option.value == current;
                                if ui.selectable_label(selected, &option.label).clicked() {
                                    app.wizard.answers.insert(
                                        question.id.clone(),
                                        crate::templates::Answer::Choice(option.value.clone()),
                                    );
                                }
                            }
                        });
                });
            }
            crate::templates::QuestionType::Text => {
                let mut text = match app.wizard.answers.get(&question.id) {
                    Some(crate::templates::Answer::Text(text)) => text.clone(),
                    Some(answer) => answer.text(),
                    None => String::new(),
                };
                ui.horizontal(|ui| {
                    ui.label(&question.prompt);
                    let mut edit = egui::TextEdit::singleline(&mut text).desired_width(300.0);
                    if let Some(placeholder) = &question.placeholder {
                        edit = edit.hint_text(placeholder);
                    }
                    if ui.add(edit).changed() {
                        app.wizard
                            .answers
                            .insert(question.id.clone(), crate::templates::Answer::Text(text));
                    }
                });
            }
        }
    }
    if let Some(error) = &app.wizard.error {
        ui.add_space(6.0);
        ui.label(RichText::new(error).small().color(theme::err()));
    }
    ui.add_space(10.0);
    ui.horizontal(|ui| {
        if ui
            .add(egui::Button::new(
                RichText::new("Create Project")
                    .strong()
                    .color(theme::on_accent()),
            ).fill(theme::gold()))
            .clicked()
        {
            app.wizard.start(template);
        }
        ui.label(
            RichText::new(if template.install {
                "Files are generated, then nth installs dependencies."
            } else {
                "Files are generated from the template."
            })
            .small()
            .color(theme::text_muted()),
        );
    });
}
