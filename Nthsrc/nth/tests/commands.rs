//! Command-name coverage for the CLI.
//!
//! npm 12 ships 68 command modules. The port knows every name (so aliases,
//! abbreviations and help text work) and runs the ported subset. Every other
//! known name must fail with `ENOTPORTED`, never with "Unknown command".

use nth::utils::cmd_list::{deref, ALIASES, COMMANDS};
use std::process::Command;

fn run(args: &[&str], dir: &std::path::Path) -> std::process::Output {
    Command::new(env!("CARGO_BIN_EXE_nth"))
        .args(args)
        .current_dir(dir)
        .env("NTH_PROCESS_VERSION", "v24.15.0")
        .env("npm_config_cache", dir.join("cache"))
        .output()
        .unwrap()
}

fn stderr(output: &std::process::Output) -> String {
    String::from_utf8_lossy(&output.stderr).to_string()
}

fn stdout(output: &std::process::Output) -> String {
    String::from_utf8_lossy(&output.stdout).to_string()
}

fn write_project(dir: &std::path::Path) {
    std::fs::write(
        dir.join("package.json"),
        r#"{"name":"app","version":"1.0.0"}"#,
    )
    .unwrap();
}

/// A local package to install and remove. No registry is used.
fn write_local_package(dir: &std::path::Path) -> std::path::PathBuf {
    let pkg = dir.join("local-pkg");
    std::fs::create_dir_all(&pkg).unwrap();
    std::fs::write(
        pkg.join("package.json"),
        r#"{"name":"local-pkg","version":"1.0.0"}"#,
    )
    .unwrap();
    std::fs::write(pkg.join("index.js"), "module.exports = 1\n").unwrap();
    pkg
}

fn install_local_package(dir: &std::path::Path) {
    let pkg = write_local_package(dir);
    let spec = format!("file:{}", pkg.display());
    let output = run(&["install", &spec, "--ignore-scripts"], dir);
    assert!(output.status.success(), "stderr: {}", stderr(&output));
    assert!(dir.join("node_modules/local-pkg").exists());
}

#[test]
fn rm_removes_a_package_from_the_project() {
    let dir = tempfile::tempdir().unwrap();
    write_project(dir.path());
    install_local_package(dir.path());

    let output = run(&["rm", "local-pkg"], dir.path());
    assert!(output.status.success(), "stderr: {}", stderr(&output));
    assert!(
        stdout(&output).contains("removed 1 package"),
        "{}",
        stdout(&output)
    );

    let manifest: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(dir.path().join("package.json")).unwrap())
            .unwrap();
    assert!(manifest.get("dependencies").is_none(), "{manifest}");
    assert!(!dir.path().join("node_modules/local-pkg").exists());

    let lock: serde_json::Value = serde_json::from_str(
        &std::fs::read_to_string(dir.path().join("package-lock.json")).unwrap(),
    )
    .unwrap();
    assert!(lock["packages"].get("node_modules/local-pkg").is_none());
}

#[test]
fn uninstall_removes_a_package_from_the_project() {
    let dir = tempfile::tempdir().unwrap();
    write_project(dir.path());
    install_local_package(dir.path());

    let output = run(&["uninstall", "local-pkg"], dir.path());
    assert!(output.status.success(), "stderr: {}", stderr(&output));
    assert!(
        stdout(&output).contains("removed 1 package"),
        "{}",
        stdout(&output)
    );

    let manifest: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(dir.path().join("package.json")).unwrap())
            .unwrap();
    assert!(manifest.get("dependencies").is_none(), "{manifest}");
    assert!(!dir.path().join("node_modules/local-pkg").exists());
}

#[test]
fn rm_without_a_name_fails_with_usage() {
    let dir = tempfile::tempdir().unwrap();
    write_project(dir.path());

    let output = run(&["rm"], dir.path());
    assert!(!output.status.success());
    let stderr = stderr(&output);
    assert!(
        stderr.contains("Must provide a package name to remove"),
        "stderr: {stderr}"
    );
    assert!(stderr.contains("EUSAGE"), "stderr: {stderr}");
}

#[test]
fn every_command_name_resolves_to_itself() {
    assert_eq!(COMMANDS.len(), 68);
    for command in COMMANDS {
        assert_eq!(deref(command).as_deref(), Some(command), "{command}");
    }
}

#[test]
fn every_alias_resolves_to_a_command() {
    for (alias, target) in ALIASES {
        assert_eq!(deref(alias).as_deref(), Some(*target), "{alias}");
        assert!(COMMANDS.contains(target), "{target}");
    }
    // The npx spelling shares the exec command.
    assert_eq!(deref("x").as_deref(), Some("exec"));
    assert_eq!(deref("i").as_deref(), Some("install"));
    assert_eq!(deref("add").as_deref(), Some("install"));
}

#[test]
fn ported_commands_run() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(
        dir.path().join("package.json"),
        r#"{"name":"app","version":"1.0.0"}"#,
    )
    .unwrap();

    let output = run(&["prefix"], dir.path());
    assert!(output.status.success(), "stderr: {}", stderr(&output));
    assert!(!String::from_utf8_lossy(&output.stdout).trim().is_empty());

    let output = run(&["--version"], dir.path());
    assert!(output.status.success(), "stderr: {}", stderr(&output));
    assert_eq!(
        String::from_utf8_lossy(&output.stdout).trim(),
        "nth 0.3.0 (npm-compatible with 12.x behavior)"
    );
}

#[test]
fn unported_commands_say_enotported() {
    let dir = tempfile::tempdir().unwrap();
    let output = run(&["audit"], dir.path());
    assert!(!output.status.success());

    let stderr = stderr(&output);
    assert!(stderr.contains("ENOTPORTED"), "stderr: {stderr}");
    assert!(stderr.contains("install"), "stderr: {stderr}");
}

fn read_manifest(dir: &std::path::Path) -> serde_json::Value {
    serde_json::from_str(&std::fs::read_to_string(dir.join("package.json")).unwrap()).unwrap()
}

#[test]
fn install_save_dev_writes_only_dev_dependencies() {
    let dir = tempfile::tempdir().unwrap();
    write_project(dir.path());
    let pkg = write_local_package(dir.path());
    let spec = format!("file:{}", pkg.display());

    let output = run(
        &["install", &spec, "--save-dev", "--ignore-scripts"],
        dir.path(),
    );
    assert!(output.status.success(), "stderr: {}", stderr(&output));

    let manifest = read_manifest(dir.path());
    assert!(
        manifest["devDependencies"].get("local-pkg").is_some(),
        "{manifest}"
    );
    assert!(manifest.get("dependencies").is_none(), "{manifest}");
    assert!(manifest.get("optionalDependencies").is_none(), "{manifest}");
    assert!(manifest.get("peerDependencies").is_none(), "{manifest}");
}

#[test]
fn install_save_prod_writes_only_dependencies() {
    let dir = tempfile::tempdir().unwrap();
    write_project(dir.path());
    let pkg = write_local_package(dir.path());
    let spec = format!("file:{}", pkg.display());

    let output = run(
        &["install", &spec, "--save-prod", "--ignore-scripts"],
        dir.path(),
    );
    assert!(output.status.success(), "stderr: {}", stderr(&output));

    let manifest = read_manifest(dir.path());
    assert!(
        manifest["dependencies"].get("local-pkg").is_some(),
        "{manifest}"
    );
    assert!(manifest.get("devDependencies").is_none(), "{manifest}");
    assert!(manifest.get("optionalDependencies").is_none(), "{manifest}");
    assert!(manifest.get("peerDependencies").is_none(), "{manifest}");
}

#[test]
fn install_save_optional_writes_only_optional_dependencies() {
    let dir = tempfile::tempdir().unwrap();
    write_project(dir.path());
    let pkg = write_local_package(dir.path());
    let spec = format!("file:{}", pkg.display());

    let output = run(
        &["install", &spec, "--save-optional", "--ignore-scripts"],
        dir.path(),
    );
    assert!(output.status.success(), "stderr: {}", stderr(&output));

    let manifest = read_manifest(dir.path());
    assert!(
        manifest["optionalDependencies"].get("local-pkg").is_some(),
        "{manifest}"
    );
    assert!(manifest.get("dependencies").is_none(), "{manifest}");
    assert!(manifest.get("devDependencies").is_none(), "{manifest}");
    assert!(manifest.get("peerDependencies").is_none(), "{manifest}");
}

#[test]
fn install_save_peer_matches_npm_behavior() {
    // Fresh project: lands in peerDependencies only (does not create devDependencies).
    let dir = tempfile::tempdir().unwrap();
    write_project(dir.path());
    let pkg = write_local_package(dir.path());
    let spec = format!("file:{}", pkg.display());

    let output = run(
        &["install", &spec, "--save-peer", "--ignore-scripts"],
        dir.path(),
    );
    assert!(output.status.success(), "stderr: {}", stderr(&output));

    let manifest = read_manifest(dir.path());
    assert!(
        manifest["peerDependencies"].get("local-pkg").is_some(),
        "{manifest}"
    );
    assert!(manifest.get("dependencies").is_none(), "{manifest}");
    assert!(manifest.get("devDependencies").is_none(), "{manifest}");
    assert!(manifest.get("optionalDependencies").is_none(), "{manifest}");

    // Existing devDependency: adds to peerDependencies and keeps devDependencies.
    let dir2 = tempfile::tempdir().unwrap();
    write_project(dir2.path());
    let pkg2 = write_local_package(dir2.path());
    let spec2 = format!("file:{}", pkg2.display());

    let output = run(
        &["install", &spec2, "--save-dev", "--ignore-scripts"],
        dir2.path(),
    );
    assert!(output.status.success(), "stderr: {}", stderr(&output));
    let output = run(
        &["install", &spec2, "--save-peer", "--ignore-scripts"],
        dir2.path(),
    );
    assert!(output.status.success(), "stderr: {}", stderr(&output));

    let manifest2 = read_manifest(dir2.path());
    assert!(
        manifest2["peerDependencies"].get("local-pkg").is_some(),
        "{manifest2}"
    );
    assert!(
        manifest2["devDependencies"].get("local-pkg").is_some(),
        "{manifest2}"
    );
    assert_eq!(
        manifest2["devDependencies"]["local-pkg"], manifest2["peerDependencies"]["local-pkg"],
        "{manifest2}"
    );
    assert!(manifest2.get("dependencies").is_none(), "{manifest2}");
    assert!(
        manifest2.get("optionalDependencies").is_none(),
        "{manifest2}"
    );
}

#[test]
fn install_without_flag_defaults_to_dependencies() {
    let dir = tempfile::tempdir().unwrap();
    write_project(dir.path());
    let pkg = write_local_package(dir.path());
    let spec = format!("file:{}", pkg.display());

    let output = run(&["install", &spec, "--ignore-scripts"], dir.path());
    assert!(output.status.success(), "stderr: {}", stderr(&output));

    let manifest = read_manifest(dir.path());
    assert!(
        manifest["dependencies"].get("local-pkg").is_some(),
        "{manifest}"
    );
    assert!(manifest.get("devDependencies").is_none(), "{manifest}");
}

#[test]
fn install_without_flag_keeps_existing_dev_dependency() {
    let dir = tempfile::tempdir().unwrap();
    write_project(dir.path());
    let pkg = write_local_package(dir.path());
    let spec = format!("file:{}", pkg.display());

    let output = run(
        &["install", &spec, "--save-dev", "--ignore-scripts"],
        dir.path(),
    );
    assert!(output.status.success(), "stderr: {}", stderr(&output));
    let output = run(&["install", &spec, "--ignore-scripts"], dir.path());
    assert!(output.status.success(), "stderr: {}", stderr(&output));

    let manifest = read_manifest(dir.path());
    assert!(
        manifest["devDependencies"].get("local-pkg").is_some(),
        "{manifest}"
    );
    assert!(manifest.get("dependencies").is_none(), "{manifest}");
}

#[test]
fn install_save_dev_moves_from_dependencies_without_duplicate() {
    let dir = tempfile::tempdir().unwrap();
    write_project(dir.path());
    let pkg = write_local_package(dir.path());
    let spec = format!("file:{}", pkg.display());

    let output = run(&["install", &spec, "--ignore-scripts"], dir.path());
    assert!(output.status.success(), "stderr: {}", stderr(&output));
    let output = run(
        &["install", &spec, "--save-dev", "--ignore-scripts"],
        dir.path(),
    );
    assert!(output.status.success(), "stderr: {}", stderr(&output));

    let manifest = read_manifest(dir.path());
    assert!(
        manifest["devDependencies"].get("local-pkg").is_some(),
        "{manifest}"
    );
    assert!(manifest.get("dependencies").is_none(), "{manifest}");
}

#[test]
fn install_save_prod_moves_from_dev_dependencies_without_duplicate() {
    let dir = tempfile::tempdir().unwrap();
    write_project(dir.path());
    let pkg = write_local_package(dir.path());
    let spec = format!("file:{}", pkg.display());

    let output = run(
        &["install", &spec, "--save-dev", "--ignore-scripts"],
        dir.path(),
    );
    assert!(output.status.success(), "stderr: {}", stderr(&output));
    let output = run(
        &["install", &spec, "--save-prod", "--ignore-scripts"],
        dir.path(),
    );
    assert!(output.status.success(), "stderr: {}", stderr(&output));

    let manifest = read_manifest(dir.path());
    assert!(
        manifest["dependencies"].get("local-pkg").is_some(),
        "{manifest}"
    );
    assert!(manifest.get("devDependencies").is_none(), "{manifest}");
}
