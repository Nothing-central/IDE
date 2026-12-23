use crate::app::{IdeApp, SidebarTab};
use crate::theme;
use eframe::egui::{self, RichText};
use std::path::{Path, PathBuf};

pub fn show(app: &mut IdeApp, ui: &mut egui::Ui) {
    let resp = egui::Panel::left("sidebar")
        .default_size(app.settings.layout.sidebar_width)
        .size_range(180.0..=520.0)
        .frame(
            egui::Frame::new()
                .fill(theme::bg_panel())
                .inner_margin(10.0),
        )
        .show(ui, |ui| match app.sidebar_tab {
            SidebarTab::Files => files(app, ui),
            SidebarTab::Search => search(app, ui),
            SidebarTab::Git => crate::ui::git_panel::show(app, ui),
            SidebarTab::Packages => packages(app, ui),
            SidebarTab::Android => crate::ui::android_panel::sidebar(app, ui),
        });
    app.settings.layout.sidebar_width = resp.response.rect.width();
}

fn files(app: &mut IdeApp, ui: &mut egui::Ui) {
    ui.horizontal(|ui| {
        theme::section_label(ui, "Explorer");
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if ui.small_button("Open folder").clicked() {
                if let Some(path) = rfd::FileDialog::new()
                    .set_directory(&app.project_root)
                    .pick_folder()
                {
                    app.open_folder(&path);
                }
            }
        });
    });
    ui.add_space(4.0);

    ui.horizontal(|ui| {
        ui.add(
            egui::TextEdit::singleline(&mut app.open_folder_path)
                .hint_text("Folder path")
                .desired_width(f32::INFINITY),
        );
        if ui.small_button("Go").clicked() {
            let path = PathBuf::from(app.open_folder_path.trim());
            app.open_folder(&path);
        }
    });
    ui.add_space(6.0);

    let project_name = app
        .project_root
        .file_name()
        .map(|name| name.to_string_lossy().to_string())
        .unwrap_or_else(|| "IDE ide".into());
    let root = app.project_root.clone();
    let state = egui::collapsing_header::CollapsingState::load_with_default_open(
        ui.ctx(),
        ui.make_persistent_id(("project-root", &root)),
        true,
    );
    let light = theme::mode() == crate::theme::ThemeMode::Light;
    let root_icon =
        app.icons
            .folder_icon(ui.ctx(), &project_name, state.is_open(), true, light, 16.0);
    let root_name = project_name.clone();
    state
        .show_header(ui, |ui| {
            ui.horizontal(|ui| {
                if let Some(texture) = &root_icon {
                    ui.add(egui::Image::new(texture).fit_to_exact_size(egui::vec2(16.0, 16.0)));
                } else {
                    ui.label(RichText::new("▸").color(theme::gold_bright()));
                }
                ui.label(
                    egui::RichText::new(root_name)
                        .strong()
                        .color(theme::gold_bright()),
                );
            });
        })
        .body(|ui| show_directory(app, ui, &root, 0));
}

fn search(app: &mut IdeApp, ui: &mut egui::Ui) {
    theme::section_label(ui, "Search in files");
    ui.add_space(6.0);
    let response = ui.add(
        egui::TextEdit::singleline(&mut app.search_query)
            .hint_text("Search project text")
            .desired_width(f32::INFINITY),
    );
    let query = app.search_query.trim().to_lowercase();
    if query.is_empty() {
        ui.add_space(8.0);
        ui.label(
            RichText::new("Searches text files in the open folder.").color(theme::text_muted()),
        );
        return;
    }
    if response.changed() || app.search_cached_query != query {
        app.search_results.clear();
        collect_matches(&app.project_root, &query, &mut app.search_results, 0);
        app.search_cached_query = query;
    }
    ui.add_space(6.0);
    ui.label(
        RichText::new(format!("{} matches", app.search_results.len()))
            .small()
            .color(theme::text_muted()),
    );
    let mut selected = None;
    egui::ScrollArea::vertical().show(ui, |ui| {
        for (path, line, text) in &app.search_results {
            let label = format!(
                "{}:{}  {}",
                path.strip_prefix(&app.project_root)
                    .unwrap_or(path)
                    .display(),
                line,
                text.trim()
            );
            if ui
                .selectable_label(false, RichText::new(label).small())
                .clicked()
            {
                selected = Some(path.clone());
            }
        }
    });
    if let Some(path) = selected {
        app.open_file(&path);
    }
}

fn collect_matches(
    directory: &Path,
    query: &str,
    results: &mut Vec<(PathBuf, usize, String)>,
    depth: usize,
) {
    if depth > 12 || results.len() >= 500 {
        return;
    }
    let Ok(entries) = std::fs::read_dir(directory) else {
        return;
    };
    for entry in entries.flatten() {
        if results.len() >= 500 {
            break;
        }
        let path = entry.path();
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        if matches!(
            name.as_ref(),
            ".git"
                | "target"
                | "node_modules"
                | ".next"
                | ".cache"
                | ".nth-cache"
                | "dist"
                | "build"
        ) {
            continue;
        }
        if path.is_dir() {
            collect_matches(&path, query, results, depth + 1);
        } else if path
            .metadata()
            .map(|meta| meta.len() <= 2 * 1024 * 1024)
            .unwrap_or(false)
        {
            let Ok(text) = std::fs::read_to_string(&path) else {
                continue;
            };
            for (index, line) in text.lines().enumerate() {
                if line.to_lowercase().contains(query) {
                    results.push((path.clone(), index + 1, line.chars().take(240).collect()));
                    if results.len() >= 500 {
                        break;
                    }
                }
            }
        }
    }
}

fn show_directory(app: &mut IdeApp, ui: &mut egui::Ui, directory: &Path, depth: usize) {
    if depth > 5 {
        return;
    }

    let mut entries: Vec<PathBuf> = std::fs::read_dir(directory)
        .into_iter()
        .flatten()
        .filter_map(|entry| entry.ok())
        .map(|entry| entry.path())
        .filter(|path| {
            let name = path.file_name().unwrap_or_default().to_string_lossy();
            let excluded = matches!(
                name.as_ref(),
                ".git" | "target" | "node_modules" | ".cache" | ".nth-cache"
            );
            !excluded
        })
        .collect();
    entries.sort_by(|a, b| {
        let a_dir = a.is_dir();
        let b_dir = b.is_dir();
        b_dir
            .cmp(&a_dir)
            .then_with(|| a.file_name().cmp(&b.file_name()))
    });

    for path in entries {
        if path.is_dir() {
            let name = path
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .to_string();
            let state = egui::collapsing_header::CollapsingState::load_with_default_open(
                ui.ctx(),
                ui.make_persistent_id(("project-directory", &path)),
                depth < 1,
            );
            let light = theme::mode() == crate::theme::ThemeMode::Light;
            let icon = app
                .icons
                .folder_icon(ui.ctx(), &name, state.is_open(), false, light, 16.0);
            state
                .show_header(ui, |ui| {
                    ui.horizontal(|ui| {
                        if let Some(texture) = &icon {
                            ui.add(
                                egui::Image::new(texture).fit_to_exact_size(egui::vec2(16.0, 16.0)),
                            );
                        } else {
                            ui.label(RichText::new("▸").color(theme::text_muted()));
                        }
                        ui.label(egui::RichText::new(name).color(theme::text()));
                    });
                })
                .body(|ui| show_directory(app, ui, &path, depth + 1));
        } else {
            let name = path
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .to_string();
            let light = theme::mode() == crate::theme::ThemeMode::Light;
            let (badge, badge_color) = theme::file_badge(&name);
            let icon = app.icons.file_icon(ui.ctx(), &name, light, 16.0);
            let active = app
                .files
                .get(app.active_file)
                .and_then(|file| file.path.as_deref())
                == Some(path.as_path());
            let row = ui.horizontal(|ui| {
                ui.add_space((depth as f32) * 10.0);
                if let Some(texture) = &icon {
                    ui.add(egui::Image::new(texture).fit_to_exact_size(egui::vec2(16.0, 16.0)));
                } else {
                    ui.label(RichText::new(badge).small().strong().color(badge_color));
                }
                ui.selectable_label(
                    active,
                    egui::RichText::new(&name).color(if active {
                        theme::gold_bright()
                    } else {
                        theme::text()
                    }),
                )
            });
            if row.inner.clicked() {
                app.open_file(&path);
            }
        }
    }
}

fn packages(app: &mut IdeApp, ui: &mut egui::Ui) {
    theme::section_label(ui, "nth · npm packages");
    ui.add_space(6.0);
    if !app.settings.nth.enable_auto_sync {
        ui.label(
            RichText::new(
                "nth is off. Enable automatic sync in Settings to search or install npm packages.",
            )
            .color(theme::text_muted()),
        );
        return;
    }

    let snapshot = app.nth_snapshot.clone();
    let busy = app.nth_busy;
    ui.label(
        RichText::new(format!(
            "{} / {} direct dependencies installed",
            snapshot.installed_count(),
            snapshot.dependencies.len()
        ))
        .small()
        .color(if snapshot.is_synced() {
            theme::ok()
        } else {
            theme::text_muted()
        }),
    );
    ui.horizontal(|ui| {
        if ui
            .add_enabled(
                snapshot.has_package_json && !busy,
                egui::Button::new("Sync project"),
            )
            .clicked()
        {
            app.start_nth_sync("Sync project");
        }
        if ui.small_button("Refresh").clicked() {
            app.refresh_nth_snapshot();
        }
    });
    if let Some(operation) = &app.nth_operation {
        ui.horizontal(|ui| {
            ui.spinner();
            ui.label(
                RichText::new(format!("{operation}…"))
                    .small()
                    .color(theme::warn()),
            );
        });
    }
    if let Some(error) = &app.nth_error {
        ui.label(RichText::new(error).small().color(theme::err()));
    } else if let Some(message) = &app.nth_last_message {
        ui.label(RichText::new(message).small().color(theme::ok()));
    }

    ui.add_space(8.0);
    theme::section_label(ui, "Dependencies");
    ui.add_space(4.0);
    if !snapshot.has_package_json {
        ui.label(
            RichText::new("No package.json in this folder.")
                .small()
                .color(theme::text_muted()),
        );
    } else if snapshot.dependencies.is_empty() {
        ui.label(
            RichText::new("No dependencies in package.json.")
                .small()
                .color(theme::text_muted()),
        );
    } else {
        let mut remove: Option<String> = None;
        egui::ScrollArea::vertical()
            .id_salt("nth_dependencies")
            .max_height(180.0)
            .show(ui, |ui| {
                for dependency in &snapshot.dependencies {
                    ui.horizontal(|ui| {
                        ui.vertical(|ui| {
                            ui.label(
                                RichText::new(&dependency.name)
                                    .monospace()
                                    .color(theme::text()),
                            );
                            let installed =
                                dependency.installed.as_deref().unwrap_or("not installed");
                            ui.label(
                                RichText::new(format!(
                                    "{} · {} · {installed}",
                                    dependency.kind, dependency.requirement
                                ))
                                .small()
                                .color(
                                    if dependency.installed.is_some() {
                                        theme::text_muted()
                                    } else {
                                        theme::warn()
                                    },
                                ),
                            );
                        });
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui
                                .add_enabled(!busy, egui::Button::new("Remove").small())
                                .clicked()
                            {
                                remove = Some(dependency.name.clone());
                            }
                        });
                    });
                    ui.separator();
                }
            });
        if let Some(name) = remove {
            app.start_nth_uninstall(name);
        }
    }

    ui.add_space(8.0);
    theme::section_label(ui, "Search npm");
    ui.add_space(4.0);
    ui.horizontal(|ui| {
        ui.label(RichText::new("Add as").small().color(theme::text_muted()));
        let label = match app.pkg_save_type {
            nth::SaveType::Dev => "Dev dependency",
            nth::SaveType::Optional => "Optional dependency",
            _ => "Prod dependency",
        };
        egui::ComboBox::from_id_salt("pkg_save_type")
            .selected_text(RichText::new(label).small())
            .show_ui(ui, |ui| {
                for (value, text) in [
                    (nth::SaveType::Prod, "Prod dependency"),
                    (nth::SaveType::Dev, "Dev dependency"),
                    (nth::SaveType::Optional, "Optional dependency"),
                ] {
                    if ui
                        .selectable_label(app.pkg_save_type == value, text)
                        .clicked()
                    {
                        app.pkg_save_type = value;
                    }
                }
            });
    });
    let mut search = false;
    ui.horizontal(|ui| {
        let response = ui.add(
            egui::TextEdit::singleline(&mut app.pkg_query)
                .hint_text("Package name")
                .desired_width(f32::INFINITY),
        );
        if response.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
            search = true;
        }
        if ui
            .add_enabled(
                !app.pkg_search_busy && !app.pkg_query.trim().is_empty(),
                egui::Button::new("Search"),
            )
            .clicked()
        {
            search = true;
        }
    });
    if search {
        app.start_nth_search();
    }
    if app.pkg_search_busy {
        ui.horizontal(|ui| {
            ui.spinner();
            ui.label(
                RichText::new("Searching npm…")
                    .small()
                    .color(theme::text_muted()),
            );
        });
    }
    if let Some(error) = &app.pkg_search_error {
        ui.label(RichText::new(error).small().color(theme::err()));
    }
    if app.pkg_results.is_empty() && !app.pkg_search_busy && app.pkg_search_error.is_none() {
        ui.label(
            RichText::new("Search for packages on the public npm registry.")
                .small()
                .color(theme::text_muted()),
        );
    }
    let results = app.pkg_results.clone();
    let mut add: Option<String> = None;
    egui::ScrollArea::vertical()
        .id_salt("nth_search_results")
        .show(ui, |ui| {
            for hit in &results {
                egui::Frame::new()
                    .fill(theme::bg_raised())
                    .corner_radius(6.0)
                    .inner_margin(8.0)
                    .show(ui, |ui| {
                        ui.label(
                            RichText::new(format!("{}@{}", hit.name, hit.version))
                                .strong()
                                .color(theme::gold_bright()),
                        );
                        if !hit.description.is_empty() {
                            ui.label(
                                RichText::new(&hit.description)
                                    .small()
                                    .color(theme::text_muted()),
                            );
                        }
                        let already = snapshot
                            .dependencies
                            .iter()
                            .any(|dependency| dependency.name == hit.name);
                        ui.horizontal(|ui| {
                            if already {
                                ui.label(
                                    RichText::new("in package.json").small().color(theme::ok()),
                                );
                            }
                            if ui
                                .add_enabled(!busy, egui::Button::new("Add").small())
                                .clicked()
                            {
                                add = Some(format!("{}@{}", hit.name, hit.version));
                            }
                        });
                    });
            }
        });
    if let Some(spec) = add {
        let save_type = app.pkg_save_type;
        let section = match save_type {
            nth::SaveType::Dev => "devDependencies",
            nth::SaveType::Optional => "optionalDependencies",
            _ => "dependencies",
        };
        app.start_nth_install_to(
            vec![spec.clone()],
            &format!("Add {spec} to {section}"),
            save_type,
        );
    }
}
