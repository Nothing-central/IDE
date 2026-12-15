//! Port of `pacote/lib/dir.js` and `pacote/lib/util/tar-create-options.js`.

use crate::fetcher::{bin_paths, Fetcher, Manifest};
use crate::{PacoteError, Result};
use libnthpackagejson::PackageJson;
use libnthpacklist::{walk, Tree, WalkOptions};
use libnthrunscript::{run_script, RunScriptOptions, StdioMode};
use libnthtar::CreateOptions;
use serde_json::Value;
use std::collections::HashMap;
use std::path::{Path, PathBuf};

fn resolved_dir(fetcher: &Fetcher) -> Result<String> {
    fetcher
        .resolved
        .clone()
        .or_else(|| fetcher.spec.fetch_spec.clone())
        .ok_or_else(|| PacoteError::Spec("directory spec has no path".to_string()))
}

/// `tarCreateOptions(manifest)` — `pacote/lib/util/tar-create-options.js`.
pub fn tar_create_options(manifest: &Manifest, resolved: &str) -> CreateOptions {
    let mut opts = CreateOptions::portable(resolved);
    opts.exec_paths = bin_paths(manifest);
    opts
}

async fn prepare_dir(fetcher: &mut Fetcher) -> Result<()> {
    let mani = manifest(fetcher).await?;
    let has_prepare = mani
        .get("scripts")
        .and_then(Value::as_object)
        .and_then(|s| s.get("prepare"))
        .and_then(Value::as_str)
        .is_some();
    if !has_prepare || fetcher.opts.ignore_scripts {
        return Ok(());
    }

    let resolved = resolved_dir(fetcher)?;
    let mut env = HashMap::new();
    env.insert("npm_package_resolved".to_string(), resolved.clone());
    if let Some(integrity) = fetcher.integrity_string() {
        env.insert("npm_package_integrity".to_string(), integrity);
    }
    env.insert(
        "npm_package_json".to_string(),
        Path::new(&resolved)
            .join("package.json")
            .to_string_lossy()
            .to_string(),
    );

    let stdio = if fetcher.opts.foreground_scripts {
        StdioMode::Inherit
    } else {
        StdioMode::Pipe
    };

    run_script(RunScriptOptions {
        event: "prepare".to_string(),
        path: resolved,
        script_shell: fetcher.opts.script_shell.clone(),
        pkg: Some(Value::Object(mani)),
        stdio,
        env,
        ..Default::default()
    })
    .await
    .map_err(|e| PacoteError::Package(format!("prepare script failed: {e}")))?;

    Ok(())
}

pub async fn manifest(fetcher: &mut Fetcher) -> Result<Manifest> {
    if let Some(pkg) = &fetcher.package {
        return Ok(pkg.clone());
    }
    let resolved = resolved_dir(fetcher)?;
    let mut pkg = fetcher.read_package_json(Path::new(&resolved))?;
    pkg.insert(
        "_integrity".to_string(),
        fetcher
            .integrity_string()
            .map(Value::String)
            .unwrap_or(Value::Null),
    );
    pkg.insert("_resolved".to_string(), Value::String(resolved));
    pkg.insert("_from".to_string(), Value::String(fetcher.from.clone()));
    fetcher.package = Some(pkg.clone());
    Ok(pkg)
}

pub async fn tarball_data(fetcher: &mut Fetcher) -> Result<Vec<u8>> {
    prepare_dir(fetcher).await?;
    let resolved = resolved_dir(fetcher)?;

    let tree = match &fetcher.opts.tree {
        Some(tree) => tree.clone(),
        None => Tree::load(&resolved)?,
    };

    let files = walk(
        &tree,
        &WalkOptions {
            path: Some(PathBuf::from(&resolved)),
            prefix: fetcher.opts.prefix.clone(),
            workspaces: fetcher.opts.workspaces.clone(),
            global_ignore_file: fetcher.opts.global_ignore_file.clone(),
            is_package: true,
            ..Default::default()
        },
    )?;

    let mani = manifest(fetcher).await?;
    let mut create_opts = tar_create_options(&mani, &resolved);

    // Strip `patchedDependencies` from the packed `package.json` so
    // project-local patches never ship, matching `DirFetcher.#tarOptions`.
    if let Ok(pkg_json) = PackageJson::load(Path::new(&resolved), false) {
        if let Some(content) = pkg_json.content() {
            if content.contains_key("patchedDependencies") {
                let mut stripped = content.clone();
                stripped.remove("patchedDependencies");
                let mut bytes = serde_json::to_vec_pretty(&stripped)
                    .map_err(|e| PacoteError::Json(e.to_string()))?;
                bytes.push(b'\n');
                create_opts
                    .overrides
                    .insert("package.json".to_string(), bytes);
            }
        }
    }

    Ok(libnthtar::create(&create_opts, &files)?)
}
