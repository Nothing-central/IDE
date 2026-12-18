//! Local ESLint runner for the IDE Problems tab.
//!
//! The IDE calls the project's own `node_modules/.bin/eslint`. It does not
//! start an editor process or install ESLint by itself. The JSON formatter is
//! parsed into diagnostics that the UI can show and open.

use crate::app::IdeApp;
use serde_json::Value;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::thread;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Severity {
    Error,
    Warning,
}

#[derive(Debug, Clone)]
pub struct LintDiagnostic {
    pub file: PathBuf,
    pub line: usize,
    pub column: usize,
    pub severity: Severity,
    pub message: String,
    pub rule: Option<String>,
}

pub enum LintEvent {
    Finished {
        target: Option<PathBuf>,
        result: Result<Vec<LintDiagnostic>, String>,
    },
}

pub fn is_lintable(path: &Path) -> bool {
    let extension = path
        .extension()
        .and_then(|ext| ext.to_str())
        .map(|ext| ext.to_ascii_lowercase());
    matches!(
        extension.as_deref(),
        Some("js" | "jsx" | "mjs" | "cjs" | "ts" | "tsx" | "mts" | "cts")
    )
}

fn eslint_binary(root: &Path) -> Option<PathBuf> {
    let bin = root.join("node_modules").join(".bin");
    let candidates: &[&str] = if cfg!(windows) {
        &["eslint.cmd", "eslint"]
    } else {
        &["eslint"]
    };
    candidates
        .iter()
        .map(|name| bin.join(name))
        .find(|path| path.is_file())
}

/// Parse ESLint's `--format json` output. This is pure so it can be tested
/// without running Node.
pub fn parse_eslint_json(text: &str, project_root: &Path) -> Result<Vec<LintDiagnostic>, String> {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return Err("ESLint returned no output".into());
    }
    let value: Value = serde_json::from_str(trimmed)
        .map_err(|error| format!("Could not parse ESLint JSON: {error}"))?;
    let files = value
        .as_array()
        .ok_or_else(|| "ESLint JSON was not an array".to_string())?;
    let mut diagnostics = Vec::new();
    for file in files {
        let file_path = file
            .get("filePath")
            .and_then(Value::as_str)
            .map(PathBuf::from)
            .unwrap_or_else(|| project_root.to_path_buf());
        let Some(messages) = file.get("messages").and_then(Value::as_array) else {
            continue;
        };
        for message in messages {
            let severity = match message.get("severity").and_then(Value::as_u64) {
                Some(2) => Severity::Error,
                _ => Severity::Warning,
            };
            let text = message
                .get("message")
                .and_then(Value::as_str)
                .unwrap_or("ESLint problem")
                .to_string();
            let line = message.get("line").and_then(Value::as_u64).unwrap_or(0) as usize;
            let column = message.get("column").and_then(Value::as_u64).unwrap_or(0) as usize;
            let rule = message
                .get("ruleId")
                .and_then(Value::as_str)
                .map(str::to_owned);
            diagnostics.push(LintDiagnostic {
                file: file_path.clone(),
                line,
                column,
                severity,
                message: text,
                rule,
            });
        }
    }
    diagnostics.sort_by(|a, b| {
        a.file
            .cmp(&b.file)
            .then(a.line.cmp(&b.line))
            .then(a.severity.cmp(&b.severity))
    });
    Ok(diagnostics)
}

fn run_eslint(root: &Path, target: Option<&Path>) -> Result<Vec<LintDiagnostic>, String> {
    let binary = eslint_binary(root).ok_or_else(|| {
        "ESLint not found at node_modules/.bin/eslint. Add eslint to this project first."
            .to_string()
    })?;
    let target_arg = match target {
        Some(path) => path
            .strip_prefix(root)
            .unwrap_or(path)
            .to_string_lossy()
            .to_string(),
        None => ".".to_string(),
    };
    let mut command = if cfg!(windows) {
        let mut command = Command::new("cmd");
        command.arg("/C").arg(&binary);
        command
    } else {
        Command::new(&binary)
    };
    let output = command
        .args(["--format", "json", "--no-color", target_arg.as_str()])
        .current_dir(root)
        .output()
        .map_err(|error| format!("Could not run ESLint: {error}"))?;
    let stdout = String::from_utf8_lossy(&output.stdout).into_owned();
    let stderr = String::from_utf8_lossy(&output.stderr).into_owned();
    if stdout.trim().is_empty() {
        let detail = if stderr.trim().is_empty() {
            format!("ESLint exited with {}", output.status)
        } else {
            stderr.trim().to_string()
        };
        return Err(detail);
    }
    parse_eslint_json(&stdout, root).map_err(|error| {
        if stderr.trim().is_empty() {
            error
        } else {
            format!("{error}: {}", stderr.trim())
        }
    })
}

impl IdeApp {
    pub fn start_eslint(&mut self, target: Option<PathBuf>) {
        if self.lint_busy {
            return;
        }
        let root = self.project_root.clone();
        let tx = self.lint_tx.clone();
        self.lint_busy = true;
        self.lint_error = None;
        self.lint_target = target.clone();
        self.status_message = Some(("ESLint is checking the project…".into(), false));
        thread::spawn(move || {
            let result = run_eslint(&root, target.as_deref());
            let _ = tx.send(LintEvent::Finished { target, result });
        });
    }

    pub fn lint_active_file(&mut self) {
        let Some(file) = self.files.get(self.active_file) else {
            self.status_message = Some(("No open file to lint".into(), true));
            return;
        };
        let Some(path) = file.path.clone() else {
            self.status_message = Some(("Save the file before linting it".into(), true));
            return;
        };
        if !is_lintable(&path) {
            self.status_message = Some((
                "ESLint only checks JavaScript and TypeScript files".into(),
                true,
            ));
            return;
        }
        if file.dirty {
            self.save_active_file();
            if self
                .files
                .get(self.active_file)
                .is_some_and(|file| file.dirty)
            {
                return;
            }
            if self.lint_busy {
                return;
            }
        }
        self.start_eslint(Some(path));
    }

    pub fn poll_lint(&mut self) {
        while let Ok(LintEvent::Finished { target, result }) = self.lint_rx.try_recv() {
            self.lint_busy = false;
            self.lint_target = target;
            match result {
                Ok(diagnostics) => {
                    let errors = diagnostics
                        .iter()
                        .filter(|item| item.severity == Severity::Error)
                        .count();
                    let warnings = diagnostics.len().saturating_sub(errors);
                    self.lint_error = None;
                    self.lint_diagnostics = diagnostics;
                    self.status_message = Some((
                        format!("ESLint: {errors} errors, {warnings} warnings"),
                        errors > 0,
                    ));
                    if !self.lint_diagnostics.is_empty() {
                        self.bottom_tab = crate::app::BottomTab::Problems;
                    }
                }
                Err(error) => {
                    self.lint_diagnostics.clear();
                    self.lint_error = Some(error.clone());
                    self.status_message = Some((format!("ESLint failed: {error}"), true));
                    self.bottom_tab = crate::app::BottomTab::Problems;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_errors_warnings_and_rules() {
        let json = r#"[
            {
                "filePath": "/tmp/site/app/page.js",
                "messages": [
                    {"ruleId": "no-unused-vars", "severity": 2, "message": "'x' is assigned a value but never used.", "line": 4, "column": 7},
                    {"ruleId": null, "severity": 1, "message": "some warning", "line": 8, "column": 1}
                ]
            }
        ]"#;
        let diagnostics = parse_eslint_json(json, Path::new("/tmp/site")).unwrap();
        assert_eq!(diagnostics.len(), 2);
        assert_eq!(diagnostics[0].severity, Severity::Error);
        assert_eq!(diagnostics[0].line, 4);
        assert_eq!(diagnostics[0].column, 7);
        assert_eq!(diagnostics[0].rule.as_deref(), Some("no-unused-vars"));
        assert_eq!(diagnostics[1].severity, Severity::Warning);
        assert_eq!(diagnostics[1].rule, None);
    }

    #[test]
    fn rejects_empty_or_non_array_output() {
        assert!(parse_eslint_json("", Path::new("/tmp/site")).is_err());
        assert!(parse_eslint_json("{}", Path::new("/tmp/site")).is_err());
    }

    #[test]
    fn recognizes_javascript_and_typescript_files() {
        assert!(is_lintable(Path::new("app/page.js")));
        assert!(is_lintable(Path::new("app/page.jsx")));
        assert!(is_lintable(Path::new("app/page.tsx")));
        assert!(!is_lintable(Path::new("app/page.css")));
    }
}
