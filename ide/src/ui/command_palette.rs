use crate::app::IdeApp;
use crate::theme;
use eframe::egui::{self, Align2, RichText};

const COMMANDS: &[&str] = &[
    "Open Settings",
    "Quick Open File",
    "New Project…",
    "Toggle Theme",
    "Terminal: New Terminal",
    "Terminal: Split Right",
    "Terminal: Split Down",
    "Terminal: Close Pane",
    "Toggle Sidebar",
    "Toggle Bottom Panel",
    "nth: Sync Now",
    "nth: Toggle Automatic Sync",
    "nth: Open Packages",
    "ESLint: Lint Active File",
    "ESLint: Lint Project",
    "Save File",
    "Git: Commit",
    "Git: Push…",
    "Git: Fetch",
    "Git: Pull (ff-only)",
    "Android: Refresh Devices",
    "Android: Show Android Tab",
    "Android: List Gradle Tasks",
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
                    .selectable_label(false, RichText::new(*c).color(theme::text()))
                    .clicked()
                {
                    run = Some(c);
                }
            }
        });
    if let Some(cmd) = run {
        match cmd {
            "Open Settings" => app.show_settings = true,
            "Quick Open File" => app.open_quick_open(),
            "New Project…" => app.open_new_project(),
            "Android: New Project" => {
                app.open_new_project();
                app.wizard.category = Some("Android".into());
            }
            "Toggle Theme" => app.toggle_theme(),
            "Terminal: New Terminal" => {
                let cwd = app.project_root.clone();
                let ctx = ctx.clone();
                app.terminal.new_tab(&cwd, &ctx);
                app.settings.layout.bottom_panel_visible = true;
                app.bottom_tab = crate::app::BottomTab::Terminal;
            }
            "Terminal: Split Right" => {
                let cwd = app.project_root.clone();
                let start = ctx.clone();
                app.terminal.split_focused(
                    crate::terminal::SplitDirection::Horizontal,
                    &cwd,
                    &start,
                );
                app.settings.layout.bottom_panel_visible = true;
                app.bottom_tab = crate::app::BottomTab::Terminal;
            }
            "Terminal: Split Down" => {
                let cwd = app.project_root.clone();
                let start = ctx.clone();
                app.terminal
                    .split_focused(crate::terminal::SplitDirection::Vertical, &cwd, &start);
                app.settings.layout.bottom_panel_visible = true;
                app.bottom_tab = crate::app::BottomTab::Terminal;
            }
            "Terminal: Close Pane" => app.terminal.close_focused(),
            "Toggle Sidebar" => app.settings.layout.sidebar_visible ^= true,
            "Toggle Bottom Panel" => app.settings.layout.bottom_panel_visible ^= true,
            "nth: Toggle Automatic Sync" => app.toggle_nth_auto_sync(),
            "nth: Sync Now" => app.start_nth_sync("Sync Now"),
            "nth: Open Packages" => {
                app.sidebar_tab = crate::app::SidebarTab::Packages;
                app.settings.layout.sidebar_visible = true;
            }
            "ESLint: Lint Active File" => app.lint_active_file(),
            "ESLint: Lint Project" => app.start_eslint(None),
            "Save File" => app.save_active_file(),
            "Git: Commit" => {
                app.sidebar_tab = crate::app::SidebarTab::Git;
                app.settings.layout.sidebar_visible = true;
            }
            "Git: Push…" => {
                app.sidebar_tab = crate::app::SidebarTab::Git;
                app.settings.layout.sidebar_visible = true;
                app.git_request_push_preview();
            }
            "Git: Fetch" => {
                app.git_error_banner = None;
                app.git_message = None;
                let root = app.project_root.clone();
                app.git_worker
                    .send(&root, crate::git::worker::GitRequest::Fetch);
            }
            "Git: Pull (ff-only)" => {
                app.git_error_banner = None;
                app.git_message = None;
                let root = app.project_root.clone();
                app.git_worker
                    .send(&root, crate::git::worker::GitRequest::Pull);
            }
            "Android: Refresh Devices" => {
                app.android_refresh_devices();
                app.sidebar_tab = crate::app::SidebarTab::Android;
                app.settings.layout.sidebar_visible = true;
            }
            "Android: Show Android Tab" => {
                app.sidebar_tab = crate::app::SidebarTab::Android;
                app.settings.layout.sidebar_visible = true;
            }
            "Android: List Gradle Tasks" => {
                app.android_list_tasks();
                app.settings.layout.bottom_panel_visible = true;
                app.bottom_tab = crate::app::BottomTab::Gradle;
            }
            _ => {}
        }
        app.show_palette = false;
        app.palette_query.clear();
    }
}
