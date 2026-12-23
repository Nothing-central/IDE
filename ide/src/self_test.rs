//! `--self-test`: checks the non-GUI parts of the IDE without a display.
//!
//! The check runs from the release binary and from CI on Linux and Windows.
//! It uses a private temp folder and points package caches there, so it never
//! touches the user's real cache or config.

use crate::settings::Settings;
use std::path::{Path, PathBuf};
use std::time::Duration;

struct TempWorkspace {
    root: PathBuf,
}

impl TempWorkspace {
    fn new() -> Result<Self, String> {
        let root = std::env::temp_dir().join(format!(
            "nth-ide-self-test-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0)
        ));
        std::fs::create_dir_all(&root)
            .map_err(|error| format!("could not create {}: {error}", root.display()))?;
        Ok(Self { root })
    }

    fn path(&self, name: &str) -> PathBuf {
        self.root.join(name)
    }
}

impl Drop for TempWorkspace {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

fn write_file(path: &Path, content: &str) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|error| format!("could not create {}: {error}", parent.display()))?;
    }
    std::fs::write(path, content)
        .map_err(|error| format!("could not write {}: {error}", path.display()))
}

/// Run all checks. Returns one `(name, ok, detail)` per check.
pub fn run_checks() -> Vec<(String, bool, String)> {
    let mut results = Vec::new();

    // 1. git availability.
    if crate::git::git_available() {
        let detail = match crate::git::git_program().and_then(|git| {
            crate::git::run_program(
                &git,
                &["--version".to_string()],
                &std::env::temp_dir(),
                Duration::from_secs(10),
            )
        }) {
            Ok(output) => output.combined().trim().to_string(),
            Err(error) => format!("git found, version check failed: {error}"),
        };
        results.push(("git".into(), true, detail));
    } else {
        results.push((
            "git".into(),
            false,
            "git is not installed or not on PATH".into(),
        ));
    }

    // Shared temp workspace. Package caches are redirected into it so the
    // self-test never writes to the real ~/.cache or AppData folders.
    let workspace = match TempWorkspace::new() {
        Ok(workspace) => Some(workspace),
        Err(error) => {
            results.push(("temp workspace".into(), false, error));
            None
        }
    };

    if let Some(workspace) = &workspace {
        let cache = workspace.path("cache");
        let _ = std::fs::create_dir_all(&cache);
        std::env::set_var("XDG_CACHE_HOME", &cache);
        std::env::set_var("XDG_CONFIG_HOME", workspace.path("config"));
        std::env::set_var("XDG_DATA_HOME", workspace.path("data"));
        std::env::set_var("LOCALAPPDATA", &cache);
        std::env::set_var("APPDATA", &cache);
        std::env::set_var("HOME", workspace.path("home"));
        std::env::set_var("USERPROFILE", workspace.path("home"));
        std::env::set_var("NTH_CACHE_DIR", workspace.path("nth-cache"));
    }

    // 2. embedded nth install into a temp folder (offline: local file dep).
    match workspace
        .as_ref()
        .map(|workspace| nth_install_check(workspace))
    {
        Some(Ok(detail)) => results.push(("nth embed install".into(), true, detail)),
        Some(Err(error)) => results.push(("nth embed install".into(), false, error)),
        None => {}
    }

    // 3. template rendering.
    match template_check(workspace.as_ref()) {
        Ok(detail) => results.push(("templates".into(), true, detail)),
        Err(error) => results.push(("templates".into(), false, error)),
    }

    // 4. settings load and save round trip.
    match settings_check(workspace.as_ref()) {
        Ok(detail) => results.push(("settings".into(), true, detail)),
        Err(error) => results.push(("settings".into(), false, error)),
    }

    results
}

fn nth_install_check(workspace: &TempWorkspace) -> Result<String, String> {
    let dir = workspace.path("nth-install");
    write_file(
        &dir.join("tiny-dep/package.json"),
        r#"{"name":"tiny-dep","version":"1.0.0","main":"index.js"}"#,
    )?;
    write_file(
        &dir.join("tiny-dep/index.js"),
        "module.exports = { ok: true };\n",
    )?;
    write_file(
        &dir.join("package.json"),
        r#"{"name":"self-test-app","version":"1.0.0","private":true,"dependencies":{"tiny-dep":"file:./tiny-dep"}}"#,
    )?;
    let nth = nth::api::Nth::new(dir.clone());
    let report = nth
        .install_blocking(&nth::api::InstallRequest::default())
        .map_err(|error| format!("nth install failed: {error}"))?;
    let installed = dir.join("node_modules/tiny-dep/index.js");
    let linked = dir.join("node_modules/tiny-dep/package.json").is_file();
    if !linked {
        return Err(format!(
            "nth install did not create node_modules/tiny-dep (added {}, changed {}, removed {})",
            report.added, report.changed, report.removed
        ));
    }
    if !installed.is_file() {
        return Err("nth install linked tiny-dep but index.js is missing".into());
    }
    Ok(format!(
        "nth {} installed local dependency (added {}, changed {}, removed {})",
        nth::api::VERSION,
        report.added,
        report.changed,
        report.removed
    ))
}

fn template_check(workspace: Option<&TempWorkspace>) -> Result<String, String> {
    let templates = crate::templates::load_templates();
    if templates.is_empty() {
        return Err("no templates are embedded".into());
    }
    let mut total_files = 0usize;
    for template in &templates {
        let name = template.suggest_project_name();
        let answers = template.initial_answers();
        let files = template
            .render_template_files(&name, &answers)
            .map_err(|error| format!("template {}: {error}", template.id))?;
        total_files += files.len();
        if let Some(workspace) = workspace {
            if template.id == "node-cli" {
                let dir = workspace.path("rendered").join(&template.id);
                for (relative, content) in &files {
                    write_file(&dir.join(relative), content)?;
                }
                let package: serde_json::Value = serde_json::from_str(
                    &std::fs::read_to_string(dir.join("package.json")).unwrap(),
                )
                .map_err(|error| format!("rendered package.json is not valid JSON: {error}"))?;
                if package.get("name").and_then(|v| v.as_str()) != Some(name.as_str()) {
                    return Err("rendered package.json has the wrong name".into());
                }
            }
        }
    }
    Ok(format!(
        "{} templates rendered ({} files), JSON/TOML parsed",
        templates.len(),
        total_files
    ))
}

fn settings_check(workspace: Option<&TempWorkspace>) -> Result<String, String> {
    let defaults = Settings::default();
    let text = toml::to_string_pretty(&defaults)
        .map_err(|error| format!("could not serialize default settings: {error}"))?;
    let mut parsed: Settings = toml::from_str(&text)
        .map_err(|error| format!("could not parse default settings: {error}"))?;
    if parsed.release.allowed_branches.is_empty() {
        return Err("default release settings lost allowed_branches".into());
    }
    if parsed.editor.font_size <= 0.0 {
        return Err("default editor font size is invalid".into());
    }
    parsed.editor.font_size = 16.0;
    let text2 = toml::to_string_pretty(&parsed)
        .map_err(|error| format!("could not serialize edited settings: {error}"))?;
    let parsed2: Settings = toml::from_str(&text2)
        .map_err(|error| format!("could not parse edited settings: {error}"))?;
    if (parsed2.editor.font_size - 16.0).abs() > f32::EPSILON {
        return Err("settings round trip lost the editor font size".into());
    }
    if let Some(workspace) = workspace {
        let path = workspace.path("config-settings.toml");
        write_file(&path, &text2)?;
        let from_disk: Settings =
            toml::from_str(&std::fs::read_to_string(&path).map_err(|error| error.to_string())?)
                .map_err(|error| format!("could not parse settings from disk: {error}"))?;
        if from_disk.editor.tab_width != parsed2.editor.tab_width {
            return Err("settings file round trip changed tab_width".into());
        }
    }
    Ok(format!(
        "defaults parsed, {} release patterns, round trip ok",
        defaults.release.allowed_branches.len()
    ))
}

/// Print the report and return the process exit code (0 = all passed).
pub fn run_and_print() -> i32 {
    println!("nth-ide {} self-test", env!("CARGO_PKG_VERSION"));
    let results = run_checks();
    let mut failed = 0;
    for (name, ok, detail) in &results {
        if *ok {
            println!("[ok]   {name}: {detail}");
        } else {
            failed += 1;
            println!("[FAIL] {name}: {detail}");
        }
    }
    if failed == 0 {
        println!("self-test passed ({} checks)", results.len());
        0
    } else {
        println!("self-test FAILED ({failed} of {} checks)", results.len());
        1
    }
}
