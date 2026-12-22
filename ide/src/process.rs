//! Run and stop project processes (dev servers, builds, package scripts).
//!
//! Each process runs in its own process group so Stop can end the whole
//! tree. Output streams into a record for the Processes panel. When a
//! process prints a local URL (for example `http://localhost:3000`), the
//! URL is detected so the UI can open it in a browser.

use crate::templates::{CommandSpec, RunConfig};
use std::collections::HashMap;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::time::Duration;

#[derive(Clone, Debug)]
pub struct ProcessRecord {
    pub id: u64,
    pub name: String,
    pub command_line: String,
    pub cwd: PathBuf,
    pub output: String,
    pub url: Option<String>,
    pub running: bool,
    pub exit: Option<String>,
    /// True for a URL-producing run configuration (dev server).
    pub expects_url: bool,
}

pub enum ProcessEvent {
    Output {
        id: u64,
        text: String,
    },
    Exited {
        id: u64,
        summary: String,
    },
}

pub struct ProcessManager {
    pub records: Vec<ProcessRecord>,
    pub selected: Option<u64>,
    next_id: u64,
    children: HashMap<u64, Arc<Mutex<Child>>>,
    tx: Sender<ProcessEvent>,
    rx: Receiver<ProcessEvent>,
}

impl Default for ProcessManager {
    fn default() -> Self {
        Self::new()
    }
}

impl ProcessManager {
    pub fn new() -> Self {
        let (tx, rx) = mpsc::channel();
        Self {
            records: Vec::new(),
            selected: None,
            next_id: 1,
            children: HashMap::new(),
            tx,
            rx,
        }
    }

    pub fn any_running(&self) -> bool {
        self.records.iter().any(|record| record.running)
    }

    pub fn record(&self, id: u64) -> Option<&ProcessRecord> {
        self.records.iter().find(|record| record.id == id)
    }

    pub fn record_mut(&mut self, id: u64) -> Option<&mut ProcessRecord> {
        self.records.iter_mut().find(|record| record.id == id)
    }

    /// Start a direct program with arguments.
    pub fn spawn_command(
        &mut self,
        name: &str,
        spec: &CommandSpec,
        cwd: &Path,
        expects_url: bool,
    ) -> u64 {
        let mut command = Command::new(&spec.program);
        command.args(&spec.args);
        let display = format_command_line(&spec.program, &spec.args);
        self.spawn_with(name, command, display, cwd, None, expects_url)
    }

    /// Start a package script through the shell with `node_modules/.bin` on
    /// PATH. `nth` has no `run` command, so scripts run through the shell.
    pub fn spawn_script(
        &mut self,
        name: &str,
        script: &str,
        cwd: &Path,
        expects_url: bool,
    ) -> u64 {
        let bin_dir = cwd.join("node_modules").join(".bin");
        let path_var = std::env::var_os("PATH").unwrap_or_default();
        let mut paths: Vec<PathBuf> = vec![bin_dir];
        paths.extend(std::env::split_paths(&path_var));
        let path = std::env::join_paths(paths).unwrap_or(path_var);
        #[cfg(windows)]
        let mut command = {
            let mut command = Command::new("cmd");
            command.args(["/C", script]);
            command
        };
        #[cfg(not(windows))]
        let mut command = {
            let mut command = Command::new("sh");
            command.args(["-c", script]);
            command
        };
        command.env("PATH", &path);
        let display = script.to_string();
        self.spawn_with(name, command, display, cwd, Some(path), expects_url)
    }

    /// Start a run configuration: a package script or a direct program.
    pub fn spawn_run_config(&mut self, config: &RunConfig, cwd: &Path) -> u64 {
        if let Some(script) = &config.script {
            // Run the script body through the shell, the way `npm run` does.
            // `nth` has no `run` command, so the body is read from package.json.
            let body = crate::templates::lookup_package_script(cwd, script)
                .unwrap_or_else(|| script.clone());
            self.spawn_script(&config.name, &body, cwd, config.url)
        } else if let Some(program) = &config.program {
            let spec = CommandSpec {
                program: program.clone(),
                args: config.args.clone(),
            };
            self.spawn_command(&config.name, &spec, cwd, config.url)
        } else {
            let id = self.next_id;
            self.next_id += 1;
            self.records.push(ProcessRecord {
                id,
                name: config.name.clone(),
                command_line: String::new(),
                cwd: cwd.to_path_buf(),
                output: "This run configuration has no script or program.\n".to_string(),
                url: None,
                running: false,
                exit: Some("Nothing to run".to_string()),
                expects_url: config.url,
            });
            self.selected = Some(id);
            id
        }
    }

    fn spawn_with(
        &mut self,
        name: &str,
        mut command: Command,
        display: String,
        cwd: &Path,
        path_override: Option<std::ffi::OsString>,
        expects_url: bool,
    ) -> u64 {
        let id = self.next_id;
        self.next_id += 1;
        let _ = path_override;
        command
            .current_dir(cwd)
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .stdin(Stdio::null());
        #[cfg(unix)]
        {
            use std::os::unix::process::CommandExt;
            command.process_group(0);
        }
        let mut record = ProcessRecord {
            id,
            name: name.to_string(),
            command_line: display,
            cwd: cwd.to_path_buf(),
            output: String::new(),
            url: None,
            running: false,
            exit: None,
            expects_url,
        };
        match command.spawn() {
            Ok(mut child) => {
                record.running = true;
                let stdout = child.stdout.take();
                let stderr = child.stderr.take();
                let child = Arc::new(Mutex::new(child));
                self.children.insert(id, child.clone());
                self.records.push(record);
                self.selected = Some(id);
                let tx = self.tx.clone();
                let streams: [Option<Box<dyn Read + Send>>; 2] = [
                    stdout.map(|stream| Box::new(stream) as Box<dyn Read + Send>),
                    stderr.map(|stream| Box::new(stream) as Box<dyn Read + Send>),
                ];
                let mut readers = Vec::new();
                for stream in streams.into_iter().flatten() {
                    let tx = tx.clone();
                    readers.push(std::thread::spawn(move || {
                        let mut stream = stream;
                        let mut buffer = [0u8; 4096];
                        loop {
                            match stream.read(&mut buffer) {
                                Ok(0) | Err(_) => break,
                                Ok(count) => {
                                    let text =
                                        String::from_utf8_lossy(&buffer[..count]).into_owned();
                                    let _ = tx.send(ProcessEvent::Output { id, text });
                                }
                            }
                        }
                    }));
                }
                std::thread::spawn(move || {
                    let status = loop {
                        match child.lock() {
                            Ok(mut child) => match child.try_wait() {
                                Ok(Some(status)) => break Some(status),
                                Ok(None) => std::thread::sleep(Duration::from_millis(80)),
                                Err(_) => break None,
                            },
                            Err(_) => break None,
                        }
                    };
                    for reader in readers {
                        let _ = reader.join();
                    }
                    let summary = match status {
                        Some(status) if status.success() => "Exited with code 0".to_string(),
                        Some(status) => format!(
                            "Exited with code {}",
                            status
                                .code()
                                .map_or_else(|| "signal".to_string(), |code| code.to_string())
                        ),
                        None => "Stopped".to_string(),
                    };
                    let _ = tx.send(ProcessEvent::Exited { id, summary });
                });
            }
            Err(error) => {
                let message = format!("Could not start: {error}");
                record.output.push_str(&message);
                record.output.push('\n');
                record.exit = Some(message);
                self.records.push(record);
                self.selected = Some(id);
            }
        }
        id
    }

    /// Ask a running process tree to stop. Unix gets SIGTERM first, then
    /// SIGKILL after a short delay. Windows uses `taskkill /T /F`.
    pub fn stop(&mut self, id: u64) {
        let Some(child) = self.children.get(&id).cloned() else {
            return;
        };
        let pid = match child.lock() {
            Ok(child) => child.id(),
            Err(_) => return,
        };
        kill_tree(pid);
    }

    pub fn stop_all(&mut self) {
        let ids: Vec<u64> = self.children.keys().copied().collect();
        for id in ids {
            self.stop(id);
        }
    }

    /// Drain process events. Returns true while any process still runs so the
    /// UI keeps repainting.
    pub fn poll(&mut self) -> bool {
        while let Ok(event) = self.rx.try_recv() {
            match event {
                ProcessEvent::Output { id, text } => {
                    if let Some(record) = self.record_mut(id) {
                        record.output.push_str(&text);
                        if record.url.is_none() {
                            if let Some(url) = detect_url(&record.output) {
                                record.url = Some(url);
                            }
                        }
                        // Keep memory bounded for long-running servers.
                        const LIMIT: usize = 400_000;
                        if record.output.len() > LIMIT {
                            let mut cut = record.output.len() - LIMIT;
                            while cut < record.output.len()
                                && !record.output.is_char_boundary(cut)
                            {
                                cut += 1;
                            }
                            record.output.drain(..cut);
                        }
                    }
                }
                ProcessEvent::Exited { id, summary } => {
                    self.children.remove(&id);
                    if let Some(record) = self.record_mut(id) {
                        record.running = false;
                        if !record.output.is_empty() && !record.output.ends_with('\n') {
                            record.output.push('\n');
                        }
                        record.output.push_str(&summary);
                        record.output.push('\n');
                        record.exit = Some(summary);
                    }
                }
            }
        }
        self.any_running()
    }
}

impl Drop for ProcessManager {
    fn drop(&mut self) {
        self.stop_all();
    }
}

fn kill_tree(pid: u32) {
    #[cfg(windows)]
    {
        let _ = Command::new("taskkill")
            .args(["/T", "/F", "/PID", &pid.to_string()])
            .status();
    }
    #[cfg(unix)]
    {
        let group = format!("-{pid}");
        let term = Command::new("kill")
            .args(["-TERM", "--", group.as_str()])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
        let term_ok = term.map(|status| status.success()).unwrap_or(false);
        if !term_ok {
            let single = Command::new("kill")
                .args(["-TERM", &pid.to_string()])
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status();
            if !single.map(|status| status.success()).unwrap_or(false) {
                return;
            }
        }
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(1500));
            if Command::new("kill")
                .args(["-0", "--", &group])
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status()
                .map(|status| status.success())
                .unwrap_or(false)
            {
                let _ = Command::new("kill")
                    .args(["-KILL", "--", &group])
                    .stdout(Stdio::null())
                    .stderr(Stdio::null())
                    .status();
            }
        });
    }
}

fn format_command_line(program: &str, args: &[String]) -> String {
    let mut parts = vec![quote_arg(program)];
    parts.extend(args.iter().map(|arg| quote_arg(arg)));
    parts.join(" ")
}

fn quote_arg(arg: &str) -> String {
    if arg.is_empty() || arg.contains(char::is_whitespace) {
        format!("\"{}\"", arg.replace('"', "\\\""))
    } else {
        arg.to_string()
    }
}

/// Remove ANSI escape sequences so URL detection does not miss URLs that a
/// tool colored or wrapped in control codes.
pub fn strip_ansi(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == 0x1b && index + 1 < bytes.len() {
            match bytes[index + 1] {
                b'[' => {
                    index += 2;
                    while index < bytes.len() {
                        let byte = bytes[index];
                        index += 1;
                        if (0x40..=0x7e).contains(&byte) {
                            break;
                        }
                    }
                    continue;
                }
                b']' => {
                    index += 2;
                    while index < bytes.len() {
                        if bytes[index] == 0x07 {
                            index += 1;
                            break;
                        }
                        if bytes[index] == 0x1b && index + 1 < bytes.len() && bytes[index + 1] == b'\\' {
                            index += 2;
                            break;
                        }
                        index += 1;
                    }
                    continue;
                }
                _ => {
                    index += 2;
                    continue;
                }
            }
        }
        out.push(bytes[index]);
        index += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Find the first local URL printed in process output.
pub fn detect_url(text: &str) -> Option<String> {
    let clean = strip_ansi(text);
    for line in clean.lines() {
        let mut rest = line;
        while let Some(pos) = rest.find("http://").or_else(|| rest.find("https://")) {
            let candidate = &rest[pos..];
            let end = candidate
                .find(|c: char| {
                    c.is_whitespace()
                        || matches!(c, ')' | ']' | '>' | '"' | '\'' | ',' | ';')
                })
                .unwrap_or(candidate.len());
            let url = candidate[..end].trim_end_matches('.');
            if url.contains("localhost")
                || url.contains("127.0.0.1")
                || url.contains("0.0.0.0")
                || url.contains("[::1]")
                || url.contains("[::]")
            {
                let url = url
                    .replace("0.0.0.0", "localhost")
                    .replace("[::]", "localhost")
                    .replace("[::1]", "localhost");
                return Some(url);
            }
            let advance = pos + "http://".len();
            if advance >= rest.len() {
                break;
            }
            rest = &rest[advance..];
        }
    }
    None
}

/// Open a URL in the default browser.
pub fn open_in_browser(url: &str) -> Result<(), String> {
    #[cfg(target_os = "windows")]
    let result = Command::new("cmd").args(["/C", "start", "", url]).spawn();
    #[cfg(target_os = "macos")]
    let result = Command::new("open").arg(url).spawn();
    #[cfg(all(unix, not(target_os = "macos")))]
    let result = Command::new("xdg-open").arg(url).spawn();
    result
        .map(|_| ())
        .map_err(|error| format!("Could not open browser: {error}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_local_urls_and_strips_ansi() {
        let text = "\x1b[32m▲ Next.js\x1b[0m\n  - Local:        http://localhost:3000\n";
        assert_eq!(detect_url(text).as_deref(), Some("http://localhost:3000"));
        let wrapped = "  ➜  Local:   \x1b[1mhttp://127.0.0.1:5173/\x1b[0m";
        assert_eq!(
            detect_url(wrapped).as_deref(),
            Some("http://127.0.0.1:5173/")
        );
        assert_eq!(
            detect_url("ready at http://0.0.0.0:8080).").as_deref(),
            Some("http://localhost:8080")
        );
        assert_eq!(detect_url("https://example.com/docs"), None);
        assert_eq!(detect_url("no url here"), None);
    }

    #[test]
    fn strip_ansi_removes_csi_and_osc() {
        assert_eq!(strip_ansi("a\x1b[31mb\x1b[0mc"), "abc");
        assert_eq!(strip_ansi("x\x1b]0;title\x07y"), "xy");
    }

    #[test]
    fn script_missing_returns_failed_record() {
        let mut manager = ProcessManager::new();
        let dir = std::env::temp_dir();
        let id = manager.spawn_script("missing", "definitely-not-a-real-script-xyz", &dir, false);
        // Wait for the shell to exit.
        for _ in 0..100 {
            manager.poll();
            if !manager.record(id).unwrap().running {
                break;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        let record = manager.record(id).unwrap();
        assert!(!record.running);
        assert!(record.exit.is_some());
        assert!(record.output.contains("Exited with code"));
    }

    #[cfg(unix)]
    #[test]
    fn spawns_and_stops_process_group() {
        let mut manager = ProcessManager::new();
        let dir = std::env::temp_dir();
        let spec = CommandSpec {
            program: "sh".to_string(),
            args: vec![
                "-c".to_string(),
                "echo 'Local: http://localhost:4123'; sleep 30".to_string(),
            ],
        };
        let id = manager.spawn_command("server", &spec, &dir, true);
        let mut url = None;
        for _ in 0..100 {
            manager.poll();
            if let Some(record) = manager.record(id) {
                if record.url.is_some() {
                    url = record.url.clone();
                    break;
                }
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        assert_eq!(url.as_deref(), Some("http://localhost:4123"));
        assert!(manager.record(id).unwrap().running);
        manager.stop(id);
        let mut stopped = false;
        for _ in 0..150 {
            manager.poll();
            if !manager.record(id).unwrap().running {
                stopped = true;
                break;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        assert!(stopped, "process should stop after stop()");
    }
}
