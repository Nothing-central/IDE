use crate::app::IdeApp;
use crate::theme;
use eframe::egui::{self, RichText};

pub fn show(app: &mut IdeApp, ui: &mut egui::Ui) {
    if app.processes.records.is_empty() {
        ui.label(
            RichText::new(
                "No processes yet. Use the Run button in the toolbar to start a run configuration.",
            )
            .small()
            .color(theme::text_muted()),
        );
        return;
    }
    let records: Vec<(u64, String, bool, Option<String>)> = app
        .processes
        .records
        .iter()
        .map(|record| (record.id, record.name.clone(), record.running, record.url.clone()))
        .collect();
    ui.horizontal_wrapped(|ui| {
        for (id, name, running, url) in &records {
            let selected = app.processes.selected == Some(*id);
            let dot_color = if *running { theme::ok() } else { theme::text_muted() };
            let label = format!("{name} {}{}", if *running { "●" } else { "○" }, if url.is_some() { " ⧉" } else { "" });
            let response = ui
                .add(
                    egui::Button::new(RichText::new(label).color(if selected {
                        theme::gold_bright()
                    } else {
                        theme::text()
                    }))
                    .fill(if selected { theme::bg_raised() } else { theme::bg_panel() }),
                )
                .on_hover_text(if *running { "Running" } else { "Stopped" });
            ui.painter().circle_filled(
                egui::pos2(response.rect.left() + 6.0, response.rect.center().y),
                3.0,
                dot_color,
            );
            if response.clicked() {
                app.processes.selected = Some(*id);
            }
        }
        if app.processes.any_running() && ui.button("Stop all").clicked() {
            app.stop_processes();
        }
    });
    ui.separator();
    let selected = app
        .processes
        .selected
        .and_then(|id| app.processes.record(id).cloned())
        .or_else(|| app.processes.records.last().cloned());
    let Some(record) = selected else {
        return;
    };
    let mut open_url = false;
    let mut stop = false;
    ui.horizontal_wrapped(|ui| {
        ui.label(RichText::new(&record.name).strong().color(theme::text()));
        ui.label(
            RichText::new(&record.command_line)
                .small()
                .monospace()
                .color(theme::text_muted()),
        );
        if let Some(url) = &record.url {
            ui.label(RichText::new(url).small().color(theme::gold_bright()));
            if ui.button("Open in browser").clicked() {
                open_url = true;
            }
        }
        if record.running {
            ui.label(RichText::new("running").small().color(theme::ok()));
            if ui.button("Stop").clicked() {
                stop = true;
            }
        } else if let Some(exit) = &record.exit {
            ui.label(RichText::new(exit).small().color(theme::text_muted()));
        }
    });
    ui.add_space(2.0);
    let output = crate::process::strip_ansi(&record.output);
    egui::ScrollArea::vertical()
        .auto_shrink([false, false])
        .stick_to_bottom(true)
        .show(ui, |ui| {
            ui.add(
                egui::Label::new(
                    RichText::new(output)
                        .monospace()
                        .small()
                        .color(theme::text()),
                )
                .selectable(true),
            );
        });
    if open_url {
        if let Some(url) = &record.url {
            if let Err(error) = crate::process::open_in_browser(url) {
                app.status_message = Some((error, true));
            } else {
                app.status_message = Some((format!("Opened {url} in browser"), false));
            }
        }
    }
    if stop {
        app.processes.stop(record.id);
        app.status_message = Some((format!("Stop requested for {}", record.name), false));
    }
}
