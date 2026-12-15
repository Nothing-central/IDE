//! Port of `lib/commands/config.js`.
//!
//! FLAG (`@npmcli/package-json`): the `publishConfig` section of `config list`
//! reads the local package through `pkgJson.normalize`. That crate is not
//! ported, so the section is omitted (a package that has `publishConfig` sees
//! the rest of the list unchanged).
//!
//! FLAG (`localeCompare`): JS sorts with `@isaacs/string-locale-compare('en')`.
//! The port uses Rust's byte-wise `sort`, which matches for the ASCII config
//! keys npm uses and can differ for non-ASCII keys.

use crate::base_cmd::BaseCommand;
use crate::npm::{Npm, NpmError};
use libnthconfig::definitions::DefinitionSet;
use libnthconfig::{ini, AuthProblem, ConfigData, Value};
use libnthproclog::{input, log, output};
use std::io::Write;
use std::path::PathBuf;

pub const COMMAND: BaseCommand = BaseCommand {
    name: "config",
    description: "Manage the npm configuration files",
    usage: &[
        "set <key>=<value> [<key>=<value> ...]",
        "get [<key> [<key> ...]]",
        "delete <key> [<key> ...]",
        "list [--json]",
        "edit",
        "fix",
    ],
    params: &["json", "global", "editor", "location", "long"],
    skip_config_validation: true,
};

/// These are the config values to swap with "protected". They are distinct
/// from nerf darts, which validate `config set`: an old invalid entry in a
/// file is still protected when listing.
const PROTECTED: [&str; 7] = [
    "auth",
    "authToken",
    "certfile",
    "email",
    "keyfile",
    "password",
    "username",
];

pub async fn exec(npm: &mut Npm, args: &[String]) -> Result<(), NpmError> {
    let action = args.first().map(String::as_str).unwrap_or("");
    let rest = args.get(1..).unwrap_or(&[]);
    match action {
        "set" => set(npm, rest),
        "get" => get(npm, rest),
        "delete" | "rm" | "del" => del(npm, rest),
        "list" | "ls" => {
            if npm.flat_options()["json"].as_bool().unwrap_or(false) {
                list_json(npm);
                Ok(())
            } else {
                list(npm)
            }
        }
        "edit" => edit(npm),
        "fix" => fix(npm),
        _ => Err(COMMAND.usage_error("")),
    }
}

/// `keyValues(args)`
fn key_values(args: &[String]) -> Vec<(String, String)> {
    let mut kv = Vec::new();
    let mut i = 0;
    while i < args.len() {
        let arg = &args[i];
        let mut parts = arg.split('=');
        let key = parts.next().unwrap_or("").to_string();
        let value = match parts.next() {
            Some(first) => {
                let mut rest = vec![first.to_string()];
                rest.extend(parts.map(str::to_string));
                rest.join("=")
            }
            None if i < args.len() - 1 => {
                i += 1;
                args[i].clone()
            }
            None => String::new(),
        };
        kv.push((key.trim().to_string(), value.trim().to_string()));
        i += 1;
    }
    kv
}

fn is_protected(key: &str) -> bool {
    if key.starts_with('_') || PROTECTED.contains(&key) {
        return true;
    }
    if key.starts_with("//") {
        if key.contains(":_") {
            return true;
        }
        for p in PROTECTED {
            if key.ends_with(&format!(":{p}")) || key.ends_with(&format!(":_ {p}")) {
                return true;
            }
        }
    }
    false
}

fn js_string(value: &Value) -> String {
    value.js_string()
}

fn is_private(key: &str, value: &Value) -> bool {
    is_protected(key) || libnthredact::redact(&js_string(value)) != js_string(value)
}

fn display_var(key: &str, value: &Value) -> String {
    if is_protected(key) {
        format!("{key} = (protected)")
    } else {
        format!(
            "{key} = {}",
            serde_json::to_string(&libnthredact::redact(&js_string(value))).unwrap_or_default()
        )
    }
}

fn location(npm: &mut Npm) -> String {
    npm.flat_options()
        .get("location")
        .and_then(Value::as_str)
        .unwrap_or("user")
        .to_string()
}

fn set(npm: &mut Npm, args: &[String]) -> Result<(), NpmError> {
    if args.is_empty() {
        return Err(COMMAND.usage_error(""));
    }

    let where_ = location(npm);
    for (key, val) in key_values(args) {
        log::info(vec!["config".to_string(), format!("set {key} {val}")]);
        let base_key = key.split(':').last().unwrap_or_default().to_string();
        let definitions = libnthconfig::definitions::definitions();
        let Some(definition) = definitions.get(&base_key) else {
            if !DefinitionSet::nerf_darts().contains(&base_key.as_str()) {
                return Err(NpmError::general(format!(
                    "`{base_key}` is not a valid npm option"
                )));
            }
            continue;
        };
        if let Some(deprecated) = &definition.deprecated {
            return Err(NpmError::general(format!(
                "The `{base_key}` option is deprecated, and cannot be set in this way{deprecated}"
            )));
        }
        if val.is_empty() {
            npm.config.delete(&key, &where_);
        } else {
            npm.config.set(&key, Value::String(val), &where_);
        }
        match npm.config.validate(Some(&where_)) {
            Ok(true) => {}
            Ok(false) => log::warn(vec![
                "config".to_string(),
                "omitting invalid config values".to_string(),
            ]),
            Err(_) => log::warn(vec![
                "config".to_string(),
                "omitting invalid config values".to_string(),
            ]),
        }
    }

    npm.config
        .save(&where_)
        .map_err(|e| NpmError::general(e.to_string()))
}

fn get(npm: &mut Npm, keys: &[String]) -> Result<(), NpmError> {
    if keys.is_empty() {
        return list(npm);
    }

    let mut out = Vec::new();
    for key in keys {
        let value = npm.config.get(key);
        if is_private(key, &value) {
            return Err(NpmError::general(format!(
                "The {key} option is protected, and cannot be retrieved in this way"
            )));
        }
        let prefix = if keys.len() > 1 {
            format!("{key}=")
        } else {
            String::new()
        };
        out.push(format!("{prefix}{}", js_string(&value)));
    }
    output::standard(out.join("\n"));
    Ok(())
}

fn del(npm: &mut Npm, keys: &[String]) -> Result<(), NpmError> {
    if keys.is_empty() {
        return Err(COMMAND.usage_error(""));
    }
    let where_ = location(npm);
    for key in keys {
        npm.config.delete(key, &where_);
    }
    npm.config
        .save(&where_)
        .map_err(|e| NpmError::general(e.to_string()))
}

fn edit(npm: &mut Npm) -> Result<(), NpmError> {
    let editor = npm
        .flat_options()
        .get("editor")
        .and_then(Value::as_str)
        .unwrap_or("vi")
        .to_string();
    let where_ = location(npm);
    let file = npm
        .config
        .data()
        .get(&where_)
        .and_then(ConfigData::source)
        .map(PathBuf::from)
        .ok_or_else(|| NpmError::general(format!("no config file for {where_} config")))?;

    npm.config
        .save(&where_)
        .map_err(|e| NpmError::general(e.to_string()))?;

    let data = std::fs::read_to_string(&file)
        .unwrap_or_default()
        .replace("\r\n", "\n");

    let definitions = libnthconfig::definitions::definitions();
    let mut def_data = String::new();
    for definition in definitions.iter() {
        let mut object = libnthconfig::Map::new();
        object.insert(definition.key.clone(), definition.default.clone());
        let mut text = ini::stringify(&object);
        text = text.replace("\r\n", "\n");
        if let Some(stripped) = text.strip_suffix('\n') {
            text = stripped.to_string();
        }
        let commented = text
            .lines()
            .map(|line| format!("; {line}"))
            .collect::<Vec<_>>()
            .join("\n");
        def_data.push('\n');
        def_data.push_str(&commented);
    }

    let mut sorted: Vec<&str> = data.lines().collect();
    sorted.sort();
    let data_sorted = sorted.join("\n").trim().to_string();

    let tmp_data = format!(
        ";;;;\n; npm {where_}config file: {}\n; this is a simple ini-formatted file\n; lines that start with semi-colons are comments\n; run `npm help 7 config` for documentation of the various options\n;\n; Configs like `@scope:registry` map a scope to a given registry url.\n;\n; Configs like `//<hostname>/:_authToken` are auth that is restricted\n; to the registry host specified.\n\n{data_sorted}\n\n;;;;\n; all available options shown below with default values\n;;;;\n\n{def_data}\n",
        file.display()
    )
    .replace('\n', "\n");

    if let Some(parent) = file.parent() {
        std::fs::create_dir_all(parent).map_err(|e| NpmError::general(e.to_string()))?;
    }
    std::fs::write(&file, tmp_data).map_err(|e| NpmError::general(e.to_string()))?;

    input::start(());
    let mut parts = editor.split_whitespace();
    let bin = parts.next().unwrap_or("vi");
    let status = std::process::Command::new(bin)
        .args(parts)
        .arg(&file)
        .status()
        .map_err(|e| NpmError::general(e.to_string()))?;
    input::end(());
    if !status.success() {
        return Err(NpmError::general(format!(
            "editor process exited with code: {}",
            status.code().unwrap_or(1)
        )));
    }
    Ok(())
}

fn fix(npm: &mut Npm) -> Result<(), NpmError> {
    let problems: Vec<AuthProblem> = match npm.config.validate(None) {
        Ok(_) => return Ok(()),
        Err(err) => {
            if err.message.is_empty() {
                return Ok(());
            }
            err.problems
        }
    };

    let filtered: Option<Vec<AuthProblem>> = if npm.config.is_default("location") {
        None
    } else {
        let where_ = location(npm);
        Some(
            problems
                .iter()
                .filter(|p| p.where_ == where_)
                .cloned()
                .collect(),
        )
    };
    let problems = filtered.unwrap_or(problems);

    npm.config
        .repair(Some(problems.clone()))
        .map_err(|e| NpmError::general(e.message))?;

    let mut locations = Vec::new();
    output::standard("The following configuration problems have been repaired:\n");
    let summary = problems
        .iter()
        .map(|problem| match problem.action {
            libnthconfig::AuthAction::Rename => {
                locations.push(problem.where_.clone());
                format!(
                    "~ `{}` renamed to `{}` in {} config",
                    problem.from.as_deref().unwrap_or(&problem.key),
                    problem.to.as_deref().unwrap_or(""),
                    problem.where_
                )
            }
            libnthconfig::AuthAction::Delete => {
                locations.push(problem.where_.clone());
                format!("- `{}` deleted from {} config", problem.key, problem.where_)
            }
        })
        .collect::<Vec<_>>()
        .join("\n");
    output::standard(summary);

    for location in locations {
        npm.config
            .save(&location)
            .map_err(|e| NpmError::general(e.to_string()))?;
    }
    Ok(())
}

fn list(npm: &mut Npm) -> Result<(), NpmError> {
    let long = npm.config.get("long").as_bool().unwrap_or(false);
    let mut msg: Vec<String> = Vec::new();

    for (where_, layer) in npm.config.data() {
        if where_ == "default" && !long {
            continue;
        }
        let mut entries: Vec<(&String, &Value)> = layer.data().iter().collect();
        if entries.is_empty() {
            continue;
        }
        entries.sort_by(|a, b| a.0.cmp(b.0));

        msg.push(format!(
            "; \"{where_}\" config from {}",
            layer.source().unwrap_or("")
        ));
        msg.push(String::new());
        for (k, v) in entries {
            let display = display_var(k, v);
            let src = npm.config.find(k).unwrap_or_default();
            if src == *where_ {
                msg.push(display);
            } else {
                msg.push(format!("; {display} ; overridden by {src}"));
            }
        }
        msg.push(String::new());
    }

    if !long {
        let mut env_vars = Vec::new();
        let proxy_env = DefinitionSet::proxy_env();
        let mut found = std::collections::BTreeSet::new();
        for (key, value) in std::env::vars() {
            let lower = key.to_lowercase();
            if proxy_env.contains(&lower.as_str()) && found.insert(lower) {
                env_vars.push(format!(
                    "; {key} = {}",
                    serde_json::to_string(&value).unwrap_or_default()
                ));
            }
        }
        if !env_vars.is_empty() {
            msg.push("; environment-related config".to_string());
            msg.push(String::new());
            msg.extend(env_vars);
            msg.push(String::new());
        }

        msg.push(format!(
            "; node bin location = {}",
            std::env::current_exe()
                .map(|p| p.to_string_lossy().into_owned())
                .unwrap_or_default()
        ));
        msg.push(format!(
            "; node version = {}",
            std::env::var("NTH_PROCESS_VERSION").unwrap_or_else(|_| "v0.0.0".into())
        ));
        msg.push(format!(
            "; npm local prefix = {}",
            npm.local_prefix().display()
        ));
        msg.push(format!("; npm version = {}", npm.version()));
        msg.push(format!(
            "; cwd = {}",
            std::env::current_dir()
                .map(|p| p.to_string_lossy().into_owned())
                .unwrap_or_default()
        ));
        msg.push(format!(
            "; HOME = {}",
            std::env::var("HOME").unwrap_or_default()
        ));
        msg.push("; Run `npm config ls -l` to show all defaults.".to_string());
        msg.push(String::new());
    }
    // FLAG: publishConfig section omitted (needs @npmcli/package-json).

    output::standard(msg.join("\n").trim().to_string());
    let _ = std::io::stdout().flush();
    Ok(())
}

fn list_json(npm: &mut Npm) {
    let mut public_conf = serde_json::Map::new();
    let keys: Vec<String> = npm
        .config
        .list()
        .first()
        .map(|(_, layer)| layer.data().keys().cloned().collect())
        .unwrap_or_default();
    for key in keys {
        let value = npm.config.get(&key);
        if is_private(&key, &value) {
            continue;
        }
        let json = serde_json::from_str(&value.json_string()).unwrap_or(serde_json::Value::Null);
        public_conf.insert(key, json);
    }
    libnthproclog::output::buffer_json(serde_json::Value::Object(public_conf), Default::default());
}
