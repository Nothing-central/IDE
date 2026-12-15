//! End-to-end tests for `nth exec` and its `ntx` wrapper (npx behavior).
//!
//! The tests run the real binaries in a temporary project. Every package is
//! local, so no registry is used.

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

fn ntx() -> Command {
    Command::new(env!("CARGO_BIN_EXE_ntx"))
}

fn write_project(dir: &Path) {
    std::fs::write(
        dir.join("package.json"),
        r#"{"name":"app","version":"1.0.0","private":true}"#,
    )
    .unwrap();
}

/// The environment every run needs: a node version (the CLI warns otherwise)
/// and a cache inside the temporary directory.
fn run(mut command: Command, dir: &Path) -> Output {
    command
        .current_dir(dir)
        .env("NTH_PROCESS_VERSION", "v24.15.0")
        .env("npm_config_cache", dir.join("cache"))
        .output()
        .unwrap()
}

fn stdout(output: &Output) -> String {
    String::from_utf8_lossy(&output.stdout).to_string()
}

fn stderr(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).to_string()
}

#[cfg(unix)]
fn write_script(path: &Path, body: &str) {
    use std::os::unix::fs::PermissionsExt;
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, format!("#!/bin/sh\n{body}\n")).unwrap();
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).unwrap();
}

#[cfg(unix)]
#[test]
fn ntx_runs_a_local_bin_and_passes_arguments() {
    let dir = tempfile::tempdir().unwrap();
    write_project(dir.path());
    write_script(
        &dir.path().join("node_modules/.bin/hello"),
        "echo hello \"$@\"",
    );

    let output = run({
        let mut command = ntx();
        command.args(["hello", "a", "b"]);
        command
    }, dir.path());

    assert!(output.status.success(), "stderr: {}", stderr(&output));
    assert_eq!(stdout(&output).trim(), "hello a b");
}

#[cfg(unix)]
#[test]
fn ntx_passes_flags_after_the_command_to_the_command() {
    let dir = tempfile::tempdir().unwrap();
    write_project(dir.path());
    write_script(&dir.path().join("node_modules/.bin/flags"), "echo \"$@\"");

    let output = run({
        let mut command = ntx();
        command.args(["flags", "--version", "-x"]);
        command
    }, dir.path());

    assert!(output.status.success(), "stderr: {}", stderr(&output));
    // Not npm's version: the flags belong to the command being run.
    assert_eq!(stdout(&output).trim(), "--version -x");
}

#[cfg(unix)]
#[test]
fn ntx_runs_a_project_bin_entry() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(
        dir.path().join("package.json"),
        r#"{"name":"app","version":"1.0.0","bin":{"app-cli":"cli.sh"}}"#,
    )
    .unwrap();
    write_script(&dir.path().join("cli.sh"), "echo from-project-bin");

    let output = run({
        let mut command = ntx();
        command.arg("app-cli");
        command
    }, dir.path());

    assert!(output.status.success(), "stderr: {}", stderr(&output));
    assert_eq!(stdout(&output).trim(), "from-project-bin");
}

#[cfg(unix)]
#[test]
fn ntx_call_runs_a_shell_command_with_the_local_bin_on_path() {
    let dir = tempfile::tempdir().unwrap();
    write_project(dir.path());
    write_script(&dir.path().join("node_modules/.bin/greet"), "echo via-path");

    let output = run({
        let mut command = ntx();
        command.args(["-c", "greet"]);
        command
    }, dir.path());

    assert!(output.status.success(), "stderr: {}", stderr(&output));
    assert_eq!(stdout(&output).trim(), "via-path");
}

#[cfg(unix)]
#[test]
fn ntx_installs_a_package_for_the_binary() {
    let dir = tempfile::tempdir().unwrap();
    let project = dir.path().join("app");
    std::fs::create_dir_all(&project).unwrap();
    write_project(&project);

    let pkg: PathBuf = dir.path().join("local-cli-pkg");
    std::fs::create_dir_all(&pkg).unwrap();
    std::fs::write(
        pkg.join("package.json"),
        r#"{"name":"local-cli-pkg","version":"1.0.0","bin":{"pkg-cli":"cli.sh"}}"#,
    )
    .unwrap();
    write_script(&pkg.join("cli.sh"), "echo from-installed-package");

    let output = run({
        let mut command = ntx();
        command.args([
            "--yes",
            "-p",
            &format!("file:{}", pkg.display()),
            "pkg-cli",
        ]);
        command
    }, &project);

    assert!(output.status.success(), "stderr: {}", stderr(&output));
    assert_eq!(stdout(&output).trim(), "from-installed-package");
}

#[test]
fn ntx_refuses_to_install_without_yes_when_not_interactive() {
    let dir = tempfile::tempdir().unwrap();
    write_project(dir.path());

    let output = run({
        let mut command = ntx();
        command.arg("definitely-not-installed");
        command
    }, dir.path());

    assert!(!output.status.success());
    let stderr = stderr(&output);
    assert!(stderr.contains("not installed"), "stderr: {stderr}");
    assert!(stderr.contains("--yes"), "stderr: {stderr}");
    assert!(!dir.path().join("cache/_npx").exists());
}

#[test]
fn ntx_no_cancels_the_install() {
    let dir = tempfile::tempdir().unwrap();
    write_project(dir.path());

    let output = run({
        let mut command = ntx();
        command.args(["--no", "definitely-not-installed"]);
        command
    }, dir.path());

    assert!(!output.status.success());
    assert!(
        stderr(&output).contains("npx canceled due to missing packages and no YES option"),
        "stderr: {}",
        stderr(&output)
    );
    assert!(!dir.path().join("cache/_npx").exists());
}

#[test]
fn ntx_no_install_fails_for_a_missing_binary() {
    let dir = tempfile::tempdir().unwrap();
    write_project(dir.path());

    let output = run({
        let mut command = ntx();
        command.args(["--no-install", "definitely-not-installed"]);
        command
    }, dir.path());

    assert!(!output.status.success());
    assert!(
        stderr(&output).contains("npx canceled due to missing packages and no YES option"),
        "stderr: {}",
        stderr(&output)
    );
}
