//! Port of `lib/commands/install.js`.
//!
//! The install pass itself lives in `nth::api` so the same code serves the CLI
//! and embedders. This file keeps the npm command behavior: config reads, the
//! diff and summary output, and `--json`.
//!
//! FLAG: global installs, workspaces, audit and `reify-finish`'s allow-scripts
//! checks are not ported. The diff summary mirrors `reify-output.js`, but the
//! funding and audit lines are omitted because those modules are not ported.

use crate::api::{ChangeAction, InstallReport, InstallRequest, Nth};
use crate::base_cmd::BaseCommand;
use crate::npm::{Npm, NpmError};
use libntharborist::{SaveType, DEFAULT_LOCKFILE_VERSION};
use libnthconfig::Value as ConfigValue;
use libnthpacote::fetcher::Opts as PacoteOpts;
use libnthproclog::{log, output};
use serde_json::{Map, Value};
use std::time::{Duration, Instant};

pub const COMMAND: BaseCommand = BaseCommand {
    name: "install",
    description: "Install a package",
    usage: &["[<package-spec> ...]"],
    params: &[
        "save",
        "save-exact",
        "save-prefix",
        "save-dev",
        "save-optional",
        "save-peer",
        "save-prod",
        "save-bundle",
        "global",
        "install-strategy",
        "legacy-bundling",
        "global-style",
        "omit",
        "include",
        "strict-peer-deps",
        "prefer-dedupe",
        "package-lock",
        "package-lock-only",
        "lockfile-version",
        "foreground-scripts",
        "ignore-scripts",
        "audit",
        "before",
        "min-release-age",
        "min-release-age-exclude",
        "bin-links",
        "fund",
        "dry-run",
        "cpu",
        "os",
        "libc",
        "workspace",
        "workspaces",
        "include-workspace-root",
        "force",
        "registry",
        "tag",
        "access",
        "long",
    ],
    skip_config_validation: false,
};

fn bool_opt(val: &ConfigValue) -> bool {
    matches!(val, ConfigValue::Bool(true))
}

fn str_opt(val: &ConfigValue) -> Option<String> {
    match val {
        ConfigValue::String(s) if !s.is_empty() => Some(s.clone()),
        _ => None,
    }
}

pub async fn exec(npm: &mut Npm, args: &[String]) -> Result<(), NpmError> {
    let started = Instant::now();
    if npm.global() {
        return Err(NpmError::coded(
            "Global installs are not ported yet. Run `nth install` in a project directory.",
            "ENOTPORTED",
        ));
    }
    let where_ = npm.local_prefix();

    let ignore_scripts = bool_opt(&npm.config.get("ignore-scripts"));
    let foreground_scripts = if npm.config.is_default("foreground-scripts") {
        true
    } else {
        bool_opt(&npm.config.get("foreground-scripts"))
    };
    let dry_run = bool_opt(&npm.config.get("dry-run"));
    let package_lock_only = bool_opt(&npm.config.get("package-lock-only"));
    let save = !matches!(npm.config.get("save"), ConfigValue::Bool(false));
    let save_exact = bool_opt(&npm.config.get("save-exact"));
    let save_prefix = str_opt(&npm.config.get("save-prefix")).unwrap_or_else(|| "^".to_string());
    let save_dev = bool_opt(&npm.config.get("save-dev"));
    let save_optional = bool_opt(&npm.config.get("save-optional"));
    let save_peer = bool_opt(&npm.config.get("save-peer"));
    let save_prod = bool_opt(&npm.config.get("save-prod"));
    let save_type = if save_prod {
        SaveType::Prod
    } else if save_peer && save_optional {
        SaveType::PeerOptional
    } else if save_peer {
        SaveType::Peer
    } else if save_optional {
        SaveType::Optional
    } else if save_dev {
        SaveType::Dev
    } else {
        SaveType::Infer
    };
    let bin_links = !matches!(npm.config.get("bin-links"), ConfigValue::Bool(false));
    let package_lock = !matches!(npm.config.get("package-lock"), ConfigValue::Bool(false));
    let lockfile_version = npm
        .config
        .get("lockfile-version")
        .as_f64()
        .filter(|version| *version >= 1.0)
        .map(|version| version as u64)
        .unwrap_or(DEFAULT_LOCKFILE_VERSION);
    let json = bool_opt(&npm.config.get("json"));
    let long = bool_opt(&npm.config.get("long"));
    let silent = npm.silent();
    let script_shell = str_opt(&npm.config.get("script-shell"));

    let fetch = npm.fetch_options();
    let cache = npm.cache();
    let local_prefix = npm.local_prefix();
    // Every config value that can change resolution is part of the ideal-tree
    // cache key. Values are sorted so the key does not depend on config order.
    let mut resolution_config: Vec<(String, String)> = Vec::new();
    for key in [
        "before",
        "tag",
        "omit",
        "include",
        "os",
        "cpu",
        "libc",
        "engine-strict",
        "legacy-peer-deps",
        "strict-peer-deps",
        "install-strategy",
        "prefer-dedupe",
        "force",
        "min-release-age",
        "min-release-age-exclude",
        "workspace",
        "workspaces",
        "include-workspace-root",
    ] {
        resolution_config.push((key.to_string(), format!("{:?}", npm.config.get(key))));
    }
    resolution_config.sort();
    let before = str_opt(&npm.config.get("before"));
    let default_tag = str_opt(&npm.config.get("tag")).unwrap_or_else(|| "latest".to_string());
    let node_version = libnthinstallchecks::node_version();
    let npm_version = node_version
        .as_ref()
        .map(|_| format!("v{}", crate::NPM_COMPAT_VERSION));
    let pacote_options = PacoteOpts {
        node_version,
        npm_version,
        engine_strict: bool_opt(&npm.config.get("engine-strict")),
        force: bool_opt(&npm.config.get("force")),
        cache,
        registry: fetch.registry.clone(),
        offline: bool_opt(&npm.config.get("offline")),
        prefer_offline: bool_opt(&npm.config.get("prefer-offline")),
        prefer_online: bool_opt(&npm.config.get("prefer-online")),
        ignore_scripts,
        foreground_scripts,
        script_shell,
        prefix: Some(local_prefix),
        before,
        default_tag,
        nth_version: Some(crate::nth_version_string()),
        resolution_config,
        fetch,
        ..PacoteOpts::default()
    };

    let request = InstallRequest {
        specs: args.to_vec(),
        save,
        save_exact,
        save_prefix,
        save_type,
        dry_run,
        package_lock_only,
        ignore_scripts,
        foreground_scripts,
        bin_links,
        save_lockfile: package_lock,
        lockfile_version,
    };

    let result = Nth::new(&where_)
        .with_pacote_options(pacote_options)
        .install(&request)
        .await
        .map_err(|error| NpmError::general(error.to_string()))?;

    if !silent {
        if (dry_run || long) && !json {
            print_diff(&result);
        }
        print_summary(&result, started.elapsed(), json);
    }

    if !args.is_empty() {
        log::verbose(vec![
            "install".to_string(),
            format!("{} package spec(s)", args.len()),
        ]);
    }
    libnthpacote::timing::print_report(started.elapsed());
    Ok(())
}

pub(crate) fn print_diff(result: &InstallReport) {
    for change in &result.changes {
        match change.action {
            ChangeAction::Add => output::standard(format!(
                "add {} {}",
                change.name,
                change.to.clone().unwrap_or_default()
            )),
            ChangeAction::Change => output::standard(format!(
                "change {} {} => {}",
                change.name,
                change.from.clone().unwrap_or_default(),
                change.to.clone().unwrap_or_default()
            )),
            ChangeAction::Remove => output::standard(format!(
                "remove {} {}",
                change.name,
                change.from.clone().unwrap_or_default()
            )),
        }
    }
}

pub(crate) fn print_summary(result: &InstallReport, elapsed: Duration, json: bool) {
    let (added, removed, changed) = (result.added, result.removed, result.changed);
    if json {
        let mut summary = Map::new();
        summary.insert("added".into(), Value::from(added));
        summary.insert("removed".into(), Value::from(removed));
        summary.insert("changed".into(), Value::from(changed));
        summary.insert("audited".into(), Value::from(0));
        summary.insert("funding".into(), Value::from(0));
        output::buffer_json(Value::Object(summary), libnthproclog::Meta::default());
        return;
    }
    let mut parts = Vec::new();
    if added == 0 && removed == 0 && changed == 0 {
        parts.push("up to date".to_string());
    } else {
        if added > 0 {
            parts.push(format!("added {added} package{}", plural(added)));
        }
        if removed > 0 {
            parts.push(format!("removed {removed} package{}", plural(removed)));
        }
        if changed > 0 {
            parts.push(format!("changed {changed} package{}", plural(changed)));
        }
    }
    output::standard(format!(
        "\n{} in {}",
        join_parts(&parts),
        format_elapsed(elapsed)
    ));
}

fn plural(count: usize) -> &'static str {
    if count == 1 {
        ""
    } else {
        "s"
    }
}

fn join_parts(parts: &[String]) -> String {
    match parts {
        [] => String::new(),
        [one] => one.clone(),
        [first, second] => format!("{first} and {second}"),
        [first, second, ..] => format!("{first}, {second}, and {}", parts[2..].join(", ")),
    }
}

fn format_elapsed(elapsed: Duration) -> String {
    if elapsed.as_secs() > 0 {
        format!("{}s", elapsed.as_secs())
    } else {
        format!("{}ms", elapsed.as_millis())
    }
}
