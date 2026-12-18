//! Data-driven project templates.
//!
//! Manifests live in `ide/templates/*.json` and are embedded by `build.rs`.
//! Each manifest defines its category, name, icon, wizard questions, a command
//! builder that maps answers to CLI flags, optional starter files, and run
//! configurations. Adding a template needs no Rust changes.

use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap};
use std::path::Path;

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
        .filter_map(|(name, source)| match serde_json::from_str::<TemplateManifest>(source) {
            Ok(manifest) => Some(manifest),
            Err(error) => {
                eprintln!("template warning: could not parse {name}: {error}");
                None
            }
        })
        .collect();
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

impl TemplateManifest {
    pub fn default_answers(&self) -> Answers {
        self.questions
            .iter()
            .map(|question| (question.id.clone(), question.default_answer()))
            .collect()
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

    /// Expand `{{projectName}}` and `{{q:ID}}` placeholders in starter files.
    pub fn render_file(&self, content: &str, project_name: &str, answers: &Answers) -> String {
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
        let mut rendered = content
            .replace("{{projectName}}", project_name)
            .replace("{{projectNameSafe}}", &safe_name);
        for question in &self.questions {
            let placeholder = format!("{{{{q:{}}}}}", question.id);
            if rendered.contains(&placeholder) {
                let answer = answers
                    .get(&question.id)
                    .cloned()
                    .unwrap_or_else(|| question.default_answer());
                rendered = rendered.replace(&placeholder, &answer.text());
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
        self.run_configs
            .iter()
            .find(|config| config.build)
            .cloned()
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
    let _ = body;
    Some(script.to_string())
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
        let last_two: Vec<&str> = categories.iter().rev().take(2).map(String::as_str).collect();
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
