use crate::android_bridge::AndroidEvent;
use crate::lint::{LintDiagnostic, LintEvent};
use crate::nth_embed::{self, NthEvent, PackageHit, ProjectSnapshot};
use crate::settings::Settings;
use crate::theme;
use crate::ui;
use eframe::egui;
use std::collections::VecDeque;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::{
    mpsc::{self, Receiver, Sender},
    Arc, Mutex,
};
use std::time::{Duration, Instant};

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
    Processes,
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

/// Caret position in the active editor file (character index, 1-based line,
/// 0-based column).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EditorCursor {
    pub char_index: usize,
    pub line: usize,
    pub column: usize,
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
    pub terminal: crate::terminal::TerminalState,
    pub open_folder_path: String,
    pub status_message: Option<(String, bool)>,
    pub project_root: PathBuf,
    pub icons: crate::icons::IconCache,
    pub show_quick_open: bool,
    pub quick_open_query: String,
    pub quick_open_files: Vec<PathBuf>,
    pub templates: Vec<crate::templates::TemplateManifest>,
    pub wizard: crate::scaffold::NewProjectWizard,
    pub processes: crate::process::ProcessManager,
    pub run_configs: Vec<crate::templates::RunConfig>,
    pub run_config_index: usize,
    pub node: crate::node::NodeInfo,
    // Git panel and Release helper.
    pub git_available: bool,
    pub git_status: Option<crate::git::GitStatus>,
    pub git_status_error: Option<crate::git::GitError>,
    pub git_branches: crate::git::BranchList,
    pub git_diff: Option<crate::git::DiffText>,
    pub git_selected: Option<crate::git::DiffSelection>,
    pub git_history: Vec<crate::git::CommitInfo>,
    pub git_command_log: Vec<crate::git::CommandLog>,
    pub git_error_banner: Option<crate::git::GitError>,
    pub git_message: Option<String>,
    pub git_commit_message: String,
    pub git_branch_new: String,
    pub commit_confirm: Option<Vec<crate::git::RiskyFile>>,
    pub push_dialog: Option<crate::git_bridge::PushDialog>,
    pub push_preview_pending: bool,
    pub git_last_refresh: Instant,
    pub git_worker: crate::git::worker::GitWorker,
    pub release: crate::git::release_state::ReleaseState,
    // Android tools: Gradle, adb and logcat.
    pub android_tx: Sender<AndroidEvent>,
    pub android_rx: Receiver<AndroidEvent>,
    pub android_devices: Vec<crate::android::AndroidDevice>,
    pub android_device_error: Option<String>,
    pub android_selected_device: Option<String>,
    pub android_apk_path: String,
    pub android_component: String,
    pub android_message: Option<(String, bool)>,
    pub android_tool_busy: Option<String>,
    pub gradle_tool: Option<crate::android::GradleTool>,
    pub gradle_tasks: Vec<crate::android::GradleTask>,
    pub gradle_tasks_loading: bool,
    pub gradle_error: Option<String>,
    pub gradle_filter: String,
    pub logcat_stream: Option<crate::android::LogcatStream>,
    pub logcat_buffer: VecDeque<crate::android::LogcatLine>,
    pub logcat_level: crate::android::LogLevel,
    pub logcat_filter: String,
    pub logcat_paused: bool,
    pub logcat_device: Option<String>,
    pub editor_cursor: Option<EditorCursor>,
    /// package.json section used when adding a package from the Packages tab.
    pub pkg_save_type: nth::SaveType,
}

pub enum TerminalEvent {
    Started(Arc<Mutex<Child>>),
    Output(String),
    Finished(String),
}

impl IdeApp {
    pub fn new(cc: &eframe::CreationContext<'_>) -> Self {
        let project_root = detect_project_root();
        let node = crate::node::detect_node();
        crate::node::apply_node_version(&node);
        let templates = crate::templates::load_templates();
        let run_configs = crate::templates::load_run_configs(&project_root);
        let settings = Settings::load();
        theme::set_mode(settings.theme);
        theme::apply(&cc.egui_ctx);
        let nth_snapshot = nth_embed::read_project_snapshot(&project_root);
        let (nth_tx, nth_rx) = mpsc::channel();
        let (lint_tx, lint_rx) = mpsc::channel();
        let (android_tx, android_rx) = mpsc::channel();
        let terminal = crate::terminal::TerminalState::new(&project_root, &cc.egui_ctx);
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
            terminal,
            open_folder_path: project_root.display().to_string(),
            status_message: None,
            project_root,
            icons: crate::icons::IconCache::new(),
            show_quick_open: false,
            quick_open_query: String::new(),
            quick_open_files: Vec::new(),
            templates,
            wizard: crate::scaffold::NewProjectWizard::new(),
            processes: crate::process::ProcessManager::new(),
            run_configs,
            run_config_index: 0,
            node,
            git_available: false,
            git_status: None,
            git_status_error: None,
            git_branches: crate::git::BranchList::default(),
            git_diff: None,
            git_selected: None,
            git_history: Vec::new(),
            git_command_log: Vec::new(),
            git_error_banner: None,
            git_message: None,
            git_commit_message: String::new(),
            git_branch_new: String::new(),
            commit_confirm: None,
            push_dialog: None,
            push_preview_pending: false,
            git_last_refresh: Instant::now() - Duration::from_secs(60),
            git_worker: crate::git::worker::GitWorker::new(),
            release: crate::git::release_state::ReleaseState::new(),
            android_tx,
            android_rx,
            android_devices: Vec::new(),
            android_device_error: None,
            android_selected_device: None,
            android_apk_path: String::new(),
            android_component: String::new(),
            android_message: None,
            android_tool_busy: None,
            gradle_tool: None,
            gradle_tasks: Vec::new(),
            gradle_tasks_loading: false,
            gradle_error: None,
            gradle_filter: String::new(),
            logcat_stream: None,
            logcat_buffer: VecDeque::new(),
            logcat_level: crate::android::LogLevel::Verbose,
            logcat_filter: String::new(),
            logcat_paused: false,
            logcat_device: None,
            editor_cursor: None,
            pkg_save_type: nth::SaveType::Prod,
        };
        app.reset_git_state_for_root();
        app.reset_android_for_root();
        app.git_refresh();
        if app.settings.nth.enable_auto_sync
            && app.nth_snapshot.has_package_json
            && !app.nth_snapshot.is_synced()
        {
            app.start_nth_sync("Auto sync");
        }
        app
    }

    pub fn open_quick_open(&mut self) {
        self.quick_open_files = scan_project_files(&self.project_root);
        self.quick_open_query.clear();
        self.show_quick_open = true;
    }

    pub fn open_new_project(&mut self) {
        self.wizard.open(&self.templates);
    }

    pub fn refresh_run_configs(&mut self) {
        let configs = crate::templates::load_run_configs(&self.project_root);
        let changes = configs.len() != self.run_configs.len()
            || configs
                .iter()
                .zip(self.run_configs.iter())
                .any(|(a, b)| a.name != b.name || a.script != b.script || a.program != b.program);
        self.run_configs = configs;
        if self.run_configs.is_empty() {
            self.run_config_index = 0;
        } else if self.run_config_index >= self.run_configs.len() || changes {
            // Prefer the first non-build configuration (for example dev).
            self.run_config_index = self
                .run_configs
                .iter()
                .position(|config| !config.build)
                .unwrap_or(0);
        }
    }

    pub fn build_config_index(&self) -> Option<usize> {
        self.run_configs.iter().position(|config| config.build)
    }

    pub fn run_selected_config(&mut self) {
        let Some(config) = self.run_configs.get(self.run_config_index).cloned() else {
            self.status_message = Some(("No run configuration for this folder".into(), true));
            return;
        };
        self.spawn_run_config(&config);
    }

    pub fn run_build_config(&mut self) {
        let Some(index) = self.build_config_index() else {
            self.status_message = Some(("No build configuration for this folder".into(), true));
            return;
        };
        if let Some(config) = self.run_configs.get(index).cloned() {
            self.spawn_run_config(&config);
        }
    }

    fn spawn_run_config(&mut self, config: &crate::templates::RunConfig) {
        let cwd = self.project_root.clone();
        if let Some(script) = &config.script {
            if crate::templates::lookup_package_script(&cwd, script).is_none() {
                self.status_message =
                    Some((format!("package.json has no \"{script}\" script"), true));
                return;
            }
        }
        self.processes.spawn_run_config(config, &cwd);
        self.bottom_tab = BottomTab::Processes;
        self.settings.layout.bottom_panel_visible = true;
        self.status_message = Some((format!("Started {}", config.name), false));
    }

    pub fn selected_config_record(&self) -> Option<crate::process::ProcessRecord> {
        let name = self
            .run_configs
            .get(
                self.run_config_index
                    .min(self.run_configs.len().saturating_sub(1)),
            )
            .map(|config| config.name.clone())?;
        if let Some(record) = self
            .processes
            .selected
            .and_then(|id| self.processes.record(id))
            .filter(|record| record.name == name)
        {
            return Some(record.clone());
        }
        self.processes
            .records
            .iter()
            .rev()
            .find(|record| record.name == name)
            .cloned()
    }

    pub fn selected_config_running(&self) -> bool {
        self.selected_config_record()
            .map(|record| record.running)
            .unwrap_or(false)
    }

    pub fn selected_config_url(&self) -> Option<String> {
        self.selected_config_record().and_then(|record| record.url)
    }

    pub fn stop_selected_process(&mut self) {
        if let Some(record) = self.selected_config_record() {
            if record.running {
                self.processes.stop(record.id);
                self.status_message = Some((format!("Stop requested for {}", record.name), false));
                return;
            }
        }
        self.stop_processes();
    }

    pub fn stop_processes(&mut self) {
        self.processes.stop_all();
        self.status_message = Some(("Stop requested for running processes".into(), false));
    }

    pub fn open_process_url(&mut self) {
        let url = self
            .selected_config_url()
            .or_else(|| {
                self.processes
                    .selected
                    .and_then(|id| self.processes.record(id))
                    .and_then(|record| record.url.clone())
            })
            .or_else(|| {
                self.processes
                    .records
                    .iter()
                    .rev()
                    .find_map(|record| record.url.clone())
            });
        let Some(url) = url else {
            self.status_message = Some(("No local URL detected yet".into(), true));
            return;
        };
        match crate::process::open_in_browser(&url) {
            Ok(()) => self.status_message = Some((format!("Opened {url} in browser"), false)),
            Err(error) => self.status_message = Some((error, true)),
        }
    }

    pub fn poll_processes(&mut self) {
        self.processes.poll();
    }

    pub fn poll_wizard(&mut self) {
        let had_dir = self.wizard.created_dir.is_some();
        self.wizard.poll();
        if !had_dir {
            if let Some(dir) = self.wizard.created_dir.clone() {
                if dir != self.project_root {
                    self.open_folder(&dir);
                }
                self.status_message =
                    Some((format!("Created project at {}", dir.display()), false));
            }
        }
    }

    pub fn toggle_theme(&mut self) {
        self.settings.theme = theme::mode().toggled();
        theme::set_mode(self.settings.theme);
        self.settings.save();
        self.status_message = Some((format!("Theme: {}", theme::current().name), false));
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
                self.editor_cursor = None;
                self.search_cached_query.clear();
                self.search_results.clear();
                self.status_message = Some((format!("Opened folder {}", path.display()), false));
                self.clear_nth_project_state();
                self.refresh_nth_snapshot();
                self.refresh_run_configs();
                self.reset_git_state_for_root();
                self.reset_android_for_root();
                self.git_refresh();
                self.android_refresh_devices();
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
                    self.refresh_run_configs();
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

pub fn scan_project_files(root: &Path) -> Vec<PathBuf> {
    fn walk(dir: &Path, depth: usize, out: &mut Vec<PathBuf>) {
        if depth > 10 || out.len() >= 2000 {
            return;
        }
        let Ok(entries) = std::fs::read_dir(dir) else {
            return;
        };
        for entry in entries.flatten() {
            if out.len() >= 2000 {
                break;
            }
            let path = entry.path();
            let name = entry.file_name().to_string_lossy().to_string();
            if path.is_dir() {
                if matches!(
                    name.as_str(),
                    ".git"
                        | "node_modules"
                        | "target"
                        | ".next"
                        | ".cache"
                        | "dist"
                        | "build"
                        | ".nth-cache"
                ) {
                    continue;
                }
                walk(&path, depth + 1, out);
            } else {
                out.push(path);
            }
        }
    }
    let mut files = Vec::new();
    walk(root, 0, &mut files);
    files.sort();
    files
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
        self.poll_processes();
        self.poll_wizard();
        self.poll_git();
        self.poll_release();
        let android_repaint = self.poll_android();
        self.maybe_auto_refresh_git(true);
        if self.terminal_running
            || self.nth_busy
            || self.pkg_search_busy
            || self.lint_busy
            || self.processes.any_running()
            || self.wizard.creating
            || self.git_worker.is_busy()
            || self.release.busy.is_some()
            || self.push_preview_pending
            || self.gradle_tasks_loading
            || self.android_tool_busy.is_some()
            || android_repaint
        {
            ctx.request_repaint_after(Duration::from_millis(50));
        }
        let (palette, quick_open, settings, sidebar, bottom, save, open_folder) = ctx.input(|i| {
            (
                i.modifiers.command && i.modifiers.shift && i.key_pressed(egui::Key::P),
                i.modifiers.command && !i.modifiers.shift && i.key_pressed(egui::Key::P),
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
        if quick_open {
            if self.show_quick_open {
                self.show_quick_open = false;
            } else {
                self.open_quick_open();
            }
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
        ui::top_bar::show_node_banner(self, ui);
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
        ui::quick_open::show(self, ctx);
        ui::new_project::show(self, ctx);
        ui::settings_window::show(self, ctx);
        ui::git_panel::dialogs(self, ctx);
    }

    fn on_exit(&mut self) {
        if let Some(stream) = self.logcat_stream.take() {
            stream.stop();
        }
        self.terminal.kill_all();
        self.processes.stop_all();
        self.stop_terminal_command();
        self.settings.save();
    }
}
