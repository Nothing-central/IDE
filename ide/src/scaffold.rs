//! Background worker for the New Project wizard.
//!
//! It runs the template scaffold command (when present), writes template
//! files, installs dependencies through the embedded `nth` library, and
//! saves `.ide-template.json` with that template's run configurations.

use crate::node::find_program;
use crate::templates::{
    load_templates, save_project_config, Answer, Answers, CommandSpec, ProjectIdeConfig,
    TemplateManifest,
};
use nth::api::{InstallRequest, Nth};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::mpsc::{self, Receiver, Sender};
use std::time::Duration;

pub enum WizardEvent {
    Log(String),
    Done(Result<PathBuf, String>),
}

pub struct NewProjectWizard {
    pub open: bool,
    pub category: Option<String>,
    pub template_id: Option<String>,
    pub answers: Answers,
    pub project_name: String,
    pub parent_dir: String,
    pub creating: bool,
    pub log: String,
    pub error: Option<String>,
    pub created_dir: Option<PathBuf>,
    tx: Sender<WizardEvent>,
    rx: Receiver<WizardEvent>,
}

impl Default for NewProjectWizard {
    fn default() -> Self {
        Self::new()
    }
}

impl NewProjectWizard {
    pub fn new() -> Self {
        let (tx, rx) = mpsc::channel();
        Self {
            open: false,
            category: None,
            template_id: None,
            answers: Answers::new(),
            project_name: String::new(),
            parent_dir: default_projects_dir().display().to_string(),
            creating: false,
            log: String::new(),
            error: None,
            created_dir: None,
            tx,
            rx,
        }
    }

    pub fn open(&mut self, templates: &[TemplateManifest]) {
        self.open = true;
        if self.template_id.is_none() {
            self.category = templates
                .first()
                .map(|template| template.category.clone());
        }
        self.error = None;
        if self.parent_dir.trim().is_empty() {
            self.parent_dir = default_projects_dir().display().to_string();
        }
    }

    pub fn select_template(&mut self, template: &TemplateManifest) {
        self.template_id = Some(template.id.clone());
        self.category = Some(template.category.clone());
        self.answers = template.default_answers();
        self.project_name = template.suggest_project_name();
        self.error = None;
        self.created_dir = None;
        self.log.clear();
    }

    pub fn back(&mut self) {
        if self.creating {
            return;
        }
        self.template_id = None;
        self.error = None;
        self.created_dir = None;
        self.log.clear();
    }

    pub fn reset(&mut self) {
        if self.creating {
            return;
        }
        self.open = false;
        self.template_id = None;
        self.error = None;
        self.created_dir = None;
        self.log.clear();
    }

    /// Validate inputs and start the scaffold worker.
    pub fn start(&mut self, template: &TemplateManifest) {
        if self.creating {
            return;
        }
        let project_name = self.project_name.trim().to_string();
        let parent = PathBuf::from(self.parent_dir.trim());
        self.error = None;
        self.created_dir = None;
        if project_name.is_empty() {
            self.error = Some("Enter a project name".into());
            return;
        }
        if project_name.contains(['/', '\\']) || project_name == "." || project_name == ".." {
            self.error = Some("Project name cannot contain path separators".into());
            return;
        }
        if parent.as_os_str().is_empty() {
            self.error = Some("Choose a parent folder".into());
            return;
        }
        let project_dir = parent.join(&project_name);
        if project_dir.exists() {
            let empty = std::fs::read_dir(&project_dir)
                .map(|mut entries| entries.next().is_none())
                .unwrap_or(false);
            if !empty {
                self.error = Some(format!(
                    "Folder already exists and is not empty: {}",
                    project_dir.display()
                ));
                return;
            }
        }
        self.creating = true;
        self.log.clear();
        let template = template.clone();
        let answers = self.answers.clone();
        let tx = self.tx.clone();
        std::thread::spawn(move || {
            let log = |message: String| {
                let _ = tx.send(WizardEvent::Log(message));
            };
            let result = run_scaffold(&template, &parent, &project_name, &answers, &log);
            let _ = tx.send(WizardEvent::Done(result));
        });
    }

    /// Drain worker events. Returns true while work is still in progress.
    pub fn poll(&mut self) -> bool {
        while let Ok(event) = self.rx.try_recv() {
            match event {
                WizardEvent::Log(message) => {
                    self.log.push_str(&message);
                    if !self.log.ends_with('\n') {
                        self.log.push('\n');
                    }
                }
                WizardEvent::Done(result) => {
                    self.creating = false;
                    match result {
                        Ok(dir) => {
                            self.created_dir = Some(dir);
                            self.error = None;
                        }
                        Err(error) => {
                            self.error = Some(error);
                        }
                    }
                }
            }
        }
        self.creating
    }
}

pub fn default_projects_dir() -> PathBuf {
    if let Ok(custom) = std::env::var("IDE_PROJECTS_DIR") {
        if !custom.trim().is_empty() {
            return PathBuf::from(custom);
        }
    }
    let cwd = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
    if cwd.join("ide/Cargo.toml").is_file() {
        cwd.join(".work").join("projects")
    } else {
        cwd.join(".work").join("projects")
    }
}

/// Create the project. Errors are human-readable strings.
pub fn run_scaffold(
    template: &TemplateManifest,
    parent: &Path,
    project_name: &str,
    answers: &Answers,
    log: &dyn Fn(String),
) -> Result<PathBuf, String> {
    std::fs::create_dir_all(parent)
        .map_err(|error| format!("Could not create {}: {error}", parent.display()))?;
    let project_dir = parent.join(project_name);
    if project_dir.exists() {
        let empty = std::fs::read_dir(&project_dir)
            .map(|mut entries| entries.next().is_none())
            .unwrap_or(false);
        if !empty {
            return Err(format!(
                "Folder already exists and is not empty: {}",
                project_dir.display()
            ));
        }
    }

    if let Some(_command) = &template.command {
        let spec = template.build_command(&project_dir, project_name, answers)?;
        log(format!(
            "Running: {} {}",
            spec.program,
            spec.args.join(" ")
        ));
        run_streaming(&spec, parent, log)?;
        if !project_dir.is_dir() {
            return Err(format!(
                "The scaffold command finished, but {} was not created",
                project_dir.display()
            ));
        }
    }

    if !template.files.is_empty() {
        std::fs::create_dir_all(&project_dir)
            .map_err(|error| format!("Could not create {}: {error}", project_dir.display()))?;
        log(format!("Writing {} template files", template.files.len()));
        for (path_template, content_template) in &template.files {
            let relative = template.render_file(path_template, project_name, answers);
            let rendered = template.render_file(content_template, project_name, answers);
            let target = project_dir.join(&relative);
            if let Some(dir) = target.parent() {
                std::fs::create_dir_all(dir)
                    .map_err(|error| format!("Could not create {}: {error}", dir.display()))?;
            }
            std::fs::write(&target, rendered)
                .map_err(|error| format!("Could not write {}: {error}", target.display()))?;
            log(format!("  {relative}"));
        }
    }

    if !project_dir.is_dir() {
        std::fs::create_dir_all(&project_dir)
            .map_err(|error| format!("Could not create {}: {error}", project_dir.display()))?;
    }

    let config = ProjectIdeConfig {
        template_id: Some(template.id.clone()),
        run_configs: template.run_configs.clone(),
    };
    save_project_config(&project_dir, &config)
        .map_err(|error| format!("Could not save .ide-template.json: {error}"))?;

    if template.install {
        if project_dir.join("package.json").is_file() {
            log("Installing dependencies with nth…".to_string());
            let nth = Nth::new(project_dir.clone());
            match nth.install_blocking(&InstallRequest::default()) {
                Ok(report) => {
                    let summary = if report.is_up_to_date() {
                        "nth: up to date".to_string()
                    } else {
                        format!(
                            "nth: {} added, {} changed, {} removed",
                            report.added, report.changed, report.removed
                        )
                    };
                    log(summary);
                }
                Err(error) => {
                    return Err(format!("nth install failed: {error}"));
                }
            }
        } else {
            log("No package.json found, skipped nth install".to_string());
        }
    }

    log(format!("Project ready at {}", project_dir.display()));
    Ok(project_dir)
}

fn run_streaming(spec: &CommandSpec, cwd: &Path, log: &dyn Fn(String)) -> Result<(), String> {
    let program = find_program(&spec.program).unwrap_or_else(|| PathBuf::from(&spec.program));
    let mut command = Command::new(&program);
    command
        .args(&spec.args)
        .current_dir(cwd)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .stdin(Stdio::null())
        .env("npm_config_update_notifier", "false")
        .env("NO_COLOR", "1");
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        command.process_group(0);
    }
    let mut child = command
        .spawn()
        .map_err(|error| format!("Could not start {}: {error}", spec.program))?;
    let stdout = child.stdout.take();
    let stderr = child.stderr.take();
    let (line_tx, line_rx) = mpsc::channel::<String>();
    let mut readers = Vec::new();
    for stream in [
        stdout.map(|s| Box::new(s) as Box<dyn Read + Send>),
        stderr.map(|s| Box::new(s) as Box<dyn Read + Send>),
    ]
    .into_iter()
    .flatten()
    {
        let line_tx = line_tx.clone();
        readers.push(std::thread::spawn(move || {
            let mut stream = stream;
            let mut pending = Vec::new();
            let mut buffer = [0u8; 4096];
            loop {
                match stream.read(&mut buffer) {
                    Ok(0) | Err(_) => break,
                    Ok(count) => {
                        pending.extend_from_slice(&buffer[..count]);
                        while let Some(pos) = pending.iter().position(|&byte| byte == b'\n') {
                            let line: Vec<u8> = pending.drain(..=pos).collect();
                            let text = String::from_utf8_lossy(&line).trim_end().to_string();
                            if !text.is_empty() {
                                let _ = line_tx.send(text);
                            }
                        }
                    }
                }
            }
            if !pending.is_empty() {
                let text = String::from_utf8_lossy(&pending).trim_end().to_string();
                if !text.is_empty() {
                    let _ = line_tx.send(text);
                }
            }
        }));
    }
    drop(line_tx);
    // Forward lines while the child runs.
    let mut status = None;
    loop {
        while let Ok(line) = line_rx.try_recv() {
            log(line);
        }
        match child.try_wait() {
            Ok(Some(done)) => {
                status = Some(done);
                break;
            }
            Ok(None) => std::thread::sleep(Duration::from_millis(30)),
            Err(error) => return Err(format!("Could not read scaffold status: {error}")),
        }
    }
    for reader in readers {
        let _ = reader.join();
    }
    while let Ok(line) = line_rx.try_recv() {
        log(line);
    }
    let status = status.expect("status set before break");
    if status.success() {
        Ok(())
    } else {
        Err(format!(
            "{} exited with {}",
            spec.program,
            status
                .code()
                .map_or_else(|| "a signal".to_string(), |code| code.to_string())
        ))
    }
}

/// True when the answer is a non-empty text choice, used by the UI.
pub fn text_answer(answers: &Answers, id: &str) -> String {
    match answers.get(id) {
        Some(Answer::Text(text)) => text.clone(),
        Some(answer) => answer.text(),
        None => String::new(),
    }
}

/// All templates, sorted for display. Re-reads the embedded manifests.
pub fn all_templates() -> Vec<TemplateManifest> {
    load_templates()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::templates::Question;
    use std::collections::BTreeMap;

    fn file_template() -> TemplateManifest {
        let mut files = BTreeMap::new();
        files.insert(
            "README.md".to_string(),
            "# {{projectName}}\n{{q:title}}\n".to_string(),
        );
        files.insert("pkg/main.txt".to_string(), "{{projectNameSafe}}".to_string());
        TemplateManifest {
            id: "test-files".to_string(),
            category: "Test".to_string(),
            category_order: 1,
            order: 1,
            name: "Files".to_string(),
            description: String::new(),
            icon: "file".to_string(),
            default_project_name: None,
            questions: vec![Question {
                id: "title".to_string(),
                prompt: "Title".to_string(),
                kind: crate::templates::QuestionType::Text,
                default: Some(serde_json::Value::String("Hello".to_string())),
                true_flag: None,
                false_flag: None,
                flag: None,
                placeholder: None,
                options: Vec::new(),
            }],
            command: None,
            files,
            install: false,
            run_configs: vec![crate::templates::RunConfig {
                name: "dev".to_string(),
                script: Some("dev".to_string()),
                program: None,
                args: Vec::new(),
                url: true,
                build: false,
            }],
        }
    }

    #[test]
    fn writes_files_and_saves_config() {
        let parent = std::env::temp_dir().join(format!("ide-scaffold-files-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&parent);
        let template = file_template();
        let mut answers = template.default_answers();
        answers.insert("title".to_string(), Answer::Text("From Test".to_string()));
        let dir = run_scaffold(&template, &parent, "My Docs", &answers, &|_| {}).unwrap();
        assert_eq!(
            std::fs::read_to_string(dir.join("README.md")).unwrap(),
            "# My Docs\nFrom Test\n"
        );
        assert_eq!(
            std::fs::read_to_string(dir.join("pkg/main.txt")).unwrap(),
            "my-docs"
        );
        let configs = crate::templates::load_run_configs(&dir);
        assert_eq!(configs.len(), 1);
        assert_eq!(configs[0].name, "dev");
        let _ = std::fs::remove_dir_all(&parent);
    }

    #[test]
    fn package_script_lookup_returns_the_script_body() {
        let dir = std::env::temp_dir().join(format!("ide-script-body-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join("package.json"),
            r#"{"scripts":{"dev":"vitepress dev docs"}}"#,
        )
        .unwrap();
        assert_eq!(
            crate::templates::lookup_package_script(&dir, "dev").as_deref(),
            Some("vitepress dev docs")
        );
        assert_eq!(crate::templates::lookup_package_script(&dir, "missing"), None);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn rejects_existing_non_empty_folder() {
        let parent = std::env::temp_dir().join(format!("ide-scaffold-exists-{}", std::process::id()));
        let dir = parent.join("taken");
        let _ = std::fs::remove_dir_all(&parent);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("keep.txt"), "x").unwrap();
        let template = file_template();
        let result = run_scaffold(&template, &parent, "taken", &template.default_answers(), &|_| {});
        assert!(result.is_err());
        let _ = std::fs::remove_dir_all(&parent);
    }

    #[cfg(unix)]
    #[test]
    fn runs_command_and_reports_failure() {
        let parent = std::env::temp_dir().join(format!("ide-scaffold-cmd-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&parent);
        let mut template = file_template();
        template.files.clear();
        template.command = Some(CommandSpec {
            program: "sh".to_string(),
            args: vec![
                "-c".to_string(),
                "mkdir -p \"$1\" && echo made > \"$1/out.txt\" && echo hello-from-cmd"
                    .to_string(),
                "sh".to_string(),
                "{projectDir}".to_string(),
            ],
        });
        let lines = std::sync::Mutex::new(Vec::<String>::new());
        let log = |line: String| lines.lock().unwrap().push(line);
        let dir = run_scaffold(&template, &parent, "cmdproj", &template.default_answers(), &log).unwrap();
        assert_eq!(std::fs::read_to_string(dir.join("out.txt")).unwrap(), "made\n");
        assert!(lines
            .lock()
            .unwrap()
            .iter()
            .any(|line| line.contains("hello-from-cmd")));

        let mut failing = template.clone();
        failing.command = Some(CommandSpec {
            program: "sh".to_string(),
            args: vec!["-c".to_string(), "echo nope >&2; exit 3".to_string()],
        });
        let result = run_scaffold(&failing, &parent, "failproj", &failing.default_answers(), &|_| {});
        assert!(result.is_err());
        let message = result.unwrap_err();
        assert!(message.contains("exited with 3"), "{message}");
        let _ = std::fs::remove_dir_all(&parent);
    }
}
