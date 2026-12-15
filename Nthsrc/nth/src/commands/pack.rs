//! Port of `lib/commands/pack.js`.

use crate::base_cmd::BaseCommand;
use crate::npm::{Npm, NpmError};
use crate::utils::tar::{get_contents, log_tar};
use libnthconfig::Value as ConfigValue;
use libnthpack::{pack, PackOpts};
use libnthpacote::fetcher::Opts as PacoteOpts;
use libnthpacote::manifest as pacote_manifest;
use libnthproclog::output;
use serde_json::Value;
use std::path::PathBuf;

pub const COMMAND: BaseCommand = BaseCommand {
    name: "pack",
    description: "Create a tarball from a package",
    usage: &["<package-spec>"],
    params: &[
        "dry-run",
        "json",
        "pack-destination",
        "workspace",
        "workspaces",
        "include-workspace-root",
        "ignore-scripts",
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
    let specs: Vec<String> = if args.is_empty() {
        vec![".".to_string()]
    } else {
        args.to_vec()
    };

    let unicode = bool_opt(&npm.config.get("unicode"));
    let json = bool_opt(&npm.config.get("json"));
    let dry_run = bool_opt(&npm.config.get("dry-run"));
    let ignore_scripts = bool_opt(&npm.config.get("ignore-scripts"));
    let foreground_scripts = if npm.config.is_default("foreground-scripts") {
        true
    } else {
        bool_opt(&npm.config.get("foreground-scripts"))
    };
    let pack_destination = str_opt(&npm.config.get("pack-destination"))
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."));
    let script_shell = str_opt(&npm.config.get("script-shell"));
    let offline = bool_opt(&npm.config.get("offline"));
    let prefer_offline = bool_opt(&npm.config.get("prefer-offline"));

    let fetch = npm.fetch_options();
    let cache = npm.cache();
    let local_prefix = npm.local_prefix();

    let mut pacote_opts = PacoteOpts {
        cache,
        registry: fetch.registry.clone(),
        prefer_offline,
        prefer_online: true,
        offline,
        ignore_scripts,
        foreground_scripts,
        script_shell: script_shell.clone(),
        prefix: Some(local_prefix),
        fetch,
        ..PacoteOpts::default()
    };
    if let Some(before) = str_opt(&npm.config.get("before")) {
        pacote_opts.before = Some(before);
    }

    // Get the manifests first so we can bail early on manifest errors before making any tarballs.
    let mut manifests = Vec::with_capacity(specs.len());
    for arg in &specs {
        let mani = pacote_manifest(arg, pacote_opts.clone())
            .await
            .map_err(|e| NpmError::general(e.to_string()))?;
        let has_id = mani.get("_id").and_then(Value::as_str).is_some()
            || (mani.get("name").and_then(Value::as_str).is_some()
                && mani.get("version").and_then(Value::as_str).is_some());
        if !has_id {
            return Err(NpmError::general(
                "Invalid package, must have name and version",
            ));
        }
        manifests.push((arg.clone(), mani));
    }

    let mut tarballs = Vec::with_capacity(manifests.len());
    for (arg, mani) in manifests {
        let pack_opts = PackOpts {
            pacote: pacote_opts.clone(),
            dry_run,
            pack_destination: pack_destination.clone(),
            ignore_scripts,
            foreground_scripts,
            script_shell: script_shell.clone(),
        };
        let tarball = pack(Some(&arg), pack_opts)
            .await
            .map_err(|e| NpmError::general(e.to_string()))?;
        let contents =
            get_contents(&mani, &tarball.data).map_err(|e| NpmError::general(e.to_string()))?;
        tarballs.push(contents);
    }

    for tar in tarballs {
        log_tar(&tar, unicode, json, &tar.name);
        if !json {
            let out_name = tar.filename.replacen('@', "", 1).replacen('/', "-", 1);
            output::standard(out_name);
        }
    }

    Ok(())
}
