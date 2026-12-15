//! Port of `libnpmpack` (`lib/index.js`).
//!
//! FLAG: `EBUNDLEOVERRIDE` validation (checking `bundleDependencies` against
//! `overrides` via `Arborist.loadActual()`) is not ported yet because
//! `@npmcli/arborist` is not ported. If a directory package has both
//! non-empty `bundleDependencies` and `overrides`, `pack` logs/returns an
//! explicit `NotPorted` error instead of silently shipping broken overrides.

use libnthnpkgarg::{resolve as npa_resolve, SpecType};
use libnthpacote::fetcher::{Manifest, Opts as PacoteOpts};
use libnthpacote::{manifest as pacote_manifest, tarball as pacote_tarball, PacoteError, Tarball};
use libnthrunscript::{run_script, RunScriptOptions, StdioMode};
use serde_json::Value;
use std::collections::HashMap;
use std::path::PathBuf;

#[derive(Debug)]
pub enum PackError {
    Pacote(PacoteError),
    Spec(String),
    Script(String),
    Io(std::io::Error),
    NotPorted(&'static str),
}

impl std::fmt::Display for PackError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            PackError::Pacote(e) => write!(f, "{e}"),
            PackError::Spec(m) => write!(f, "{m}"),
            PackError::Script(m) => write!(f, "{m}"),
            PackError::Io(e) => write!(f, "{e}"),
            PackError::NotPorted(m) => write!(f, "not ported: {m}"),
        }
    }
}

impl std::error::Error for PackError {}

impl From<PacoteError> for PackError {
    fn from(e: PacoteError) -> Self {
        PackError::Pacote(e)
    }
}

impl From<std::io::Error> for PackError {
    fn from(e: std::io::Error) -> Self {
        PackError::Io(e)
    }
}

#[derive(Clone)]
pub struct PackOpts {
    pub pacote: PacoteOpts,
    /// `dryRun` — default `true` in `libnpmpack` (skips writing `.tgz` to disk).
    pub dry_run: bool,
    /// `packDestination` — directory where `<pkg>-<ver>.tgz` is written when `dry_run == false`.
    pub pack_destination: PathBuf,
    pub ignore_scripts: bool,
    pub foreground_scripts: bool,
    pub script_shell: Option<String>,
}

impl Default for PackOpts {
    fn default() -> Self {
        Self {
            pacote: PacoteOpts::default(),
            dry_run: true,
            pack_destination: PathBuf::from("."),
            ignore_scripts: false,
            foreground_scripts: false,
            script_shell: None,
        }
    }
}

fn has_bundled_and_overrides(mani: &Manifest) -> bool {
    let has_bundled = mani
        .get("bundleDependencies")
        .or_else(|| mani.get("bundledDependencies"))
        .and_then(Value::as_array)
        .is_some_and(|arr| !arr.is_empty());
    let has_overrides = mani
        .get("overrides")
        .and_then(Value::as_object)
        .is_some_and(|obj| !obj.is_empty());
    has_bundled && has_overrides
}

/// `pack(spec = 'file:.', opts = {})`
pub async fn pack(spec: Option<&str>, opts: PackOpts) -> Result<Tarball, PackError> {
    let spec_str = spec.unwrap_or("file:.");
    let parsed = npa_resolve(
        None,
        Some(spec_str),
        opts.pacote.where_.as_deref(),
        Some(spec_str),
    )
    .map_err(|e| PackError::Spec(format!("{e:?}")))?;

    let is_dir = parsed.type_ == Some(SpecType::Directory);
    let is_file = parsed.type_ == Some(SpecType::File);

    let mani = pacote_manifest(spec_str, opts.pacote.clone()).await?;

    if is_dir && has_bundled_and_overrides(&mani) {
        return Err(PackError::NotPorted(
            "bundleDependencies + overrides check requires Arborist (EBUNDLEOVERRIDE)",
        ));
    }

    let stdio = if opts.foreground_scripts {
        StdioMode::Inherit
    } else {
        StdioMode::Pipe
    };

    let fetch_dir = parsed.fetch_spec.clone().unwrap_or_else(|| ".".to_string());

    if is_dir && !opts.ignore_scripts {
        let stdio_pre = if opts.foreground_scripts {
            StdioMode::Inherit
        } else {
            StdioMode::Pipe
        };
        run_script(RunScriptOptions {
            event: "prepack".to_string(),
            path: fetch_dir.clone(),
            script_shell: opts.script_shell.clone(),
            pkg: Some(Value::Object(mani.clone())),
            stdio: stdio_pre,
            ..Default::default()
        })
        .await
        .map_err(PackError::Script)?;
    }

    let mut tarball_opts = opts.pacote.clone();
    tarball_opts.integrity = mani
        .get("_integrity")
        .and_then(Value::as_str)
        .map(str::to_string);

    let resolved = mani
        .get("_resolved")
        .and_then(Value::as_str)
        .unwrap_or(spec_str);
    let tarball_spec = if (is_dir || is_file) && !resolved.starts_with("file:") {
        format!("file:{resolved}")
    } else {
        resolved.to_string()
    };

    let tarball = pacote_tarball(&tarball_spec, tarball_opts).await?;

    if !opts.dry_run {
        let name = mani
            .get("name")
            .and_then(Value::as_str)
            .unwrap_or("package");
        let version = mani
            .get("version")
            .and_then(Value::as_str)
            .unwrap_or("0.0.0");
        let raw_name = format!("{name}-{version}.tgz");
        let filename = raw_name
            .strip_prefix('@')
            .unwrap_or(&raw_name)
            .replace(['/', '\\'], "-");
        let destination = opts.pack_destination.join(filename);
        std::fs::write(&destination, &tarball.data)?;
    }

    if is_dir && !opts.ignore_scripts {
        let mut env = HashMap::new();
        env.insert("npm_package_from".to_string(), tarball.from.clone());
        if let Some(res) = &tarball.resolved {
            env.insert("npm_package_resolved".to_string(), res.clone());
        }
        if let Some(int) = &tarball.integrity {
            env.insert("npm_package_integrity".to_string(), int.clone());
        }
        run_script(RunScriptOptions {
            event: "postpack".to_string(),
            path: fetch_dir,
            script_shell: opts.script_shell,
            pkg: Some(Value::Object(mani)),
            stdio,
            env,
            ..Default::default()
        })
        .await
        .map_err(PackError::Script)?;
    }

    Ok(tarball)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn pack_writes_tarball_and_runs_pre_postpack() {
        let dir = tempfile::tempdir().unwrap();
        let pkg_dir = dir.path().join("my-pkg");
        let out_dir = dir.path().join("out");
        std::fs::create_dir_all(&pkg_dir).unwrap();
        std::fs::create_dir_all(&out_dir).unwrap();
        std::fs::write(
            pkg_dir.join("package.json"),
            r#"{"name":"@scope/my-pkg","version":"2.0.0","scripts":{"prepack":"echo pre > pre.txt","postpack":"echo post > post.txt"}}"#,
        )
        .unwrap();
        std::fs::write(pkg_dir.join("index.js"), "module.exports = 1\n").unwrap();

        let mut opts = PackOpts::default();
        opts.pacote.cache = dir.path().join("cache");
        opts.dry_run = false;
        opts.pack_destination = out_dir.clone();

        let spec = format!("file:{}", pkg_dir.display());
        let tarball = pack(Some(&spec), opts).await.unwrap();
        assert!(!tarball.data.is_empty());
        assert!(out_dir.join("scope-my-pkg-2.0.0.tgz").exists());
        assert!(pkg_dir.join("pre.txt").exists());
        assert!(pkg_dir.join("post.txt").exists());
    }

    #[tokio::test]
    async fn pack_dry_run_does_not_write_file() {
        let dir = tempfile::tempdir().unwrap();
        let pkg_dir = dir.path().join("dry-pkg");
        let out_dir = dir.path().join("out");
        std::fs::create_dir_all(&pkg_dir).unwrap();
        std::fs::create_dir_all(&out_dir).unwrap();
        std::fs::write(
            pkg_dir.join("package.json"),
            r#"{"name":"dry-pkg","version":"1.0.0"}"#,
        )
        .unwrap();
        std::fs::write(pkg_dir.join("index.js"), "module.exports = 1\n").unwrap();

        let mut opts = PackOpts::default();
        opts.pacote.cache = dir.path().join("cache");
        opts.dry_run = true;
        opts.pack_destination = out_dir.clone();

        let spec = format!("file:{}", pkg_dir.display());
        let tarball = pack(Some(&spec), opts).await.unwrap();
        assert!(!tarball.data.is_empty());
        assert!(!out_dir.join("dry-pkg-1.0.0.tgz").exists());
    }
}
