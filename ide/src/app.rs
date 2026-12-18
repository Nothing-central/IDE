use crate::lint::{LintDiagnostic, LintEvent};
use crate::nth_embed::{self, NthEvent, PackageHit, ProjectSnapshot};
use crate::settings::Settings;
use crate::theme;
use crate::ui;
use eframe::egui;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::{
    mpsc::{self, Receiver, Sender},
    Arc, Mutex,
};
use std::time::Duration;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum SidebarTab {
    Files,
    Search,
    Git,
    Packages, // nth package search
    Android,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum BottomTab {
    Terminal,
    Problems,
    Gradle,
    Logcat,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum SettingsSection {
    Editor,
    Nth,
    Appearance,
}

pub struct OpenFile {
    pub name: String,
    pub text: String,
    pub dirty: bool,
    pub path: Option<PathBuf>,
}

pub struct IdeApp {
    pub settings: Settings,
    pub sidebar_tab: SidebarTab,
    pub bottom_tab: BottomTab,
    pub files: Vec<OpenFile>,
    pub active_file: usize,
    pub show_settings: bool,
    pub settings_section: SettingsSection,
    pub show_palette: bool,
    pub palette_query: String,
    pub show_nth_toast: bool,
    pub pkg_query: String,
    pub pkg_results: Vec<PackageHit>,
    pub pkg_search_busy: bool,
    pub pkg_search_error: Option<String>,
    pub pkg_search_sent: String,
    pub nth_tx: Sender<NthEvent>,
    pub nth_rx: Receiver<NthEvent>,
    pub nth_snapshot: ProjectSnapshot,
    pub nth_busy: bool,
    pub nth_operation: Option<String>,
    pub nth_error: Option<String>,
    pub nth_last_message: Option<String>,
    pub lint_tx: Sender<LintEvent>,
    pub lint_rx: Receiver<LintEvent>,
    pub lint_busy: bool,
    pub lint_error: Option<String>,
    pub lint_target: Option<PathBuf>,
    pub lint_diagnostics: Vec<LintDiagnostic>,
    pub terminal_input: String,
    pub terminal_output: String,
    pub terminal_running: bool,
    pub terminal_rx: Option<Receiver<TerminalEvent>>,
    pub terminal_child: Option<Arc<Mutex<Child>>>,
    pub search_query: String,
    pub search_cached_query: String,
    pub search_results: Vec<(PathBuf, usize, String)>,
    pub open_folder_path: String,
    pub status_message: Option<(String, bool)>,
    pub project_root: PathBuf,
    pub file_icons: FileIcons,
}

pub enum TerminalEvent {
    Started(Arc<Mutex<Child>>),
    Output(String),
    Finished(String),
}

pub struct FileIcons {
    pub folder: egui::TextureHandle,
    pub folder_open: egui::TextureHandle,
    pub file: egui::TextureHandle,
}

impl IdeApp {
    pub fn new(cc: &eframe::CreationContext<'_>) -> Self {
        let project_root = detect_project_root();
        let settings = Settings::load();
        theme::set_mode(settings.theme);
        theme::apply(&cc.egui_ctx);
        let nth_snapshot = nth_embed::read_project_snapshot(&project_root);
        let (nth_tx, nth_rx) = mpsc::channel();
        let (lint_tx, lint_rx) = mpsc::channel();
        let file_icons = FileIcons {
            folder: load_icon(
                &cc.egui_ctx,
                "material-folder",
                include_bytes!("../assets/material-icons/folder.png"),
            ),
            folder_open: load_icon(
                &cc.egui_ctx,
                "material-folder-open",
                include_bytes!("../assets/material-icons/folder_open.png"),
            ),
            file: load_icon(
                &cc.egui_ctx,
                "material-text-snippet",
                include_bytes!("../assets/material-icons/text_snippet.png"),
            ),
        };
        let mut app = Self {
            settings,
            sidebar_tab: SidebarTab::Files,
            bottom_tab: BottomTab::Terminal,
            files: Vec::new(),
            active_file: 0,
            show_settings: false,
            settings_section: SettingsSection::Nth,
            show_palette: false,
            palette_query: String::new(),
            show_nth_toast: true,
            pkg_query: String::new(),
            pkg_results: Vec::new(),
            pkg_search_busy: false,
            pkg_search_error: None,
            pkg_search_sent: String::new(),
            nth_tx,
            nth_rx,
            nth_snapshot,
            nth_busy: false,
            nth_operation: None,
            nth_error: None,
            nth_last_message: None,
            lint_tx,
            lint_rx,
            lint_busy: false,
            lint_error: None,
            lint_target: None,
            lint_diagnostics: Vec::new(),
            terminal_input: String::new(),
            terminal_output: String::from(
                "Command runner ready. Commands run in the project folder.\n",
            ),
            terminal_running: false,
            terminal_rx: None,
            terminal_child: None,
            search_query: String::new(),
            search_cached_query: String::new(),
            search_results: Vec::new(),
            open_folder_path: project_root.display().to_string(),
            status_message: None,
            project_root,
            file_icons,
        };
        if app.settings.nth.enable_auto_sync
            && app.nth_snapshot.has_package_json
            && !app.nth_snapshot.is_synced()
        {
            app.start_nth_sync("Auto sync");
        }
        app
    }

    pub fn toggle_theme(&mut self) {
        self.settings.theme = theme::mode().toggled();
        theme::set_mode(self.settings.theme);
        self.settings.save();
        self.status_message = Some((
            format!("Theme: {}", theme::current().name),
            false,
        ));
    }

    pub fn open_file(&mut self, path: &std::path::Path) {
        if let Some(index) = self
            .files
            .iter()
            .position(|file| file.path.as_deref() == Some(path))
        {
            self.active_file = index;
            return;
        }
        match std::fs::read_to_string(path) {
            Ok(text) => {
                let name = path
                    .file_name()
                    .map(|name| name.to_string_lossy().to_string())
                    .unwrap_or_else(|| path.display().to_string());
                self.files.push(OpenFile {
                    name,
                    text,
                    dirty: false,
                    path: Some(path.to_path_buf()),
                });
                self.active_file = self.files.len() - 1;
                self.status_message = Some((format!("Opened {}", path.display()), false));
            }
            Err(error) => {
                self.status_message =
                    Some((format!("Could not open {}: {error}", path.display()), true))
            }
        }
    }

    pub fn open_folder(&mut self, path: &Path) {
        if self.files.iter().any(|file| file.dirty) {
            self.status_message = Some((
                "Save or close edited tabs before changing folders".into(),
                true,
            ));
            return;
        }
        match std::fs::metadata(path) {
            Ok(meta) if meta.is_dir() => {
                self.project_root = path.to_path_buf();
                self.open_folder_path = path.display().to_string();
                self.files.clear();
                self.active_file = 0;
                self.search_cached_query.clear();
                self.search_results.clear();
                self.status_message = Some((format!("Opened folder {}", path.display()), false));
                self.clear_nth_project_state();
                self.refresh_nth_snapshot();
                if self.settings.nth.enable_auto_sync
                    && self.nth_snapshot.has_package_json
                    && !self.nth_snapshot.is_synced()
                {
                    self.start_nth_sync("Auto sync");
                }
            }
            Ok(_) => {
                self.status_message = Some((format!("{} is not a folder", path.display()), true))
            }
            Err(error) => {
                self.status_message = Some((
                    format!("Could not open folder {}: {error}", path.display()),
                    true,
                ))
            }
        }
    }

    pub fn save_active_file(&mut self) {
        let Some(file) = self.files.get_mut(self.active_file) else {
            return;
        };
        let Some(path) = file.path.clone() else {
            self.status_message = Some(("This file has no path yet".into(), true));
            return;
        };
        match std::fs::write(&path, &file.text) {
            Ok(()) => {
                file.dirty = false;
                self.status_message = Some((format!("Saved {}", path.display()), false));
                if path
                    .file_name()
                    .and_then(|name| name.to_str())
                    .is_some_and(|name| matches!(name, "package.json" | "package-lock.json"))
                {
                    self.refresh_nth_snapshot();
                    if self.settings.nth.enable_auto_sync
                        && self.nth_snapshot.has_package_json
                        && !self.nth_snapshot.is_synced()
                        && !self.nth_busy
                    {
                        self.start_nth_sync("Auto sync");
                    }
                }
                if self.settings.editor.lint_on_save && crate::lint::is_lintable(&path) {
                    self.start_eslint(Some(path.clone()));
                }
            }
            Err(error) => {
                self.status_message =
                    Some((format!("Could not save {}: {error}", path.display()), true))
            }
        }
    }

    pub fn run_terminal_command(&mut self) {
        let command = self.terminal_input.trim().to_string();
        if command.is_empty() || self.terminal_running {
            return;
        }
        self.terminal_input.clear();
        self.terminal_output.push_str(&format!("\n$ {command}\n"));
        let cwd = self.project_root.clone();
        let (tx, rx) = mpsc::channel();
        self.terminal_rx = Some(rx);
        self.terminal_running = true;
        std::thread::spawn(move || {
            #[cfg(windows)]
            let mut process = {
                let mut cmd = Command::new("cmd");
                cmd.arg("/C").arg(&command);
                cmd
            };
            #[cfg(not(windows))]
            let mut process = {
                let mut cmd = Command::new("sh");
                cmd.arg("-lc").arg(&command);
                cmd
            };
            process
                .current_dir(cwd)
                .stdout(Stdio::piped())
                .stderr(Stdio::piped())
                .stdin(Stdio::null());
            #[cfg(unix)]
            {
                use std::os::unix::process::CommandExt;
                process.process_group(0);
            }
            let mut child = match process.spawn() {
                Ok(child) => child,
                Err(error) => {
                    let _ = tx.send(TerminalEvent::Finished(format!(
                        "Could not run command: {error}"
                    )));
                    return;
                }
            };
            let stdout = child.stdout.take();
            let stderr = child.stderr.take();
            let child = Arc::new(Mutex::new(child));
            let _ = tx.send(TerminalEvent::Started(child.clone()));
            let mut readers = Vec::new();
            let streams: [Option<Box<dyn Read + Send>>; 2] = [
                stdout.map(|stream| Box::new(stream) as Box<dyn Read + Send>),
                stderr.map(|stream| Box::new(stream) as Box<dyn Read + Send>),
            ];
            for stream in streams.into_iter().flatten() {
                let output_tx = tx.clone();
                readers.push(std::thread::spawn(move || {
                    let mut stream = stream;
                    let mut buffer = [0u8; 4096];
                    loop {
                        match stream.read(&mut buffer) {
                            Ok(0) | Err(_) => break,
                            Ok(count) => {
                                let _ = output_tx.send(TerminalEvent::Output(
                                    String::from_utf8_lossy(&buffer[..count]).into_owned(),
                                ));
                            }
                        }
                    }
                }));
            }
            let status = loop {
                match child.lock().map(|mut child| child.try_wait()) {
                    Ok(Ok(Some(status))) => break Some(status),
                    Ok(Ok(None)) => std::thread::sleep(Duration::from_millis(80)),
                    Ok(Err(error)) => {
                        let _ = tx.send(TerminalEvent::Finished(format!(
                            "Could not read process status: {error}"
                        )));
                        return;
                    }
                    Err(_) => {
                        let _ = tx.send(TerminalEvent::Finished(
                            "Terminal process lock was poisoned".into(),
                        ));
                        return;
                    }
                }
            };
            for reader in readers {
                let _ = reader.join();
            }
            let summary = match status {
                Some(status) if status.success() => "Process exited successfully".to_string(),
                Some(status) => format!(
                    "Process exited with {}",
                    status
                        .code()
                        .map_or_else(|| "a termination signal".into(), |c| c.to_string())
                ),
                None => "Process stopped".to_string(),
            };
            let _ = tx.send(TerminalEvent::Finished(summary));
        });
    }

    pub fn stop_terminal_command(&mut self) {
        let Some(child) = self.terminal_child.as_ref() else {
            return;
        };
        let Ok(mut child) = child.lock() else {
            self.status_message = Some(("Could not stop the terminal process".into(), true));
            return;
        };
        let pid = child.id();
        #[cfg(windows)]
        let pid_text = pid.to_string();
        #[cfg(windows)]
        let tree_stop = Command::new("taskkill")
            .args(["/T", "/F", "/PID", pid_text.as_str()])
            .status();
        #[cfg(unix)]
        let process_group = format!("-{pid}");
        #[cfg(unix)]
        let tree_stop = Command::new("kill")
            .args(["-TERM", "--", process_group.as_str()])
            .status();
        if tree_stop.is_err() || !tree_stop.unwrap().success() {
            let _ = child.kill();
        }
        self.status_message = Some(("Stop requested for terminal process".into(), false));
    }

    pub fn poll_terminal(&mut self) {
        let Some(rx) = self.terminal_rx.as_ref() else {
            return;
        };
        while let Ok(event) = rx.try_recv() {
            match event {
                TerminalEvent::Started(child) => self.terminal_child = Some(child),
                TerminalEvent::Output(output) => self.terminal_output.push_str(&output),
                TerminalEvent::Finished(summary) => {
                    self.terminal_output.push_str(&format!("\n{summary}\n"));
                    self.terminal_running = false;
                    self.terminal_child = None;
                    self.terminal_rx = None;
                    break;
                }
            }
        }
    }
}

fn load_icon(ctx: &egui::Context, name: &str, bytes: &[u8]) -> egui::TextureHandle {
    let image = image::load_from_memory(bytes)
        .expect("bundled Material icon PNG must be readable")
        .into_rgba8();
    let size = [image.width() as usize, image.height() as usize];
    let color_image = egui::ColorImage::from_rgba_unmultiplied(size, image.as_raw());
    ctx.load_texture(name, color_image, egui::TextureOptions::LINEAR)
}

fn detect_project_root() -> PathBuf {
    let cwd = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
    if cwd.join("ide/Cargo.toml").is_file() {
        cwd.join("ide")
    } else if cwd.join("Cargo.toml").is_file() {
        cwd
    } else {
        cwd
    }
}

impl eframe::App for IdeApp {
    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        // Global shortcuts
        self.poll_terminal();
        self.poll_nth();
        self.poll_lint();
        if self.terminal_running || self.nth_busy || self.pkg_search_busy || self.lint_busy {
            ctx.request_repaint_after(Duration::from_millis(50));
        }
        let (palette, settings, sidebar, bottom, save, open_folder) = ctx.input(|i| {
            (
                i.modifiers.command && i.modifiers.shift && i.key_pressed(egui::Key::P),
                i.modifiers.command && i.key_pressed(egui::Key::Comma),
                i.modifiers.command && i.key_pressed(egui::Key::B),
                i.modifiers.command && i.key_pressed(egui::Key::J),
                i.modifiers.command && i.key_pressed(egui::Key::S),
                i.modifiers.command && i.key_pressed(egui::Key::O),
            )
        });
        if palette {
            self.show_palette = !self.show_palette;
        }
        if settings {
            self.show_settings = !self.show_settings;
        }
        if sidebar {
            self.settings.layout.sidebar_visible ^= true;
        }
        if bottom {
            self.settings.layout.bottom_panel_visible ^= true;
        }
        if save {
            self.save_active_file();
        }
        if open_folder {
            if let Some(path) = rfd::FileDialog::new()
                .set_directory(&self.project_root)
                .pick_folder()
            {
                self.open_folder(&path);
            }
        }
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        ui::status_bar::show(self, ui);
        ui::top_bar::show(self, ui);
        ui::activity_bar::show(self, ui);
        if self.settings.layout.sidebar_visible {
            ui::sidebar::show(self, ui);
        }
        if self.settings.layout.bottom_panel_visible {
            ui::bottom_panel::show(self, ui);
        }
        ui::editor::show(self, ui);

        let ctx = ui.ctx().clone();
        let ctx = &ctx;

        ui::nth_toast::show(self, ctx);
        ui::command_palette::show(self, ctx);
        ui::settings_window::show(self, ctx);
    }

    fn on_exit(&mut self) {
        self.stop_terminal_command();
        self.settings.save();
    }
}
