use crate::app::IdeApp;
use crate::theme;
use eframe::egui::{self, Align2, RichText};

const COMMANDS: &[&str] = &[
    "Open Settings",
    "Toggle Sidebar",
    "Toggle Bottom Panel",
    "nth: Sync Now",
    "nth: Toggle Automatic Sync",
    "Git: Commit",
    "Android: New Project",
];

pub fn show(app: &mut IdeApp, ctx: &egui::Context) {
    if !app.show_palette {
        return;
    }
    if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
        app.show_palette = false;
        return;
    }
    let mut run: Option<&str> = None;
    egui::Window::new("palette")
        .title_bar(false)
        .anchor(Align2::CENTER_TOP, [0.0, 80.0])
        .fixed_size([520.0, 0.0])
        .show(ctx, |ui| {
            let r = ui.add(
                egui::TextEdit::singleline(&mut app.palette_query)
                    .hint_text("Type a command…")
                    .desired_width(f32::INFINITY),
            );
            r.request_focus();
            ui.add_space(6.0);
            let q = app.palette_query.to_lowercase();
            for c in COMMANDS.iter().filter(|c| c.to_lowercase().contains(&q)) {
                if ui
                    .selectable_label(false, RichText::new(*c).color(theme::TEXT))
                    .clicked()
                {
                    run = Some(c);
                }
            }
        });
    if let Some(cmd) = run {
        match cmd {
            "Open Settings" => app.show_settings = true,
            "Toggle Sidebar" => app.settings.layout.sidebar_visible ^= true,
            "Toggle Bottom Panel" => app.settings.layout.bottom_panel_visible ^= true,
            "nth: Toggle Automatic Sync" => app.settings.nth.enable_auto_sync ^= true,
            _ => {} // TODO: wire remaining commands
        }
        app.show_palette = false;
        app.palette_query.clear();
    }
}
