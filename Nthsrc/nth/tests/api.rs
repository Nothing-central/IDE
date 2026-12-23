//! Integration tests for the embeddable API (`nth::api`).
//!
//! The tests are hermetic: every package is a local directory or tarball, so no
//! network and no registry is used. `parity_lockfile_matches_npm` runs the real
//! npm CLI when it is available and compares the lockfile it writes.

use nth::api::{ChangeAction, InstallRequest, Nth, UninstallRequest};
use nth::SaveType;
use serde_json::Value;
use std::path::{Path, PathBuf};
use std::process::Command;

fn write_project(dir: &Path, name: &str) -> PathBuf {
    let project = dir.join(name);
    std::fs::create_dir_all(&project).unwrap();
    std::fs::write(
        project.join("package.json"),
        r#"{"name":"app","version":"1.0.0","private":true}"#,
    )
    .unwrap();
    project
}

fn write_named_package(dir: &Path, name: &str, version: &str) -> PathBuf {
    let pkg = dir.join(name);
    std::fs::create_dir_all(&pkg).unwrap();
    std::fs::write(
        pkg.join("package.json"),
        format!(r#"{{"name":"{name}","version":"{version}","bin":{{"local-cli":"cli.js"}}}}"#),
    )
    .unwrap();
    std::fs::write(pkg.join("index.js"), "module.exports = 1\n").unwrap();
    std::fs::write(pkg.join("cli.js"), "#!/usr/bin/env node\n").unwrap();
    pkg
}

fn write_package(dir: &Path) -> PathBuf {
    write_named_package(dir, "local-pkg", "1.0.0")
}

fn spec(pkg: &Path) -> String {
    format!("file:{}", pkg.display())
}

fn read_json(path: &Path) -> Value {
    serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap()
}

fn request(specs: &[String]) -> InstallRequest {
    InstallRequest {
        specs: specs.to_vec(),
        ignore_scripts: true,
        ..InstallRequest::default()
    }
}

#[test]
fn version_is_the_nth_version() {
    let dir = tempfile::tempdir().unwrap();
    let nth = Nth::new(dir.path());
    let version = nth.version();
    assert_eq!(
        version.split('.').count(),
        3,
        "version {version} is not semver"
    );
    assert_eq!(version, nth::VERSION);
    assert_eq!(version, "0.3.0");
    assert_eq!(nth::NPM_COMPAT_VERSION, "12.2.3");
    assert_eq!(nth::NPM_COMPAT_VERSION, nth::npm::NPM_COMPAT_VERSION);
    assert_eq!(nth::VERSION, libnthconfig::NTH_VERSION);
    assert_eq!(nth::NPM_COMPAT_VERSION, libnthconfig::NPM_COMPAT_VERSION);
    assert_eq!(nth::VERSION, libnthfetch::NTH_VERSION);
    assert_eq!(nth::NPM_COMPAT_VERSION, libnthfetch::NPM_COMPAT_VERSION);
}

#[test]
fn installs_a_local_directory_dependency() {
    let dir = tempfile::tempdir().unwrap();
    let project = write_project(dir.path(), "app");
    let pkg = write_package(dir.path());

    let report = Nth::new(&project)
        .install_blocking(&request(&[spec(&pkg)]))
        .unwrap();

    assert!(report.added >= 1, "report: {report:?}");

    let manifest = read_json(&project.join("package.json"));
    let saved = manifest["dependencies"]["local-pkg"]
        .as_str()
        .expect("saved dependency");
    assert!(saved.starts_with("file:"), "saved spec {saved}");

    // Directory specs install as a link, like npm.
    assert!(project.join("node_modules/local-pkg/package.json").exists());
    assert!(project.join("node_modules/.bin/local-cli").exists());
    #[cfg(windows)]
    {
        assert!(project.join("node_modules/.bin/local-cli.cmd").exists());
        assert!(project.join("node_modules/.bin/local-cli.ps1").exists());
    }

    let lock = read_json(&project.join("package-lock.json"));
    assert_eq!(lock["lockfileVersion"], 3);
    assert_eq!(lock["packages"][""]["name"], "app");
    assert_eq!(lock["packages"]["node_modules/local-pkg"]["link"], true);
}

#[test]
fn dry_run_writes_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let project = write_project(dir.path(), "app");
    let pkg = write_package(dir.path());
    let before = std::fs::read_to_string(project.join("package.json")).unwrap();

    let report = Nth::new(&project)
        .install_blocking(&InstallRequest {
            dry_run: true,
            ..request(&[spec(&pkg)])
        })
        .unwrap();

    assert_eq!(report.changes[0].action, ChangeAction::Add);
    assert!(!project.join("node_modules").exists());
    assert!(!project.join("package-lock.json").exists());
    assert_eq!(
        std::fs::read_to_string(project.join("package.json")).unwrap(),
        before
    );
}

#[test]
fn package_lock_only_writes_the_lockfile_without_node_modules() {
    let dir = tempfile::tempdir().unwrap();
    let project = write_project(dir.path(), "app");
    let pkg = write_package(dir.path());

    Nth::new(&project)
        .install_blocking(&InstallRequest {
            package_lock_only: true,
            ..request(&[spec(&pkg)])
        })
        .unwrap();

    assert!(project.join("package-lock.json").exists());
    assert!(!project.join("node_modules").exists());
}

#[test]
fn second_install_is_up_to_date() {
    let dir = tempfile::tempdir().unwrap();
    let project = write_project(dir.path(), "app");
    let pkg = write_package(dir.path());
    let nth = Nth::new(&project);

    nth.install_blocking(&request(&[spec(&pkg)])).unwrap();
    let report = nth.install_blocking(&request(&[])).unwrap();

    assert!(report.is_up_to_date(), "report: {report:?}");
}

// ---------------------------------------------------------------------------
// Uninstall: remove a package from package.json, the lockfile and node_modules.

#[test]
fn uninstall_removes_one_package_and_keeps_the_other() {
    let dir = tempfile::tempdir().unwrap();
    let project = write_project(dir.path(), "app");
    let remove = write_named_package(dir.path(), "remove-me", "1.0.0");
    let keep = write_named_package(dir.path(), "keep-me", "1.0.0");
    let nth = Nth::new(&project);

    nth.install_blocking(&request(&[spec(&remove), spec(&keep)]))
        .unwrap();
    assert!(project.join("node_modules/remove-me").exists());
    assert!(project.join("node_modules/keep-me").exists());

    let report = nth
        .uninstall_blocking(&UninstallRequest::remove(["remove-me"]))
        .unwrap();

    assert_eq!(report.removed, 1, "report: {report:?}");
    assert_eq!(report.changes[0].action, ChangeAction::Remove);
    assert_eq!(report.changes[0].name, "remove-me");

    let manifest = read_json(&project.join("package.json"));
    assert!(manifest["dependencies"].get("remove-me").is_none());
    assert!(manifest["dependencies"].get("keep-me").is_some());

    assert!(!project.join("node_modules/remove-me").exists());
    assert!(project.join("node_modules/keep-me").exists());

    let lock = read_json(&project.join("package-lock.json"));
    assert!(lock["packages"].get("node_modules/remove-me").is_none());
    assert!(lock["packages"].get("node_modules/keep-me").is_some());
    assert!(lock["packages"][""]["dependencies"]
        .get("remove-me")
        .is_none());
    assert!(lock["packages"][""]["dependencies"]
        .get("keep-me")
        .is_some());
}

#[test]
fn uninstall_dry_run_writes_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let project = write_project(dir.path(), "app");
    let pkg = write_package(dir.path());
    let nth = Nth::new(&project);
    nth.install_blocking(&request(&[spec(&pkg)])).unwrap();

    let manifest_before = std::fs::read_to_string(project.join("package.json")).unwrap();
    let lock_before = std::fs::read_to_string(project.join("package-lock.json")).unwrap();

    let report = nth
        .uninstall_blocking(&UninstallRequest {
            dry_run: true,
            ..UninstallRequest::remove(["local-pkg"])
        })
        .unwrap();

    assert_eq!(report.removed, 1, "report: {report:?}");
    assert_eq!(
        std::fs::read_to_string(project.join("package.json")).unwrap(),
        manifest_before
    );
    assert_eq!(
        std::fs::read_to_string(project.join("package-lock.json")).unwrap(),
        lock_before
    );
    assert!(project.join("node_modules/local-pkg").exists());
}

#[test]
fn uninstall_without_names_is_an_error() {
    let dir = tempfile::tempdir().unwrap();
    let project = write_project(dir.path(), "app");
    let error = Nth::new(&project)
        .uninstall_blocking(&UninstallRequest::default())
        .unwrap_err();
    assert_eq!(error.to_string(), "Must provide a package name to remove");
}

// ---------------------------------------------------------------------------
// Parity: the same local tarball through nth and through the real npm CLI.
// The test skips when Node or the npm CLI checkout is missing.

fn cli_root() -> PathBuf {
    if let Ok(dir) = std::env::var("NTH_NPM_CLI_DIR") {
        return PathBuf::from(dir);
    }
    // Nthsrc/nth -> Nthsrc -> IDE
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../cli-latest/cli-latest")
        .to_path_buf()
}

fn node_is_usable() -> bool {
    Command::new("node").arg("--version").output().is_ok()
}

/// Real npm entry points to try, best first: the checkout from this repo,
/// then the npm on `PATH`. The checkout needs a Node version it supports, so a
/// failure there falls through instead of failing the test.
fn npm_commands() -> Vec<Command> {
    let mut commands = Vec::new();
    let cli = cli_root().join("bin/npm-cli.js");
    if cli.exists() && node_is_usable() {
        let mut command = Command::new("node");
        command.arg(cli);
        commands.push(command);
    }
    commands.push(Command::new("npm"));
    commands
}

fn parity_install(project: &Path, tarball: &Path) -> Option<Value> {
    let mut last_error = String::new();
    for mut command in npm_commands() {
        let output = command
            .args([
                "install",
                "--package-lock-only",
                "--ignore-scripts",
                "--no-audit",
                "--no-fund",
                "--loglevel=error",
                &spec(tarball),
            ])
            .current_dir(project)
            .output();
        match output {
            Ok(output) if output.status.success() => {
                return Some(read_json(&project.join("package-lock.json")));
            }
            Ok(output) => {
                last_error = String::from_utf8_lossy(&output.stderr).trim().to_string();
            }
            Err(error) => last_error = error.to_string(),
        }
    }
    eprintln!(
        "skipping npm parity: no usable npm CLI (set NTH_NPM_CLI_DIR or put npm on PATH): {last_error}"
    );
    None
}

#[test]
fn parity_lockfile_matches_npm() {
    let dir = tempfile::tempdir().unwrap();
    let pkg = dir.path().join("parity-pkg");
    std::fs::create_dir_all(&pkg).unwrap();
    std::fs::write(
        pkg.join("package.json"),
        r#"{"name":"parity-pkg","version":"2.3.4"}"#,
    )
    .unwrap();
    std::fs::write(pkg.join("index.js"), "module.exports = 1\n").unwrap();

    let tarball = dir.path().join("parity-pkg-2.3.4.tgz");
    let create = libnthtar::CreateOptions::portable(&pkg);
    let data = libnthtar::create(
        &create,
        &["package.json".to_string(), "index.js".to_string()],
    )
    .unwrap();
    std::fs::write(&tarball, data).unwrap();

    let ours_project = write_project(dir.path(), "ours");
    Nth::new(&ours_project)
        .install_blocking(&request(&[spec(&tarball)]))
        .unwrap();
    let ours = read_json(&ours_project.join("package-lock.json"));

    let npm_project = write_project(dir.path(), "theirs");
    let Some(theirs) = parity_install(&npm_project, &tarball) else {
        eprintln!("skipping parity test: npm CLI checkout is not runnable");
        return;
    };

    assert_eq!(ours["lockfileVersion"], theirs["lockfileVersion"]);
    assert_eq!(ours["packages"][""]["name"], theirs["packages"][""]["name"]);
    assert_eq!(
        ours["packages"][""]["version"],
        theirs["packages"][""]["version"]
    );

    let mut our_deps: Vec<&String> = ours["packages"][""]["dependencies"]
        .as_object()
        .expect("root dependencies")
        .keys()
        .collect();
    let mut npm_deps: Vec<&String> = theirs["packages"][""]["dependencies"]
        .as_object()
        .expect("npm root dependencies")
        .keys()
        .collect();
    our_deps.sort();
    npm_deps.sort();
    assert_eq!(our_deps, npm_deps);

    // The saved root spec, the resolve and the tarball hash must all match.
    assert_eq!(
        ours["packages"][""]["dependencies"]["parity-pkg"],
        theirs["packages"][""]["dependencies"]["parity-pkg"]
    );
    for key in ["version", "resolved", "integrity"] {
        assert_eq!(
            ours["packages"]["node_modules/parity-pkg"][key],
            theirs["packages"]["node_modules/parity-pkg"][key],
            "{key} differs from npm"
        );
    }
    assert!(ours["packages"]["node_modules/parity-pkg"]["integrity"]
        .as_str()
        .unwrap()
        .starts_with("sha512-"));
}

#[test]
fn install_request_save_type_dev_writes_dev_dependencies() {
    let dir = tempfile::tempdir().unwrap();
    let project = write_project(dir.path(), "app");
    let pkg = write_package(dir.path());

    Nth::new(&project)
        .install_blocking(&InstallRequest {
            save_type: SaveType::Dev,
            ..request(&[spec(&pkg)])
        })
        .unwrap();

    let manifest = read_json(&project.join("package.json"));
    assert!(
        manifest["devDependencies"].get("local-pkg").is_some(),
        "{manifest}"
    );
    assert!(manifest.get("dependencies").is_none(), "{manifest}");
}

#[test]
fn parity_save_dev_matches_npm() {
    let dir = tempfile::tempdir().unwrap();
    let pkg = dir.path().join("parity-dev-pkg");
    std::fs::create_dir_all(&pkg).unwrap();
    std::fs::write(
        pkg.join("package.json"),
        r#"{"name":"parity-dev-pkg","version":"1.2.3"}"#,
    )
    .unwrap();
    std::fs::write(pkg.join("index.js"), "module.exports = 1\n").unwrap();

    let tarball = dir.path().join("parity-dev-pkg-1.2.3.tgz");
    let create = libnthtar::CreateOptions::portable(&pkg);
    let data = libnthtar::create(
        &create,
        &["package.json".to_string(), "index.js".to_string()],
    )
    .unwrap();
    std::fs::write(&tarball, data).unwrap();

    let ours_project = write_project(dir.path(), "ours");
    Nth::new(&ours_project)
        .install_blocking(&InstallRequest {
            save_type: SaveType::Dev,
            package_lock_only: true,
            ..request(&[spec(&tarball)])
        })
        .unwrap();
    let ours_manifest = read_json(&ours_project.join("package.json"));
    let ours_lock = read_json(&ours_project.join("package-lock.json"));

    let npm_project = write_project(dir.path(), "theirs");
    let mut last_error = String::new();
    let mut ran = false;
    for mut command in npm_commands() {
        let output = command
            .args([
                "install",
                "--save-dev",
                "--package-lock-only",
                "--ignore-scripts",
                "--no-audit",
                "--no-fund",
                "--loglevel=error",
                &spec(&tarball),
            ])
            .current_dir(&npm_project)
            .output();
        match output {
            Ok(output) if output.status.success() => {
                ran = true;
                break;
            }
            Ok(output) => {
                last_error = String::from_utf8_lossy(&output.stderr).trim().to_string();
            }
            Err(error) => last_error = error.to_string(),
        }
    }
    if !ran {
        eprintln!(
            "skipping npm parity: no usable npm CLI (set NTH_NPM_CLI_DIR or put npm on PATH): {last_error}"
        );
        return;
    }
    let theirs_manifest = read_json(&npm_project.join("package.json"));
    let theirs_lock = read_json(&npm_project.join("package-lock.json"));

    assert_eq!(
        ours_manifest["devDependencies"]["parity-dev-pkg"],
        theirs_manifest["devDependencies"]["parity-dev-pkg"]
    );
    assert!(ours_manifest.get("dependencies").is_none());
    assert!(theirs_manifest.get("dependencies").is_none());
    assert_eq!(
        ours_lock["packages"][""]["devDependencies"]["parity-dev-pkg"],
        theirs_lock["packages"][""]["devDependencies"]["parity-dev-pkg"]
    );
    assert_eq!(
        ours_lock["packages"]["node_modules/parity-dev-pkg"]["dev"],
        theirs_lock["packages"]["node_modules/parity-dev-pkg"]["dev"]
    );
}
