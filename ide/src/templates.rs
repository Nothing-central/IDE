//! Data-driven project templates.
//!
//! Manifests live in `ide/templates/*.json` and are embedded by `build.rs`.
//! Each manifest defines its category, name, icon, wizard questions, a command
//! builder that maps answers to CLI flags, optional starter files, and run
//! configurations. Adding a template needs no Rust changes.

use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap};
use std::path::{Component, Path};

include!(concat!(env!("OUT_DIR"), "/templates_generated.rs"));

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum QuestionType {
    Bool,
    Choice,
    Text,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(untagged)]
pub enum FlagSpec {
    One(String),
    Many(Vec<String>),
}

impl FlagSpec {
    pub fn args(&self) -> Vec<String> {
        match self {
            FlagSpec::One(flag) => {
                if flag.trim().is_empty() {
                    Vec::new()
                } else if flag.contains(' ') {
                    flag.split_whitespace().map(str::to_owned).collect()
                } else {
                    vec![flag.clone()]
                }
            }
            FlagSpec::Many(flags) => flags
                .iter()
                .flat_map(|flag| {
                    FlagSpec::One(flag.clone())
                        .args()
                        .into_iter()
                        .collect::<Vec<_>>()
                })
                .collect(),
        }
    }
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct ChoiceOption {
    pub label: String,
    pub value: String,
    #[serde(default)]
    pub args: Option<FlagSpec>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct Question {
    pub id: String,
    pub prompt: String,
    #[serde(rename = "type")]
    pub kind: QuestionType,
    #[serde(default)]
    pub default: Option<serde_json::Value>,
    #[serde(default)]
    pub true_flag: Option<FlagSpec>,
    #[serde(default)]
    pub false_flag: Option<FlagSpec>,
    #[serde(default)]
    pub flag: Option<String>,
    #[serde(default)]
    pub placeholder: Option<String>,
    #[serde(default)]
    pub options: Vec<ChoiceOption>,
}

impl Question {
    pub fn default_answer(&self) -> Answer {
        match self.kind {
            QuestionType::Bool => {
                let value = self
                    .default
                    .as_ref()
                    .and_then(|value| value.as_bool())
                    .unwrap_or(false);
                Answer::Bool(value)
            }
            QuestionType::Choice => {
                let value = self
                    .default
                    .as_ref()
                    .and_then(|value| value.as_str())
                    .map(str::to_owned)
                    .or_else(|| self.options.first().map(|option| option.value.clone()))
                    .unwrap_or_default();
                Answer::Choice(value)
            }
            QuestionType::Text => {
                let value = self
                    .default
                    .as_ref()
                    .map(|value| match value {
                        serde_json::Value::String(text) => text.clone(),
                        other => other.to_string(),
                    })
                    .unwrap_or_default();
                Answer::Text(value)
            }
        }
    }
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct CommandSpec {
    pub program: String,
    #[serde(default)]
    pub args: Vec<String>,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
pub struct RunConfig {
    pub name: String,
    /// package.json script name, when this configuration runs a script.
    #[serde(default)]
    pub script: Option<String>,
    /// Direct program, when this configuration does not use a script.
    #[serde(default)]
    pub program: Option<String>,
    #[serde(default)]
    pub args: Vec<String>,
    /// The configuration is expected to serve a local URL.
    #[serde(default)]
    pub url: bool,
    /// Marks the default Build configuration.
    #[serde(default)]
    pub build: bool,
}

/// One wizard variable shown as a text field and substituted as
/// `{{id}}` in template files (for example `description`, `author`).
#[derive(Debug, Clone, Deserialize, Serialize, Default)]
pub struct TemplateVariable {
    pub id: String,
    #[serde(default)]
    pub prompt: String,
    #[serde(default)]
    pub default: Option<String>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct TemplateManifest {
    pub id: String,
    pub category: String,
    #[serde(default = "default_category_order")]
    pub category_order: i32,
    #[serde(default = "default_order")]
    pub order: i32,
    pub name: String,
    #[serde(default)]
    pub description: String,
    #[serde(default = "default_icon")]
    pub icon: String,
    #[serde(default)]
    pub default_project_name: Option<String>,
    #[serde(default)]
    pub questions: Vec<Question>,
    #[serde(default)]
    pub command: Option<CommandSpec>,
    #[serde(default)]
    pub files: BTreeMap<String, String>,
    #[serde(default)]
    pub install: bool,
    #[serde(default)]
    pub run_configs: Vec<RunConfig>,
    /// Search keywords shown in the wizard.
    #[serde(default)]
    pub tags: Vec<String>,
    /// Extra wizard variables: `{{id}}` placeholders in files.
    #[serde(default)]
    pub variables: Vec<TemplateVariable>,
    /// Name validation: `npm`, `crate`, or `any` (default).
    #[serde(default)]
    pub name_rule: Option<String>,
    /// Optional steps after file creation: `git_init`.
    #[serde(default)]
    pub post_create: Vec<String>,
}

fn default_category_order() -> i32 {
    50
}

fn default_order() -> i32 {
    50
}

fn default_icon() -> String {
    "file".to_string()
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Answer {
    Bool(bool),
    Choice(String),
    Text(String),
}

impl Answer {
    pub fn text(&self) -> String {
        match self {
            Answer::Bool(value) => value.to_string(),
            Answer::Choice(value) => value.clone(),
            Answer::Text(value) => value.clone(),
        }
    }
}

pub type Answers = HashMap<String, Answer>;

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct ProjectIdeConfig {
    #[serde(default)]
    pub template_id: Option<String>,
    #[serde(default)]
    pub run_configs: Vec<RunConfig>,
}

pub const PROJECT_CONFIG_FILE: &str = ".ide-template.json";

pub fn load_templates() -> Vec<TemplateManifest> {
    let mut templates: Vec<TemplateManifest> = MANIFEST_SOURCES
        .iter()
        .filter_map(
            |(name, source)| match serde_json::from_str::<TemplateManifest>(source) {
                Ok(manifest) => Some(manifest),
                Err(error) => {
                    eprintln!("template warning: could not parse {name}: {error}");
                    None
                }
            },
        )
        .collect();
    for template in &mut templates {
        for (id, relative, content) in DIR_FILE_SOURCES {
            if *id == template.id {
                template
                    .files
                    .insert((*relative).to_string(), (*content).to_string());
            }
        }
    }
    templates.sort_by(|a, b| {
        (a.category_order, a.order, &a.name).cmp(&(b.category_order, b.order, &b.name))
    });
    templates
}

/// Categories in display order. Android and Rust sort to the bottom because
/// their manifests use a higher `category_order`.
pub fn categories(templates: &[TemplateManifest]) -> Vec<String> {
    let mut categories: Vec<(i32, String)> = Vec::new();
    for template in templates {
        if !categories
            .iter()
            .any(|(_, name)| name == &template.category)
        {
            categories.push((template.category_order, template.category.clone()));
        }
    }
    categories.sort();
    categories.into_iter().map(|(_, name)| name).collect()
}

/// Escape a value for a JSON string or a TOML basic string (same escapes).
pub fn escape_quoted(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for ch in value.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if c.is_control() => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out
}

/// Validate a project name for a template.
/// - `npm`: lowercase URL-safe package name (npm-name rules)
/// - `crate`: Rust crate name (ASCII letter first, then letters, digits, `_`, `-`)
/// - `any`: no path separators or control characters
pub fn validate_name(rule: &str, name: &str) -> Result<(), String> {
    if name.is_empty() {
        return Err("Enter a project name".into());
    }
    if name.trim() != name {
        return Err("Project name cannot start or end with spaces".into());
    }
    if name.contains(['/', '\\', '\0']) || name == "." || name == ".." {
        return Err("Project name cannot contain path separators".into());
    }
    if name.chars().any(|c| c.is_control()) {
        return Err("Project name cannot contain control characters".into());
    }
    match rule {
        "npm" => {
            if name.len() > 214 {
                return Err("npm package names are at most 214 characters".into());
            }
            if name != name.to_lowercase() {
                return Err("npm package names must be lowercase".into());
            }
            if name.starts_with('.') || name.starts_with('_') {
                return Err("npm package names cannot start with . or _".into());
            }
            if !name.chars().all(|c| {
                c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, '-' | '_' | '.')
            }) {
                return Err(
                    "npm package names use only lowercase letters, digits, '-', '_' and '.'".into(),
                );
            }
            if name == "node_modules" || name == "favicon.ico" {
                return Err(format!("`{name}` is not a valid npm package name"));
            }
            Ok(())
        }
        "crate" => {
            if name.len() > 64 {
                return Err("Crate names are at most 64 characters".into());
            }
            let mut chars = name.chars();
            let Some(first) = chars.next() else {
                return Err("Enter a project name".into());
            };
            if !first.is_ascii_alphabetic() {
                return Err("Crate names must start with an ASCII letter".into());
            }
            if !chars.all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-')) {
                return Err("Crate names use only ASCII letters, digits, '_' and '-'".into());
            }
            if matches!(
                name,
                "as" | "async"
                    | "await"
                    | "break"
                    | "const"
                    | "continue"
                    | "crate"
                    | "dyn"
                    | "else"
                    | "enum"
                    | "extern"
                    | "false"
                    | "fn"
                    | "for"
                    | "if"
                    | "impl"
                    | "in"
                    | "let"
                    | "loop"
                    | "match"
                    | "mod"
                    | "move"
                    | "mut"
                    | "pub"
                    | "ref"
                    | "return"
                    | "self"
                    | "Self"
                    | "static"
                    | "struct"
                    | "super"
                    | "trait"
                    | "true"
                    | "type"
                    | "unsafe"
                    | "use"
                    | "where"
                    | "while"
            ) {
                return Err(format!(
                    "`{name}` is a Rust keyword; choose another crate name"
                ));
            }
            Ok(())
        }
        _ => Ok(()),
    }
}

/// Template file paths must stay inside the project folder.
pub fn validate_relative_path(path: &str) -> Result<(), String> {
    if path.trim().is_empty() {
        return Err("Template file path is empty".into());
    }
    if path.contains('\\') || path.contains('\0') {
        return Err(format!("Template file path is not safe: {path}"));
    }
    let candidate = Path::new(path);
    if candidate.is_absolute() {
        return Err(format!("Template file path must be relative: {path}"));
    }
    for component in candidate.components() {
        match component {
            Component::Normal(_) => {}
            _ => return Err(format!("Template file path is not safe: {path}")),
        }
    }
    Ok(())
}

impl TemplateManifest {
    pub fn default_answers(&self) -> Answers {
        self.questions
            .iter()
            .map(|question| (question.id.clone(), question.default_answer()))
            .collect()
    }

    /// Answers for all questions and variables (used when a template is
    /// selected and by the tests).
    pub fn initial_answers(&self) -> Answers {
        let mut answers = self.default_answers();
        for variable in &self.variables {
            answers
                .entry(variable.id.clone())
                .or_insert_with(|| Answer::Text(variable.default.clone().unwrap_or_default()));
        }
        answers
    }

    /// Validation rule name (`npm`, `crate`, `any`).
    pub fn name_rule(&self) -> &str {
        self.name_rule.as_deref().unwrap_or("any")
    }

    pub fn validate_template_name(&self, name: &str) -> Result<(), String> {
        validate_name(self.name_rule(), name)
    }

    pub fn variable_default(&self, id: &str) -> String {
        self.variables
            .iter()
            .find(|variable| variable.id == id)
            .and_then(|variable| variable.default.clone())
            .unwrap_or_default()
    }

    fn answer_text(&self, answers: &Answers, id: &str) -> String {
        match answers.get(id) {
            Some(Answer::Text(text)) => text.clone(),
            Some(answer) => answer.text(),
            None => self.variable_default(id),
        }
    }

    /// True when the query matches name, description, id, category or tags.
    pub fn matches_query(&self, query: &str) -> bool {
        let needle = query.trim().to_lowercase();
        if needle.is_empty() {
            return true;
        }
        let haystack = format!(
            "{} {} {} {} {}",
            self.id,
            self.name,
            self.description,
            self.category,
            self.tags.join(" ")
        )
        .to_lowercase();
        needle
            .split_whitespace()
            .all(|word| haystack.contains(word))
    }

    /// Sorted list of file paths the template writes.
    pub fn file_list(&self) -> Vec<String> {
        self.files.keys().cloned().collect()
    }

    /// Render every template file. Fails on an invalid name, an unsafe path
    /// or an unknown placeholder.
    pub fn render_template_files(
        &self,
        project_name: &str,
        answers: &Answers,
    ) -> Result<Vec<(String, String)>, String> {
        self.validate_template_name(project_name)?;
        let mut rendered_files = Vec::new();
        for (path_template, content_template) in &self.files {
            let relative = self.render_file(path_template, project_name, answers);
            validate_relative_path(&relative)?;
            if relative.contains("{{") {
                return Err(format!(
                    "Template {} has an unknown placeholder in a file path: {relative}",
                    self.id
                ));
            }
            let rendered = self.render_for(&relative, content_template, project_name, answers);
            if let Some(position) = rendered.find("{{") {
                let snippet: String = rendered[position..].chars().take(48).collect();
                return Err(format!(
                    "Template {} left an unknown placeholder in {relative}: {snippet}",
                    self.id
                ));
            }
            rendered_files.push((relative, rendered));
        }
        rendered_files.sort_by(|a, b| a.0.cmp(&b.0));
        Ok(rendered_files)
    }

    pub fn suggest_project_name(&self) -> String {
        self.default_project_name
            .clone()
            .unwrap_or_else(|| format!("my-{}", self.id))
    }

    /// Expand `{projectDir}`, `{projectName}`, and `{q:ID}` placeholders into
    /// concrete CLI arguments.
    pub fn build_command(
        &self,
        project_dir: &Path,
        project_name: &str,
        answers: &Answers,
    ) -> Result<CommandSpec, String> {
        let base = self
            .command
            .as_ref()
            .ok_or_else(|| "This template has no scaffold command".to_string())?;
        let mut args = Vec::new();
        for token in &base.args {
            if let Some(id) = token
                .strip_prefix("{q:")
                .and_then(|rest| rest.strip_suffix('}'))
            {
                let question = self
                    .questions
                    .iter()
                    .find(|question| question.id == id)
                    .ok_or_else(|| format!("Unknown template question: {id}"))?;
                let answer = answers
                    .get(id)
                    .cloned()
                    .unwrap_or_else(|| question.default_answer());
                match question.kind {
                    QuestionType::Bool => {
                        let value = matches!(answer, Answer::Bool(true));
                        let flag = if value {
                            &question.true_flag
                        } else {
                            &question.false_flag
                        };
                        if let Some(flag) = flag {
                            args.extend(flag.args());
                        }
                    }
                    QuestionType::Choice => {
                        let chosen = answer.text();
                        if let Some(option) = question
                            .options
                            .iter()
                            .find(|option| option.value == chosen)
                        {
                            if let Some(flag) = &option.args {
                                args.extend(flag.args());
                            }
                        }
                    }
                    QuestionType::Text => {
                        let text = answer.text();
                        let text = text.trim();
                        if !text.is_empty() {
                            if let Some(flag) = &question.flag {
                                args.extend(FlagSpec::One(flag.clone()).args());
                            }
                            args.push(text.to_string());
                        }
                    }
                }
                continue;
            }
            let replaced = token
                .replace("{projectDir}", &project_dir.display().to_string())
                .replace("{projectName}", project_name);
            // Inline `{q:ID}` placeholders are replaced with the answer text.
            let mut expanded = replaced;
            for question in &self.questions {
                let placeholder = format!("{{q:{}}}", question.id);
                if expanded.contains(&placeholder) {
                    let answer = answers
                        .get(&question.id)
                        .cloned()
                        .unwrap_or_else(|| question.default_answer());
                    expanded = expanded.replace(&placeholder, &answer.text());
                }
            }
            args.push(expanded);
        }
        Ok(CommandSpec {
            program: base.program.clone(),
            args,
        })
    }

    /// Expand placeholders in a starter file path or content without
    /// escaping (kept for the old inline manifests and their tests).
    pub fn render_file(&self, content: &str, project_name: &str, answers: &Answers) -> String {
        self.render_with_escape("", content, project_name, answers)
    }

    /// Expand placeholders in a template file. Values inserted into `.json`
    /// and `.toml` files are escaped so the output stays valid.
    pub fn render_for(
        &self,
        relative_path: &str,
        content: &str,
        project_name: &str,
        answers: &Answers,
    ) -> String {
        self.render_with_escape(relative_path, content, project_name, answers)
    }

    fn render_with_escape(
        &self,
        relative_path: &str,
        content: &str,
        project_name: &str,
        answers: &Answers,
    ) -> String {
        let lower = relative_path.to_ascii_lowercase();
        let quoted = lower.ends_with(".json") || lower.ends_with(".toml");
        let escape = |value: &str| {
            if quoted {
                escape_quoted(value)
            } else {
                value.to_string()
            }
        };
        let safe_name: String = project_name
            .chars()
            .map(|ch| {
                if ch.is_ascii_alphanumeric() || matches!(ch, '-' | '_' | '.') {
                    ch.to_ascii_lowercase()
                } else {
                    '-'
                }
            })
            .collect();
        let description = self.answer_text(answers, "description");
        let author = self.answer_text(answers, "author");
        let mut rendered = content
            .replace("{{projectName}}", project_name)
            .replace("{{projectNameSafe}}", &safe_name)
            .replace("{{name}}", &escape(project_name))
            .replace("{{description}}", &escape(&description))
            .replace("{{author}}", &escape(&author));
        for variable in &self.variables {
            let placeholder = format!("{{{{{}}}}}", variable.id);
            if rendered.contains(&placeholder) {
                let value = self.answer_text(answers, &variable.id);
                rendered = rendered.replace(&placeholder, &escape(&value));
            }
        }
        for question in &self.questions {
            let placeholder = format!("{{{{q:{}}}}}", question.id);
            if rendered.contains(&placeholder) {
                let answer = answers
                    .get(&question.id)
                    .cloned()
                    .unwrap_or_else(|| question.default_answer());
                rendered = rendered.replace(&placeholder, &escape(&answer.text()));
            }
            let path_placeholder = format!("{{{{q:{}_path}}}}", question.id);
            if rendered.contains(&path_placeholder) {
                let answer = answers
                    .get(&question.id)
                    .cloned()
                    .unwrap_or_else(|| question.default_answer());
                let path_value = answer.text().replace('.', "/");
                rendered = rendered.replace(&path_placeholder, &path_value);
            }
        }
        rendered
    }

    pub fn build_run_config(&self) -> Option<RunConfig> {
        self.run_configs.iter().find(|config| config.build).cloned()
    }
}

/// Return the command line for a package.json script, with
/// `node_modules/.bin` on PATH. `nth` has no `run` command, so scripts run
/// through the shell.
pub fn lookup_package_script(root: &Path, script: &str) -> Option<String> {
    let text = std::fs::read_to_string(root.join("package.json")).ok()?;
    let value: serde_json::Value = serde_json::from_str(&text).ok()?;
    let body = value
        .get("scripts")
        .and_then(|scripts| scripts.get(script))
        .and_then(|body| body.as_str())?;
    Some(body.to_string())
}

pub fn save_project_config(dir: &Path, config: &ProjectIdeConfig) -> std::io::Result<()> {
    let text = serde_json::to_string_pretty(config)
        .map_err(|error| std::io::Error::new(std::io::ErrorKind::Other, error.to_string()))?;
    std::fs::write(dir.join(PROJECT_CONFIG_FILE), text)
}

/// Load run configurations for a project: the saved template configuration if
/// present, otherwise package.json scripts (dev, build, start) or Cargo.
pub fn load_run_configs(root: &Path) -> Vec<RunConfig> {
    if let Ok(text) = std::fs::read_to_string(root.join(PROJECT_CONFIG_FILE)) {
        if let Ok(config) = serde_json::from_str::<ProjectIdeConfig>(&text) {
            if !config.run_configs.is_empty() {
                return config.run_configs;
            }
        }
    }
    let mut configs = Vec::new();
    if let Ok(text) = std::fs::read_to_string(root.join("package.json")) {
        if let Ok(value) = serde_json::from_str::<serde_json::Value>(&text) {
            if let Some(scripts) = value.get("scripts").and_then(|value| value.as_object()) {
                for (key, label, url, build) in [
                    ("dev", "dev", true, false),
                    ("start", "start", true, false),
                    ("build", "build", false, true),
                ] {
                    if scripts.contains_key(key) {
                        configs.push(RunConfig {
                            name: label.to_string(),
                            script: Some(key.to_string()),
                            program: None,
                            args: Vec::new(),
                            url,
                            build,
                        });
                    }
                }
            }
        }
    }
    if configs.is_empty() && root.join("Cargo.toml").is_file() {
        configs.push(RunConfig {
            name: "run".to_string(),
            script: None,
            program: Some("cargo".to_string()),
            args: vec!["run".to_string()],
            url: false,
            build: false,
        });
        configs.push(RunConfig {
            name: "build".to_string(),
            script: None,
            program: Some("cargo".to_string()),
            args: vec!["build".to_string()],
            url: false,
            build: true,
        });
    }
    configs
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn loads_manifests_in_category_order_with_android_and_rust_last() {
        let templates = load_templates();
        assert!(!templates.is_empty());
        let categories = categories(&templates);
        assert_eq!(categories.first().map(String::as_str), Some("Web Service"));
        let last_two: Vec<&str> = categories
            .iter()
            .rev()
            .take(2)
            .map(String::as_str)
            .collect();
        assert!(last_two.contains(&"Android"));
        assert!(last_two.contains(&"Rust"));
        assert!(templates.iter().any(|t| t.id == "nextjs"));
        assert!(templates.iter().any(|t| t.name.contains("VitePress")));
        assert!(templates.iter().any(|t| t.category == "Rust"));
    }

    #[test]
    fn nextjs_manifest_builds_expected_flags() {
        let templates = load_templates();
        let next = templates.iter().find(|t| t.id == "nextjs").unwrap();
        let mut answers = next.default_answers();
        let dir = Path::new("/work/projects/demo");
        let command = next.build_command(dir, "demo", &answers).unwrap();
        assert_eq!(command.program, "npx");
        assert!(command.args.contains(&"--skip-install".to_string()));
        assert!(command.args.contains(&"--ts".to_string()));
        assert!(command.args.contains(&"--tailwind".to_string()));
        assert!(command.args.contains(&"/work/projects/demo".to_string()));

        answers.insert("typescript".to_string(), Answer::Bool(false));
        answers.insert("tailwind".to_string(), Answer::Bool(false));
        answers.insert("src_dir".to_string(), Answer::Bool(false));
        answers.insert("app_router".to_string(), Answer::Bool(false));
        answers.insert("linter".to_string(), Answer::Choice("biome".to_string()));
        answers.insert(
            "import_alias".to_string(),
            Answer::Text("@/src/*".to_string()),
        );
        let command = next.build_command(dir, "demo", &answers).unwrap();
        assert!(command.args.contains(&"--js".to_string()));
        assert!(command.args.contains(&"--no-tailwind".to_string()));
        assert!(command.args.contains(&"--no-src-dir".to_string()));
        assert!(command.args.contains(&"--no-app".to_string()));
        assert!(command.args.contains(&"--biome".to_string()));
        let alias_index = command
            .args
            .iter()
            .position(|arg| arg == "--import-alias")
            .unwrap();
        assert_eq!(command.args[alias_index + 1], "@/src/*");
    }

    #[test]
    fn text_answer_with_empty_value_omits_flag() {
        let templates = load_templates();
        let next = templates.iter().find(|t| t.id == "nextjs").unwrap();
        let mut answers = next.default_answers();
        answers.insert("import_alias".to_string(), Answer::Text(String::new()));
        let command = next
            .build_command(Path::new("/tmp/demo"), "demo", &answers)
            .unwrap();
        assert!(!command.args.contains(&"--import-alias".to_string()));
    }

    #[test]
    fn every_template_renders_valid_files_without_leftover_placeholders() {
        let templates = load_templates();
        assert!(templates.len() >= 16, "expected at least 16 templates");
        for template in &templates {
            let name = template.suggest_project_name();
            template
                .validate_template_name(&name)
                .unwrap_or_else(|error| panic!("template {}: {error}", template.id));
            let answers = template.initial_answers();
            if template.files.is_empty() && template.command.is_some() {
                // Command-only templates (for example `npx create-next-app`)
                // create their files through the scaffold command.
                continue;
            }
            let files = template
                .render_template_files(&name, &answers)
                .unwrap_or_else(|error| panic!("template {}: {error}", template.id));
            let rendered_paths: Vec<String> = files.iter().map(|(path, _)| path.clone()).collect();
            let mut expected_paths: Vec<String> = template
                .files
                .keys()
                .map(|path| template.render_file(path, &name, &answers))
                .collect();
            expected_paths.sort();
            assert_eq!(
                rendered_paths, expected_paths,
                "template {} file list",
                template.id
            );
            assert!(
                !files.is_empty(),
                "template {} has no files to write",
                template.id
            );
            for (path, content) in &files {
                assert!(
                    !content.contains("{{"),
                    "template {} left a placeholder in {path}",
                    template.id
                );
                let lower = path.to_ascii_lowercase();
                if lower.ends_with(".json") {
                    serde_json::from_str::<serde_json::Value>(content).unwrap_or_else(|error| {
                        panic!(
                            "template {} has invalid JSON in {path}: {error}\n{content}",
                            template.id
                        )
                    });
                } else if lower.ends_with(".toml") {
                    toml::from_str::<toml::Value>(content).unwrap_or_else(|error| {
                        panic!(
                            "template {} has invalid TOML in {path}: {error}\n{content}",
                            template.id
                        )
                    });
                }
            }
            if let Some(path) = files.iter().find(|(path, _)| path == "package.json") {
                let value: serde_json::Value = serde_json::from_str(&path.1).unwrap();
                assert_eq!(
                    value["name"],
                    serde_json::json!(name),
                    "template {}",
                    template.id
                );
            }
            if let Some(path) = files.iter().find(|(path, _)| path == "Cargo.toml") {
                let value: toml::Value = toml::from_str(&path.1).unwrap();
                assert_eq!(
                    value["package"]["name"].as_str(),
                    Some(name.as_str()),
                    "template {}",
                    template.id
                );
            }
        }
    }

    #[test]
    fn new_templates_have_expected_metadata() {
        let templates = load_templates();
        for id in [
            "nextjs-ts",
            "nextjs-js",
            "vite-react-ts",
            "vite-react-js",
            "vite-vanilla",
            "node-cli",
            "express-api",
            "node-library",
            "static-site",
            "rust-bin",
            "rust-lib",
            "egui-starter",
        ] {
            let template = templates
                .iter()
                .find(|template| template.id == id)
                .unwrap_or_else(|| panic!("missing template {id}"));
            assert!(!template.tags.is_empty(), "{id} needs tags");
            assert!(!template.description.is_empty(), "{id} needs a description");
            let bucket = template
                .variables
                .iter()
                .find(|variable| variable.id == "description")
                .expect("description variable");
            let _ = &bucket;
            for question in &template.questions {
                let _ = question;
            }
            if template.install {
                assert!(template.files.contains_key("package.json"), "{id}");
                assert!(!template.command.is_some(), "{id} writes files directly");
            }
        }
    }

    #[test]
    fn substitution_escapes_values_for_json_and_toml() {
        let templates = load_templates();
        let template = templates.iter().find(|t| t.id == "node-cli").unwrap();
        let mut answers = template.initial_answers();
        answers.insert(
            "description".into(),
            Answer::Text("A \"quoted\" backslash \\ value".into()),
        );
        answers.insert("author".into(), Answer::Text("Ada Lovelace".into()));
        let files = template.render_template_files("my-cli", &answers).unwrap();
        let package = files.iter().find(|(p, _)| p == "package.json").unwrap();
        let value: serde_json::Value = serde_json::from_str(&package.1).unwrap();
        assert_eq!(value["name"], "my-cli");
        assert_eq!(value["description"], "A \"quoted\" backslash \\ value");
        assert_eq!(value["author"], "Ada Lovelace");
    }

    #[test]
    fn validates_names_by_rule() {
        assert!(validate_name("npm", "my-app").is_ok());
        assert!(validate_name("npm", "@scope/app").is_err());
        assert!(validate_name("npm", "My-App").is_err());
        assert!(validate_name("npm", "my app").is_err());
        assert!(validate_name("npm", ".hidden").is_err());
        assert!(validate_name("crate", "my_crate").is_ok());
        assert!(validate_name("crate", "my-crate").is_ok());
        assert!(validate_name("crate", "1crate").is_err());
        assert!(validate_name("crate", "my crate").is_err());
        assert!(validate_name("crate", "match").is_err());
        assert!(validate_name("any", "My Site").is_ok());
        assert!(validate_name("any", "../escape").is_err());
        assert!(validate_name("any", "a/b").is_err());
        assert!(validate_relative_path("src/main.rs").is_ok());
        assert!(validate_relative_path("../outside").is_err());
        assert!(validate_relative_path("/abs").is_err());
    }

    #[test]
    fn search_matches_tags_and_name() {
        let templates = load_templates();
        let egui = templates.iter().find(|t| t.id == "egui-starter").unwrap();
        assert!(egui.matches_query("egui"));
        assert!(egui.matches_query("desktop rust"));
        assert!(!egui.matches_query("express"));
        let express = templates.iter().find(|t| t.id == "express-api").unwrap();
        assert!(express.matches_query("Express"));
    }

    #[test]
    fn placeholder_expansion_in_files() {
        let templates = load_templates();
        let vitepress = templates
            .iter()
            .find(|t| t.category == "Web Service" && t.name.contains("VitePress"))
            .unwrap();
        let mut answers = vitepress.default_answers();
        answers.insert("title".to_string(), Answer::Text("Docs Site".to_string()));
        let rendered = vitepress.render_file(
            "name={{projectNameSafe}}\ntitle={{q:title}}",
            "My Docs",
            &answers,
        );
        assert_eq!(rendered, "name=my-docs\ntitle=Docs Site");
    }
}
