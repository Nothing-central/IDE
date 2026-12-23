//! Thin wrappers around Gradle, adb and logcat.
//!
//! The tools are optional. Every wrapper reports a clear "not found" state
//! instead of failing. Parsers are pure functions tested with captured tool
//! output; process helpers use timeouts and streamed output.

use crate::git::run_program;
use crate::node::find_program;
use std::collections::VecDeque;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver};
use std::sync::{Arc, Mutex};
use std::time::Duration;

pub const ADB_MISSING_MESSAGE: &str =
    "adb not found. Install Android platform-tools and add it to PATH.";
pub const GRADLE_MISSING_MESSAGE: &str =
    "No Gradle wrapper (gradlew) and no gradle on PATH. Open a Gradle project or install Gradle.";
pub const LOGCAT_LIMIT: usize = 2000;

// ---------------------------------------------------------------- Gradle

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GradleTool {
    pub program: PathBuf,
    pub wrapper: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GradleTask {
    pub name: String,
    pub group: String,
    pub description: String,
}

/// True when the folder looks like a Gradle project.
pub fn gradle_project_detected(root: &Path) -> bool {
    root.join("gradlew").is_file()
        || root.join("gradlew.bat").is_file()
        || root.join("build.gradle").is_file()
        || root.join("build.gradle.kts").is_file()
        || root.join("settings.gradle").is_file()
        || root.join("settings.gradle.kts").is_file()
}

/// Find `gradlew` in the project first, then `gradle` on PATH.
pub fn detect_gradle(root: &Path) -> Option<GradleTool> {
    #[cfg(windows)]
    let wrapper_names = ["gradlew.bat", "gradlew"];
    #[cfg(not(windows))]
    let wrapper_names = ["gradlew"];
    for name in wrapper_names {
        let candidate = root.join(name);
        if candidate.is_file() {
            return Some(GradleTool {
                program: candidate,
                wrapper: true,
            });
        }
    }
    find_program("gradle").map(|program| GradleTool {
        program,
        wrapper: false,
    })
}

/// Parse `gradle tasks --all` output into task rows.
pub fn parse_gradle_tasks(text: &str) -> Vec<GradleTask> {
    let lines: Vec<&str> = text.lines().collect();
    let mut tasks = Vec::new();
    let mut group = String::new();
    let mut seen = std::collections::BTreeSet::new();
    for (index, raw) in lines.iter().enumerate() {
        let line = raw.trim_end();
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let next_is_rule = lines
            .get(index + 1)
            .map(|next| {
                let next = next.trim();
                !next.is_empty() && next.chars().all(|c| c == '-' || c == '=')
            })
            .unwrap_or(false);
        if next_is_rule && !trimmed.starts_with('-') && !trimmed.contains(" - ") {
            group = trimmed.to_string();
            continue;
        }
        if trimmed.starts_with('>')
            || trimmed.starts_with('-')
            || trimmed.starts_with('=')
            || trimmed.starts_with("BUILD ")
            || trimmed.starts_with("To see ")
            || trimmed.starts_with("Deprecated")
            || trimmed.starts_with("See ")
            || trimmed.starts_with("Starting ")
            || trimmed.starts_with("* ")
        {
            continue;
        }
        let Some((name, description)) = trimmed.split_once(" - ") else {
            continue;
        };
        let name = name.trim();
        if name.is_empty() || name.contains(char::is_whitespace) {
            continue;
        }
        if !seen.insert(name.to_string()) {
            continue;
        }
        tasks.push(GradleTask {
            name: name.to_string(),
            group: group.clone(),
            description: description.trim().to_string(),
        });
    }
    tasks
}

/// Command line to run one Gradle task (handles the Windows `.bat` wrapper).
pub fn gradle_task_command(tool: &GradleTool, task: &str) -> (PathBuf, Vec<String>) {
    #[cfg(windows)]
    if tool.wrapper {
        return (
            PathBuf::from("cmd.exe"),
            vec![
                "/C".to_string(),
                tool.program.display().to_string(),
                task.to_string(),
            ],
        );
    }
    (tool.program.clone(), vec![task.to_string()])
}

/// Run `gradlew tasks --all` (or `gradle tasks --all`).
pub fn list_gradle_tasks(tool: &GradleTool, root: &Path) -> Result<Vec<GradleTask>, String> {
    let program = if tool.wrapper {
        tool.program.clone()
    } else {
        tool.program.clone()
    };
    let args = vec!["tasks".to_string(), "--all".to_string()];
    #[cfg(windows)]
    let (program, args) = if tool.wrapper {
        (
            PathBuf::from("cmd"),
            vec![
                "/C".to_string(),
                tool.program.display().to_string(),
                "tasks".to_string(),
                "--all".to_string(),
            ],
        )
    } else {
        (program, args)
    };
    let output = run_program(&program, &args, root, Duration::from_secs(180))
        .map_err(|error| error.to_string())?;
    let combined = output.combined();
    if !output.success {
        return Err(format!("gradle tasks failed: {combined}"));
    }
    Ok(parse_gradle_tasks(&combined))
}

// ---------------------------------------------------------------- adb

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AndroidDevice {
    pub serial: String,
    pub state: String,
    pub model: Option<String>,
    pub product: Option<String>,
}

impl AndroidDevice {
    pub fn is_online(&self) -> bool {
        self.state == "device"
    }

    pub fn display_name(&self) -> String {
        match &self.model {
            Some(model) => format!("{} · {}", self.serial, model),
            None => self.serial.clone(),
        }
    }
}

/// Locate `adb`: `ANDROID_HOME`/`ANDROID_SDK_ROOT` platform-tools first, then PATH.
pub fn detect_adb() -> Option<PathBuf> {
    let exe = if cfg!(windows) { "adb.exe" } else { "adb" };
    for var in ["ANDROID_HOME", "ANDROID_SDK_ROOT"] {
        if let Some(home) = std::env::var_os(var) {
            let candidate = PathBuf::from(home).join("platform-tools").join(exe);
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }
    find_program("adb")
}

/// Parse `adb devices -l`.
pub fn parse_adb_devices(text: &str) -> Vec<AndroidDevice> {
    let mut devices = Vec::new();
    for raw in text.lines() {
        let line = raw.trim();
        if line.is_empty()
            || line.starts_with("List of devices")
            || line.starts_with('*')
            || line.starts_with("adb server")
        {
            continue;
        }
        let mut parts = line.split_whitespace();
        let Some(serial) = parts.next() else {
            continue;
        };
        let Some(state) = parts.next() else {
            continue;
        };
        let mut model = None;
        let mut product = None;
        for token in parts {
            if let Some(value) = token.strip_prefix("model:") {
                model = Some(value.replace('_', " "));
            } else if let Some(value) = token.strip_prefix("product:") {
                product = Some(value.to_string());
            }
        }
        devices.push(AndroidDevice {
            serial: serial.to_string(),
            state: state.to_string(),
            model,
            product,
        });
    }
    devices
}

pub fn list_adb_devices(adb: &Path) -> Result<Vec<AndroidDevice>, String> {
    let args = vec!["devices".to_string(), "-l".to_string()];
    let output = run_program(adb, &args, Path::new("."), Duration::from_secs(20))
        .map_err(|error| format!("adb devices failed: {error}"))?;
    if !output.success {
        return Err(format!("adb devices failed: {}", output.combined()));
    }
    Ok(parse_adb_devices(&output.stdout))
}

/// Install an APK on one device (`adb -s <serial> install -r <apk>`).
pub fn install_apk(adb: &Path, serial: &str, apk: &Path) -> Result<String, String> {
    if !apk.is_file() {
        return Err(format!("APK not found: {}", apk.display()));
    }
    let args = vec![
        "-s".to_string(),
        serial.to_string(),
        "install".to_string(),
        "-r".to_string(),
        apk.display().to_string(),
    ];
    let output = run_program(adb, &args, Path::new("."), Duration::from_secs(180))
        .map_err(|error| format!("adb install failed: {error}"))?;
    let combined = output.combined();
    if output.success && !combined.to_lowercase().contains("failure") {
        Ok(combined.trim().to_string())
    } else {
        Err(format!("adb install failed: {combined}"))
    }
}

/// Start an activity (`adb -s <serial> shell am start -n <component>`).
pub fn launch_activity(adb: &Path, serial: &str, component: &str) -> Result<String, String> {
    let component = component.trim();
    if component.is_empty() {
        return Err("Enter an activity such as com.example.app/.MainActivity".into());
    }
    let args = vec![
        "-s".to_string(),
        serial.to_string(),
        "shell".to_string(),
        "am".to_string(),
        "start".to_string(),
        "-n".to_string(),
        component.to_string(),
    ];
    let output = run_program(adb, &args, Path::new("."), Duration::from_secs(30))
        .map_err(|error| format!("adb shell am start failed: {error}"))?;
    let combined = output.combined();
    if output.success && !combined.contains("Error") && !combined.contains("Exception") {
        Ok(combined.trim().to_string())
    } else {
        Err(format!("Could not launch {component}: {combined}"))
    }
}

// ---------------------------------------------------------------- logcat

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum LogLevel {
    Verbose,
    Debug,
    Info,
    Warn,
    Error,
    Fatal,
    Unknown,
}

impl LogLevel {
    pub fn char(self) -> char {
        match self {
            LogLevel::Verbose => 'V',
            LogLevel::Debug => 'D',
            LogLevel::Info => 'I',
            LogLevel::Warn => 'W',
            LogLevel::Error => 'E',
            LogLevel::Fatal => 'F',
            LogLevel::Unknown => '?',
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            LogLevel::Verbose => "Verbose",
            LogLevel::Debug => "Debug",
            LogLevel::Info => "Info",
            LogLevel::Warn => "Warn",
            LogLevel::Error => "Error",
            LogLevel::Fatal => "Fatal",
            LogLevel::Unknown => "Other",
        }
    }

    pub fn from_char(ch: char) -> Option<Self> {
        match ch {
            'V' => Some(LogLevel::Verbose),
            'D' => Some(LogLevel::Debug),
            'I' => Some(LogLevel::Info),
            'W' => Some(LogLevel::Warn),
            'E' => Some(LogLevel::Error),
            'F' => Some(LogLevel::Fatal),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LogcatLine {
    pub raw: String,
    pub time: Option<String>,
    pub pid: Option<String>,
    pub level: LogLevel,
    pub tag: String,
    pub message: String,
}

/// Parse one `adb logcat -v threadtime` line. Unrecognized lines are kept
/// verbatim as `LogLevel::Unknown`.
pub fn parse_logcat_line(line: &str) -> LogcatLine {
    let raw = line.trim_end_matches(['\r', '\n']).to_string();
    let fallback = LogcatLine {
        raw: raw.clone(),
        time: None,
        pid: None,
        level: LogLevel::Unknown,
        tag: String::new(),
        message: raw.clone(),
    };
    // Format: `MM-DD HH:MM:SS.mmm  PID  TID LEVEL TAG: message`
    // Consume five whitespace-separated tokens, then keep the remainder
    // verbatim (the spacing between columns varies between adb versions).
    fn next_token(text: &str) -> Option<(&str, &str)> {
        let trimmed = text.trim_start();
        if trimmed.is_empty() {
            return None;
        }
        match trimmed.find(char::is_whitespace) {
            Some(end) => Some((&trimmed[..end], &trimmed[end..])),
            None => Some((trimmed, "")),
        }
    }
    let Some((date, rest)) = next_token(&raw) else {
        return fallback;
    };
    let Some((time, rest)) = next_token(rest) else {
        return fallback;
    };
    let date_ok = date.len() == 5
        && date.as_bytes().get(2) == Some(&b'-')
        && date[..2].chars().all(|c| c.is_ascii_digit())
        && date[3..].chars().all(|c| c.is_ascii_digit())
        && time.contains(':');
    if !date_ok {
        return fallback;
    }
    let Some((pid, rest)) = next_token(rest) else {
        return fallback;
    };
    let Some((_tid, rest)) = next_token(rest) else {
        return fallback;
    };
    let Some((level_token, rest)) = next_token(rest) else {
        return fallback;
    };
    let mut level_chars = level_token.chars();
    let Some(level) = level_chars.next().and_then(LogLevel::from_char) else {
        return fallback;
    };
    if level_chars.next().is_some() {
        return fallback;
    }
    // Everything after the level token: `TAG: message` or `TAG   : message`.
    let rest = rest.trim_start();
    let (tag, message) = match rest.split_once(':') {
        Some((tag, message)) if !tag.trim().contains(' ') => {
            (tag.trim().to_string(), message.trim_start().to_string())
        }
        _ => {
            let (tag, message) = rest.split_once(' ').unwrap_or((rest, ""));
            (tag.trim().to_string(), message.trim_start().to_string())
        }
    };
    let time = time.to_string();
    let pid = pid.to_string();
    LogcatLine {
        raw,
        time: Some(time),
        pid: Some(pid),
        level,
        tag,
        message,
    }
}

/// Filter lines: keep levels at or above `min_level` (Unknown passes when the
/// filter is Verbose) and matching `text` (case-insensitive, empty = all).
pub fn filter_logcat_lines<'a, I>(lines: I, min_level: LogLevel, text: &str) -> Vec<&'a LogcatLine>
where
    I: IntoIterator<Item = &'a LogcatLine>,
{
    let needle = text.trim().to_lowercase();
    lines
        .into_iter()
        .filter(|line| {
            let level_ok = match line.level {
                LogLevel::Unknown => min_level == LogLevel::Verbose,
                level => level >= min_level,
            };
            if !level_ok {
                return false;
            }
            if needle.is_empty() {
                return true;
            }
            line.tag.to_lowercase().contains(&needle)
                || line.message.to_lowercase().contains(&needle)
                || line.raw.to_lowercase().contains(&needle)
        })
        .collect()
}

/// Append lines to a bounded buffer, dropping the oldest lines past the limit.
pub fn push_bounded(
    buffer: &mut VecDeque<LogcatLine>,
    lines: impl IntoIterator<Item = LogcatLine>,
) {
    for line in lines {
        buffer.push_back(line);
    }
    while buffer.len() > LOGCAT_LIMIT {
        buffer.pop_front();
    }
}

/// A running `adb logcat -v threadtime` process.
pub struct LogcatStream {
    child: Arc<Mutex<Child>>,
    rx: Receiver<String>,
    alive: Arc<AtomicBool>,
}

impl LogcatStream {
    pub fn start(adb: &Path, serial: &str) -> Result<Self, String> {
        let mut command = Command::new(adb);
        command
            .args(["-s", serial, "logcat", "-v", "threadtime"])
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        #[cfg(unix)]
        {
            use std::os::unix::process::CommandExt;
            command.process_group(0);
        }
        let mut child = command
            .spawn()
            .map_err(|error| format!("Could not start adb logcat: {error}"))?;
        let stdout = child.stdout.take();
        let stderr = child.stderr.take();
        let (tx, rx) = mpsc::channel::<String>();
        for stream in [
            stdout.map(|s| Box::new(s) as Box<dyn Read + Send>),
            stderr.map(|s| Box::new(s) as Box<dyn Read + Send>),
        ]
        .into_iter()
        .flatten()
        {
            let tx = tx.clone();
            std::thread::spawn(move || {
                let mut stream = stream;
                let mut pending = Vec::new();
                let mut buffer = [0u8; 4096];
                loop {
                    match stream.read(&mut buffer) {
                        Ok(0) | Err(_) => break,
                        Ok(count) => {
                            pending.extend_from_slice(&buffer[..count]);
                            while let Some(pos) = pending.iter().position(|&b| b == b'\n') {
                                let line: Vec<u8> = pending.drain(..=pos).collect();
                                let text = String::from_utf8_lossy(&line)
                                    .trim_end_matches(['\r', '\n'])
                                    .to_string();
                                if tx.send(text).is_err() {
                                    return;
                                }
                            }
                        }
                    }
                }
                if !pending.is_empty() {
                    let _ = tx.send(
                        String::from_utf8_lossy(&pending)
                            .trim_end_matches(['\r', '\n'])
                            .to_string(),
                    );
                }
            });
        }
        drop(tx);
        let child = Arc::new(Mutex::new(child));
        let alive = Arc::new(AtomicBool::new(true));
        {
            let child = child.clone();
            let alive = alive.clone();
            std::thread::spawn(move || loop {
                match child.lock() {
                    Ok(mut child) => match child.try_wait() {
                        Ok(Some(_)) | Err(_) => break,
                        Ok(None) => std::thread::sleep(Duration::from_millis(150)),
                    },
                    Err(_) => break,
                }
            });
        }
        Ok(LogcatStream { child, rx, alive })
    }

    /// Non-blocking read of up to `max` lines.
    pub fn try_lines(&self, max: usize) -> Vec<String> {
        let mut lines = Vec::new();
        while lines.len() < max {
            match self.rx.try_recv() {
                Ok(line) => lines.push(line),
                Err(mpsc::TryRecvError::Empty) => break,
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.alive.store(false, Ordering::SeqCst);
                    break;
                }
            }
        }
        lines
    }

    pub fn is_alive(&self) -> bool {
        self.alive.load(Ordering::SeqCst)
    }

    pub fn stop(&self) {
        self.alive.store(false, Ordering::SeqCst);
        if let Ok(mut child) = self.child.lock() {
            #[cfg(unix)]
            {
                let pid = child.id();
                let _ = Command::new("kill")
                    .args(["-TERM", "--", &format!("-{pid}")])
                    .status();
            }
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

impl Drop for LogcatStream {
    fn drop(&mut self) {
        self.stop();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const GRADLE_FIXTURE: &str = r#"> Task :tasks

------------------------------------------------------------
Tasks runnable from root project 'My App'
------------------------------------------------------------

Android tasks
-------------
androidDependencies - Displays the Android dependencies of the project.
signingReport - Displays the signing info for the project.

Build tasks
-----------
assemble - Assembles the outputs of this project.
assembleDebug - Assembles all Debug builds.
buildEnvironment - Displays all buildscript dependencies declared in root project 'My App'.

Build setup tasks
-----------------
init - Initializes a new Gradle build.
wrapper - Generates Gradle wrapper files.

Verification tasks
------------------
check - Runs all checks.
connectedAndroidTest - Installs and runs instrumentation tests for all flavors on connected devices.

Other tasks
-----------
app:assembleDebug - Assembles the Debug build of the app module.

Rules
-----
Pattern: clean<TaskName>: Cleans the output files of a task.
BUILD SUCCESSFUL in 2s
3 actionable tasks: 1 executed, 2 up-to-date
"#;

    #[test]
    fn parses_gradle_task_groups_and_skips_noise() {
        let tasks = parse_gradle_tasks(GRADLE_FIXTURE);
        assert_eq!(tasks.len(), 10);
        let by_name = |name: &str| tasks.iter().find(|task| task.name == name).unwrap();
        assert_eq!(by_name("assembleDebug").group, "Build tasks");
        assert_eq!(
            by_name("assembleDebug").description,
            "Assembles all Debug builds."
        );
        assert_eq!(by_name("androidDependencies").group, "Android tasks");
        assert_eq!(by_name("app:assembleDebug").group, "Other tasks");
        assert_eq!(by_name("connectedAndroidTest").group, "Verification tasks");
        assert!(tasks.iter().all(|task| task.name != "Pattern:"));
        // Duplicate names are only listed once.
        let duplicate = "Help tasks\n----------\nhelp - Help\nhelp - Help again\n";
        assert_eq!(parse_gradle_tasks(duplicate).len(), 1);
    }

    const ADB_FIXTURE: &str = "* daemon not running; starting now at tcp:5037\n\
* daemon started successfully\n\
List of devices attached\n\
emulator-5554          device product:sdk_gphone64_x86_64 model:sdk_gphone64_x86_64 device:emu64xa transport_id:1\n\
R58M123ABC             unauthorized usb:1-1 transport_id:2\n\
192.168.1.5:5555       offline transport_id:3\n\
\n";

    #[test]
    fn parses_adb_devices() {
        let devices = parse_adb_devices(ADB_FIXTURE);
        assert_eq!(devices.len(), 3);
        assert_eq!(devices[0].serial, "emulator-5554");
        assert_eq!(devices[0].state, "device");
        assert_eq!(devices[0].model.as_deref(), Some("sdk gphone64 x86 64"));
        assert!(devices[0].is_online());
        assert_eq!(devices[1].serial, "R58M123ABC");
        assert_eq!(devices[1].state, "unauthorized");
        assert!(!devices[1].is_online());
        assert_eq!(devices[2].serial, "192.168.1.5:5555");
        assert_eq!(devices[2].state, "offline");
        assert!(parse_adb_devices("List of devices attached\n\n").is_empty());
    }

    const LOGCAT_FIXTURE: &str = "--------- beginning of main\n\
12-23 14:30:01.123  1234  5678 I ActivityManager: Start proc 1234:com.example.app/u0a101 for activity\n\
12-23 14:30:02.456  1234  5678 D MyApp   : onCreate called\n\
12-23 14:30:03.789  1234  5678 W MyApp   : Slow frame detected: 32ms\n\
12-23 14:30:04.001  1234  5678 E AndroidRuntime: FATAL EXCEPTION: main\n\
12-23 14:30:05.002  1234  5678 F libc    : Fatal signal 11 (SIGSEGV)\n\
unstructured line without header\n";

    #[test]
    fn parses_and_filters_logcat_lines() {
        let lines: Vec<LogcatLine> = LOGCAT_FIXTURE.lines().map(parse_logcat_line).collect();
        assert_eq!(lines[0].level, LogLevel::Unknown);
        assert_eq!(lines[0].message, "--------- beginning of main");
        assert_eq!(lines[1].level, LogLevel::Info);
        assert_eq!(lines[1].time.as_deref(), Some("14:30:01.123"));
        assert_eq!(lines[1].pid.as_deref(), Some("1234"));
        assert_eq!(lines[1].tag, "ActivityManager");
        assert!(lines[1].message.starts_with("Start proc"));
        assert_eq!(lines[2].level, LogLevel::Debug);
        assert_eq!(lines[2].tag, "MyApp");
        assert_eq!(lines[2].message, "onCreate called");
        assert_eq!(lines[3].level, LogLevel::Warn);
        assert_eq!(lines[3].message, "Slow frame detected: 32ms");
        assert_eq!(lines[4].level, LogLevel::Error);
        assert_eq!(lines[5].level, LogLevel::Fatal);
        assert_eq!(lines[6].level, LogLevel::Unknown);
        assert_eq!(lines[6].raw, "unstructured line without header");

        let errors = filter_logcat_lines(&lines, LogLevel::Error, "");
        assert_eq!(errors.len(), 2);
        assert!(errors
            .iter()
            .all(|line| matches!(line.level, LogLevel::Error | LogLevel::Fatal)));
        let text = filter_logcat_lines(&lines, LogLevel::Verbose, "myapp");
        assert_eq!(text.len(), 2);
        let verbose_warn = filter_logcat_lines(&lines, LogLevel::Warn, "frame");
        assert_eq!(verbose_warn.len(), 1);
        assert_eq!(verbose_warn[0].tag, "MyApp");
    }

    #[test]
    fn bounded_buffer_drops_oldest_lines() {
        let mut buffer = VecDeque::new();
        let lines = (0..(LOGCAT_LIMIT + 25)).map(|index| LogcatLine {
            raw: format!("line {index}"),
            time: None,
            pid: None,
            level: LogLevel::Info,
            tag: "T".into(),
            message: format!("line {index}"),
        });
        push_bounded(&mut buffer, lines);
        assert_eq!(buffer.len(), LOGCAT_LIMIT);
        assert_eq!(buffer.front().unwrap().message, "line 25");
        assert_eq!(
            buffer.back().unwrap().message,
            format!("line {}", LOGCAT_LIMIT + 24)
        );
    }

    #[test]
    fn detects_missing_tools_and_project_layouts() {
        let dir = tempfile::tempdir().unwrap();
        assert!(!gradle_project_detected(dir.path()));
        assert!(detect_gradle(dir.path()).is_none());
        std::fs::write(dir.path().join("build.gradle.kts"), "").unwrap();
        assert!(gradle_project_detected(dir.path()));
        std::fs::write(dir.path().join("gradlew"), "#!/bin/sh\n").unwrap();
        let tool = detect_gradle(dir.path()).unwrap();
        assert!(tool.wrapper);
        assert_eq!(tool.program, dir.path().join("gradlew"));
        assert!(ADB_MISSING_MESSAGE.contains("platform-tools"));
    }
}
