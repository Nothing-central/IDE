//! Port of `lib/commands/exec.js` (the part `npx` needs).
//!
//! FLAG: this is not a full port of `libnpmexec`. The port covers the common
//! npx paths: a binary in the project `node_modules/.bin`, a `bin` entry in the
//! project `package.json`, a global bin, `--call`/`-c` shell commands, and
//! installing `--package`/`-p` specs (or the command's own package) into the
//! `_npx` cache before running their bin. Workspaces and the allow-scripts
//! policy are not ported. A package that needs an install asks first, like
//! npx: `--yes` installs without a prompt, `--no` cancels, and a
//! non-interactive process refuses unless `--yes` is set.

use crate::api::{InstallRequest, Nth};
use crate::base_cmd::BaseCommand;
use crate::npm::{Npm, NpmError};
use libnthconfig::Value as ConfigValue;
use libnthpacote::fetcher::Opts as PacoteOpts;
use serde_json::Value;
use std::collections::hash_map::DefaultHasher;
use std::fmt::Write as _;
use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};
use std::process::Command;

pub const COMMAND: BaseCommand = BaseCommand {
    name: "exec",
    description: "Run a command from a local or remote package",
    usage: &[
        "-- <pkg>[@<version>] [args...]",
        "--package=<pkg>[@<version>] -- <cmd> [args...]",
        "-c '<cmd> [args...]'",
    ],
    params: &[
        "package",
        "call",
        "yes",
        "workspace",
        "workspaces",
        "include-workspace-root",
        "allow-scripts",
        "strict-allow-scripts",
        "dangerously-allow-all-scripts",
    ],
    skip_config_validation: false,
};

pub async fn exec(npm: &mut Npm, args: &[String]) -> Result<(), NpmError> {
    // npx puts `--` in front of the first positional argument.
    let args: Vec<String> = args
        .iter()
        .filter(|arg| arg.as_str() != "--")
        .cloned()
        .collect();

    let where_ = npm.local_prefix();
    let run_path = std::env::current_dir().unwrap_or_else(|_| where_.clone());
    let call = match npm.config.get("call") {
        ConfigValue::String(call) if !call.is_empty() => Some(call),
        _ => None,
    };
    if call.is_some() && !args.is_empty() {
        return Err(COMMAND.usage_error(""));
    }
    let mut packages = package_list(&npm.config.get("package"));

    let mut dirs = vec![where_.join("node_modules").join(".bin")];
    dirs.push(npm.global_bin());

    if let Some(call) = call {
        return run_shell(&call, &dirs, &run_path);
    }
    let Some(command) = args.first().cloned() else {
        return Err(COMMAND.usage_error(""));
    };

    if let Some(bin) = find_bin(&dirs, &command) {
        return run_bin(&bin, &args[1..], &dirs, &run_path);
    }
    if let Some(bin) = project_bin(&where_, &command) {
        return run_bin(&bin, &args[1..], &dirs, &run_path);
    }

    // `--yes` installs without asking, `--no` / `--no-install` cancels, and no
    // flag means ask. `libnpmexec` prompts only when a package is missing.
    let yes = match npm.config.get("yes") {
        ConfigValue::Bool(true) => Some(true),
        ConfigValue::Bool(false) => Some(false),
        _ => None,
    };

    if packages.is_empty() {
        packages.push(package_spec(&command));
    }
    confirm_install(&packages, yes)?;
    let install_dir = exec_cache_dir(&npm.cache(), &packages);
    install(&install_dir, &packages, npm).await?;

    let dirs = vec![
        install_dir.join("node_modules").join(".bin"),
        npm.global_bin(),
    ];
    match find_bin(&dirs, &command).or_else(|| find_any_bin(&dirs[0], &command)) {
        Some(bin) => run_bin(&bin, &args[1..], &dirs, &run_path),
        None => Err(NpmError::coded(
            "could not determine executable to run",
            "ENOEXEC",
        )),
    }
}

/// Ask before fetching a package, like `libnpmexec`.
///
/// `--yes` skips the prompt, `--no` cancels, and a process without a terminal
/// refuses instead of installing without an answer.
fn confirm_install(packages: &[String], yes: Option<bool>) -> Result<(), NpmError> {
    confirm_install_with(packages, yes, stdin_is_tty(), |prompt| {
        use std::io::Write as _;
        eprint!("{prompt}");
        let _ = std::io::stderr().flush();
        let mut answer = String::new();
        std::io::stdin().read_line(&mut answer)?;
        Ok(answer)
    })
}

fn confirm_install_with<F>(
    packages: &[String],
    yes: Option<bool>,
    is_tty: bool,
    mut read_line: F,
) -> Result<(), NpmError>
where
    F: FnMut(&str) -> std::io::Result<String>,
{
    match yes {
        Some(true) => return Ok(()),
        Some(false) => {
            return Err(NpmError::general(format!(
                "npx canceled due to missing packages and no YES option: {}",
                serde_json::to_string(packages).unwrap_or_default()
            )))
        }
        None => {}
    }

    if !is_tty {
        return Err(NpmError::general(format!(
            "The following package{} not installed: {}\nRe-run with --yes to install {}. nth cannot ask for confirmation because standard input is not a terminal.",
            if packages.len() == 1 { " is" } else { "s are" },
            packages.join(", "),
            if packages.len() == 1 { "it" } else { "them" }
        )));
    }

    let prompt = format!(
        "Need to install the following packages:\n{}\nOk to proceed? (y) ",
        packages.join("\n")
    );
    let answer = read_line(&prompt).map_err(|error| NpmError::general(error.to_string()))?;
    let answer = answer.trim().to_lowercase();
    if answer.chars().next() != Some('y') {
        return Err(NpmError::general("canceled"));
    }
    Ok(())
}

fn stdin_is_tty() -> bool {
    unsafe { libc::isatty(0) == 1 }
}

/// `['a', 'b']` or a single string, from `--package`.
fn package_list(value: &ConfigValue) -> Vec<String> {
    match value {
        ConfigValue::String(items) => items
            .split(',')
            .map(str::trim)
            .filter(|item| !item.is_empty())
            .map(str::to_owned)
            .collect(),
        ConfigValue::List(items) => items
            .iter()
            .filter_map(ConfigValue::as_str)
            .map(str::to_owned)
            .collect(),
        _ => Vec::new(),
    }
}

/// `npx elsewhere`: the package name part of `name@version`.
fn package_spec(command: &str) -> String {
    if command.starts_with('@') {
        // `@scope/name@version` — keep everything up to the last `@`.
        match command.rfind('/') {
            Some(slash) => match command[slash..].find('@') {
                Some(at) => command[..slash + at].to_string(),
                None => command.to_string(),
            },
            None => command.to_string(),
        }
    } else {
        command.split('@').next().unwrap_or(command).to_string()
    }
}

/// A stable directory per package set, like npm's `_npx/<hash>`.
fn exec_cache_dir(cache: &Path, packages: &[String]) -> PathBuf {
    let mut sorted = packages.to_vec();
    sorted.sort();
    let mut hasher = DefaultHasher::new();
    sorted.hash(&mut hasher);
    let mut hash = String::new();
    let _ = write!(hash, "{:016x}", hasher.finish());
    cache.join("_npx").join(hash)
}

async fn install(dir: &Path, packages: &[String], npm: &mut Npm) -> Result<(), NpmError> {
    std::fs::create_dir_all(dir).map_err(|error| NpmError::general(error.to_string()))?;
    let manifest = dir.join("package.json");
    if !manifest.exists() {
        std::fs::write(
            &manifest,
            r#"{"name":"npx","version":"0.0.0","private":true}"#,
        )
        .map_err(|error| NpmError::general(error.to_string()))?;
    }

    let fetch = npm.fetch_options();
    let pacote = PacoteOpts {
        cache: npm.cache(),
        registry: fetch.registry.clone(),
        ignore_scripts: false,
        foreground_scripts: true,
        prefix: Some(dir.to_path_buf()),
        fetch,
        ..PacoteOpts::default()
    };
    let request = InstallRequest {
        specs: packages.to_vec(),
        save: false,
        ..InstallRequest::default()
    };
    Nth::new(dir)
        .with_pacote_options(pacote)
        .install(&request)
        .await
        .map(|_| ())
        .map_err(|error| NpmError::general(error.to_string()))
}

/// The first executable named `name` in `dirs`.
fn find_bin(dirs: &[PathBuf], name: &str) -> Option<PathBuf> {
    for dir in dirs {
        for candidate in bin_candidates(dir, name) {
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }
    None
}

/// Any executable in `dir` whose name starts with `name`, for scoped packages
/// where the bin name differs from the package name.
fn find_any_bin(dir: &Path, name: &str) -> Option<PathBuf> {
    let short = name.rsplit('/').next().unwrap_or(name);
    let entries = std::fs::read_dir(dir).ok()?;
    let mut files: Vec<PathBuf> = entries
        .flatten()
        .map(|entry| entry.path())
        .filter(|file| file.is_file())
        .collect();
    if cfg!(windows) {
        files.sort_by_key(|file| {
            let ext = file
                .extension()
                .and_then(|ext| ext.to_str())
                .map(str::to_ascii_lowercase);
            match ext.as_deref() {
                Some("cmd") => 0,
                Some("exe") => 1,
                Some("bat") => 2,
                Some("ps1") => 3,
                _ => 4,
            }
        });
    }
    for file in files {
        let stem = file.file_name()?.to_string_lossy();
        if stem == short || stem.split('.').next() == Some(short) {
            return Some(file);
        }
    }
    None
}

fn bin_candidates(dir: &Path, name: &str) -> Vec<PathBuf> {
    if cfg!(windows) {
        let mut candidates: Vec<PathBuf> = ["cmd", "exe", "bat", "ps1"]
            .into_iter()
            .map(|extension| dir.join(format!("{name}.{extension}")))
            .collect();
        // The extensionless file is the shell shim; prefer the Windows shims.
        candidates.push(dir.join(name));
        return candidates;
    }
    vec![dir.join(name)]
}

/// A `bin` entry in the project's own `package.json`.
fn project_bin(where_: &Path, name: &str) -> Option<PathBuf> {
    let package: Value =
        serde_json::from_str(&std::fs::read_to_string(where_.join("package.json")).ok()?).ok()?;
    let bin = package.get("bin")?;
    let path = match bin {
        Value::String(path) => {
            let package_name = package.get("name").and_then(Value::as_str)?;
            let short = package_name.rsplit('/').next().unwrap_or(package_name);
            if short == name {
                path
            } else {
                return None;
            }
        }
        Value::Object(map) => map.get(name)?.as_str()?,
        _ => return None,
    };
    let path = where_.join(path);
    path.is_file().then_some(path)
}

fn run_bin(bin: &Path, args: &[String], dirs: &[PathBuf], cwd: &Path) -> Result<(), NpmError> {
    let extension = bin
        .extension()
        .and_then(|ext| ext.to_str())
        .unwrap_or_default();
    let mut command = if cfg!(windows)
        && (extension.eq_ignore_ascii_case("cmd") || extension.eq_ignore_ascii_case("bat"))
    {
        let mut command = Command::new("cmd");
        command.arg("/C").arg(bin);
        command
    } else if cfg!(windows) && extension.eq_ignore_ascii_case("ps1") {
        let mut command = Command::new("powershell");
        command
            .args(["-NoProfile", "-ExecutionPolicy", "Bypass", "-File"])
            .arg(bin);
        command
    } else {
        Command::new(bin)
    };
    command.args(args).current_dir(cwd);
    command.env("PATH", path_value(dirs));
    finish(command)
}

fn run_shell(call: &str, dirs: &[PathBuf], cwd: &Path) -> Result<(), NpmError> {
    let shell = std::env::var("SHELL").unwrap_or_else(|_| "sh".to_string());
    let mut command = Command::new(shell);
    command.arg("-c").arg(call).current_dir(cwd);
    command.env("PATH", path_value(dirs));
    finish(command)
}

fn path_value(dirs: &[PathBuf]) -> String {
    let mut parts: Vec<String> = dirs
        .iter()
        .map(|dir| dir.to_string_lossy().into_owned())
        .collect();
    if let Ok(path) = std::env::var("PATH") {
        parts.push(path);
    }
    parts.join(if cfg!(windows) { ";" } else { ":" })
}

/// Run to completion. A nonzero child exit becomes an error with that code, so
/// `nth` exits with the same code as the command it ran.
fn finish(mut command: Command) -> Result<(), NpmError> {
    let status = command
        .status()
        .map_err(|error| NpmError::general(error.to_string()))?;
    if status.success() {
        return Ok(());
    }
    let code = status.code().unwrap_or(1);
    let mut error = NpmError::new(String::new(), None, crate::npm::NpmErrorKind::General);
    error.exit_code = Some(code);
    error.suppress_error = true;
    Err(error)
}

#[cfg(test)]
mod tests {
    use super::confirm_install_with;

    fn packages() -> Vec<String> {
        vec!["cowsay@1.6.0".to_string()]
    }

    #[test]
    fn yes_flag_skips_the_prompt() {
        let mut prompted = false;
        confirm_install_with(&packages(), Some(true), true, |_| {
            prompted = true;
            Ok("n\n".to_string())
        })
        .unwrap();
        assert!(!prompted);
    }

    #[test]
    fn no_flag_refuses_without_prompting() {
        let error = confirm_install_with(&packages(), Some(false), true, |_| {
            panic!("must not prompt with --no")
        })
        .unwrap_err();
        assert!(error.message.contains("no YES option"));
    }

    #[test]
    fn non_interactive_without_yes_refuses_and_mentions_yes() {
        let error = confirm_install_with(&packages(), None, false, |_| {
            panic!("must not prompt without a terminal")
        })
        .unwrap_err();
        assert!(error.message.contains("not installed"));
        assert!(error.message.contains("--yes"));
    }

    #[test]
    fn npx_cache_dir_is_under_the_cache_dir() {
        let dir = tempfile::tempdir().unwrap();
        let cache = dir.path().join("cache");
        let path = super::exec_cache_dir(&cache, &["cowsay@1.6.0".to_string()]);
        assert_eq!(path.parent(), Some(cache.join("_npx").as_path()));
        assert!(path.file_name().is_some());
    }

    #[test]
    fn interactive_prompt_accepts_y_and_refuses_n() {
        let mut prompt = String::new();
        confirm_install_with(&packages(), None, true, |text| {
            prompt = text.to_string();
            Ok("y\n".to_string())
        })
        .unwrap();
        assert!(prompt.contains("Ok to proceed? (y)"), "prompt: {prompt}");

        let error =
            confirm_install_with(&packages(), None, true, |_| Ok("n\n".to_string())).unwrap_err();
        assert_eq!(error.message, "canceled");
    }
}
