//! Port of `lib/commands/uninstall.js` (`npm uninstall`, `npm rm`).
//!
//! The removal pass lives in `nth::api` so the CLI and embedders share it.
//! This file keeps the npm command behavior: config reads, the "no package
//! name" error, the diff and summary output, and `--json`.
//!
//! FLAG: global installs and workspaces are not ported. `reify-finish`'s
//! allow-scripts checks and the funding/audit lines are omitted here for the
//! same reasons as `install`.

use crate::api::{Nth, UninstallRequest};
use crate::base_cmd::BaseCommand;
use crate::commands::install::{print_diff, print_summary};
use crate::npm::{Npm, NpmError};
use libntharborist::DEFAULT_LOCKFILE_VERSION;
use libnthconfig::Value as ConfigValue;
use libnthpacote::fetcher::Opts as PacoteOpts;
use libnthproclog::log;
use std::time::Instant;

pub const COMMAND: BaseCommand = BaseCommand {
    name: "uninstall",
    description: "Remove a package",
    usage: &["[<@scope>/]<pkg>..."],
    params: &[
        "save",
        "global",
        "workspace",
        "workspaces",
        "include-workspace-root",
        "install-links",
        "dry-run",
        "package-lock",
        "package-lock-only",
        "lockfile-version",
        "foreground-scripts",
        "ignore-scripts",
        "bin-links",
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
            "Global uninstalls are not ported yet. Run `nth rm` in a project directory.",
            "ENOTPORTED",
        ));
    }
    if args.is_empty() {
        return Err(COMMAND.usage_error("Must provide a package name to remove"));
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
    let local_prefix = npm.local_prefix();
    let pacote_options = PacoteOpts {
        cache: npm.cache(),
        registry: fetch.registry.clone(),
        offline: bool_opt(&npm.config.get("offline")),
        prefer_offline: bool_opt(&npm.config.get("prefer-offline")),
        prefer_online: true,
        ignore_scripts,
        foreground_scripts,
        script_shell,
        prefix: Some(local_prefix),
        fetch,
        ..PacoteOpts::default()
    };

    let request = UninstallRequest {
        names: args.to_vec(),
        save,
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
        .uninstall(&request)
        .await
        .map_err(|error| NpmError::general(error.to_string()))?;

    if !silent {
        if (dry_run || long) && !json {
            print_diff(&result);
        }
        print_summary(&result, started.elapsed(), json);
    }

    log::verbose(vec![
        "uninstall".to_string(),
        format!("{} package name(s)", args.len()),
    ]);
    Ok(())
}
