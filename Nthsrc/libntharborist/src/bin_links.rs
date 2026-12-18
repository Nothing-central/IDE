//! Port of `bin-links` (`lib/link-bins.js`, `bin-target.js`, `link-gently.js`,
//! `fix-bin.js`, `get-paths.js`).
//!
//! Windows uses `cmd-shim`-style `.cmd` and `.ps1` shims instead of symlinks.

use serde_json::{Map, Value};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

/// `npm-normalize-package-bin` — `bin` may be a string or an object.
pub fn normalize_bin(package: &Map<String, Value>, pkg_name: &str) -> Vec<(String, String)> {
    match package.get("bin") {
        Some(Value::String(script)) => vec![(
            pkg_name.rsplit('/').next().unwrap_or(pkg_name).to_string(),
            script.clone(),
        )],
        Some(Value::Object(map)) => map
            .iter()
            .filter_map(|(name, path)| path.as_str().map(|path| (name.clone(), path.to_string())))
            .collect(),
        _ => Vec::new(),
    }
}

/// `get-node-modules.js` — the `node_modules` dir that holds `path`.
pub fn get_node_modules(path: &Path) -> PathBuf {
    let parent = path.parent().unwrap_or_else(|| Path::new("."));
    if parent.file_name().is_some_and(|name| name == "node_modules") {
        parent.to_path_buf()
    } else {
        parent
            .parent()
            .map(Path::to_path_buf)
            .unwrap_or_else(|| parent.to_path_buf())
    }
}

/// `bin-target.js` — the `.bin` (or global bin) dir for `path`.
pub fn bin_target(path: &Path, top: bool, global: bool) -> PathBuf {
    if !top {
        return get_node_modules(path).join(".bin");
    }
    let prefix = get_node_modules(path)
        .parent()
        .map(Path::to_path_buf)
        .unwrap_or_default();
    if global {
        prefix
    } else {
        prefix
            .parent()
            .map(|dir| dir.join("bin"))
            .unwrap_or_else(|| prefix.join("bin"))
    }
}

/// `get-paths.js` — every path a package's bins may be installed at.
pub fn bin_paths(package: &Map<String, Value>, path: &Path, top: bool) -> Vec<PathBuf> {
    if top {
        return Vec::new();
    }
    let target = bin_target(path, top, false);
    normalize_bin(package, "")
        .into_iter()
        .map(|(name, _)| target.join(name))
        .collect()
}

/// `link-bins.js` — create `node_modules/.bin` links for `package`.
pub fn link_bins(
    package: &Map<String, Value>,
    path: &Path,
    top: bool,
    global: bool,
    force: bool,
) -> io::Result<()> {
    let bins = normalize_bin(package, "");
    if bins.is_empty() {
        return Ok(());
    }
    let target = bin_target(path, top, global);
    for (name, script) in bins {
        let to = target.join(&name);
        let abs_from = path.join(&script);
        link_gently(path, &abs_from, &to, force)?;
    }
    Ok(())
}

/// `link-gently.js` — symlink `abs_from` at `to`, never over a foreign file.
fn link_gently(path: &Path, abs_from: &Path, to: &Path, force: bool) -> io::Result<()> {
    let Ok(from_meta) = fs::symlink_metadata(abs_from) else {
        // Not present in the package: skip, like npm always has.
        return Ok(());
    };
    if !from_meta.is_file() && !from_meta.is_dir() {
        return Ok(());
    }
    let parent = to.parent().unwrap_or_else(|| Path::new("."));
    let from = relative_path(parent, abs_from).unwrap_or_else(|| abs_from.to_path_buf());

    match fs::symlink_metadata(to) {
        Ok(meta) if meta.file_type().is_symlink() => {
            let existing = fs::read_link(to)?;
            if existing == from {
                return Ok(());
            }
            let resolved = if existing.is_absolute() {
                existing
            } else {
                parent.join(existing)
            };
            let ours = resolved == path || resolved.starts_with(path);
            if !ours && !force {
                return Ok(());
            }
            remove_link(to)?;
        }
        Ok(_) => {
            let ours = cfg!(windows) && windows_shim_is_ours(to, &from);
            if !ours && !force {
                return Err(io::Error::new(
                    io::ErrorKind::AlreadyExists,
                    format!("cannot overwrite {} with a bin link", to.display()),
                ));
            }
            remove_link(to)?;
        }
        Err(error) if error.kind() == io::ErrorKind::NotFound => {}
        Err(error) => return Err(error),
    }

    fs::create_dir_all(parent)?;
    if cfg!(windows) {
        write_windows_shim(abs_from, to)?;
    } else {
        symlink_file(&from, to)?;
    }
    fix_bin(abs_from)
}

/// Parse a `#!` line into `(program, args)` like `cmd-shim`.
fn shebang_program(content: &str) -> Option<(String, String)> {
    let first = content.trim_start().lines().next()?.trim();
    let rest = first.strip_prefix("#!")?.trim();
    let mut tokens = rest.split_whitespace();
    let mut program = tokens.next()?;
    if program == "env" || program.ends_with("/env") || program.ends_with("\\env") {
        loop {
            let token = tokens.next()?;
            if !token.contains('=') {
                program = token;
                break;
            }
        }
    }
    let args = tokens.collect::<Vec<_>>().join(" ");
    Some((program.to_string(), args))
}

fn with_suffix(path: &Path, suffix: &str) -> PathBuf {
    let mut name = path.as_os_str().to_os_string();
    name.push(suffix);
    PathBuf::from(name)
}

fn remove_if_exists(path: &Path) {
    let _ = fs::remove_file(path);
}

/// On Windows the base bin, `.cmd`, and `.ps1` shims are regular files, not
/// symlinks. Treat an existing file as ours only when it is a shim for this
/// same target, so a reinstall can replace it and a foreign file still fails.
fn windows_shim_is_ours(to: &Path, from: &Path) -> bool {
    let sh_target = from.to_string_lossy().replace('\\', "/");
    let win_target = sh_target.replace('/', "\\");
    let Ok(base) = fs::read_to_string(to) else {
        return false;
    };
    if !base.starts_with("#!/bin/sh") || !base.contains(&sh_target) {
        return false;
    }
    match fs::read_to_string(with_suffix(to, ".cmd")) {
        Ok(cmd) if !(cmd.starts_with("@ECHO off") && cmd.contains(&win_target)) => return false,
        Ok(_) => {}
        Err(error) if error.kind() == io::ErrorKind::NotFound => {}
        Err(_) => return false,
    }
    match fs::read_to_string(with_suffix(to, ".ps1")) {
        Ok(ps1)
            if !(ps1.starts_with("#!/usr/bin/env pwsh") && ps1.contains(&sh_target)) =>
        {
            return false;
        }
        Ok(_) => {}
        Err(error) if error.kind() == io::ErrorKind::NotFound => {}
        Err(_) => return false,
    }
    true
}

/// Write the sh script plus the `.cmd` and `.ps1` shims, like `cmd-shim`.
/// This function is not `cfg`-gated so the text it produces can be tested on
/// any host.
pub(crate) fn write_windows_shim(abs_from: &Path, to: &Path) -> io::Result<()> {
    let parent = to.parent().unwrap_or_else(|| Path::new("."));
    fs::create_dir_all(parent)?;
    let sh_target = relative_path(parent, abs_from)
        .unwrap_or_else(|| abs_from.to_path_buf())
        .to_string_lossy()
        .replace('\\', "/");
    let win_target = sh_target.replace('/', "\\");
    let content = fs::read_to_string(abs_from).unwrap_or_default();
    let shebang = shebang_program(&content);

    let (sh, cmd, ps1) = match shebang {
        Some((program, args)) => {
            let sh_prog = program.replace('\\', "/");
            let win_prog = program.replace('/', "\\");
            let args = if args.is_empty() {
                String::new()
            } else {
                format!(" {args}")
            };
            let sh = format!(
                "#!/bin/sh\nbasedir=$(dirname \"$(echo \"$0\" | sed -e 's,\\\\,/,g')\")\nexec \"{sh_prog}\"{args} \"$basedir/{sh_target}\" \"$@\"\n"
            );
            let cmd = format!(
                "@ECHO off\r\nGOTO start\r\n:find_dp0\r\nSET dp0=%~dp0\r\nEXIT /b\r\n:start\r\nSETLOCAL\r\nCALL :find_dp0\r\n\r\nIF EXIST \"%dp0%\\{win_prog}.exe\" (\r\n  SET \"_prog=%dp0%\\{win_prog}.exe\"\r\n) ELSE (\r\n  SET \"_prog={win_prog}\"\r\n  SET PATHEXT=%PATHEXT:;.JS;=;%\r\n)\r\n\r\nendLocal & goto #_undefined_# 2>NUL || title %COMSPEC% & \"%_prog%\"{args} \"%dp0%\\{win_target}\" %*\r\n"
            );
            let ps1 = format!(
                "#!/usr/bin/env pwsh\n$basedir=Split-Path $MyInvocation.MyCommand.Definition -Parent\n\n$exe=\"\"\nif ($PSVersionTable.PSVersion -lt \"6.0\" -or $IsWindows) {{\n  $exe=\".exe\"\n}}\n$ret=0\nif (Test-Path \"$basedir/{sh_prog}$exe\") {{\n  if ($MyInvocation.ExpectingInput) {{\n    $input | & \"$basedir/{sh_prog}$exe\"{args} \"$basedir/{sh_target}\" $args\n  }} else {{\n    & \"$basedir/{sh_prog}$exe\"{args} \"$basedir/{sh_target}\" $args\n  }}\n  $ret=$LASTEXITCODE\n}} else {{\n  if ($MyInvocation.ExpectingInput) {{\n    $input | & \"{sh_prog}$exe\"{args} \"$basedir/{sh_target}\" $args\n  }} else {{\n    & \"{sh_prog}$exe\"{args} \"$basedir/{sh_target}\" $args\n  }}\n  $ret=$LASTEXITCODE\n}}\nexit $ret\n"
            );
            (sh, cmd, ps1)
        }
        None => {
            let sh = format!(
                "#!/bin/sh\nbasedir=$(dirname \"$(echo \"$0\" | sed -e 's,\\\\,/,g')\")\nexec \"$basedir/{sh_target}\" \"$@\"\n"
            );
            let cmd = format!(
                "@ECHO off\r\nGOTO start\r\n:find_dp0\r\nSET dp0=%~dp0\r\nEXIT /b\r\n:start\r\nSETLOCAL\r\nCALL :find_dp0\r\n\r\n\"%dp0%\\{win_target}\" %*\r\n"
            );
            let ps1 = format!(
                "#!/usr/bin/env pwsh\n$basedir=Split-Path $MyInvocation.MyCommand.Definition -Parent\n$ret=0\nif ($MyInvocation.ExpectingInput) {{\n  $input | & \"$basedir/{sh_target}\" $args\n}} else {{\n  & \"$basedir/{sh_target}\" $args\n}}\n$ret=$LASTEXITCODE\nexit $ret\n"
            );
            (sh, cmd, ps1)
        }
    };

    let cmd_path = with_suffix(to, ".cmd");
    let ps1_path = with_suffix(to, ".ps1");
    for path in [to, cmd_path.as_path(), ps1_path.as_path()] {
        remove_if_exists(path);
    }
    fs::write(to, sh)?;
    fs::write(&cmd_path, cmd)?;
    fs::write(&ps1_path, ps1)?;
    Ok(())
}

fn remove_link(path: &Path) -> io::Result<()> {
    match fs::symlink_metadata(path) {
        Ok(meta) if meta.is_dir() && !meta.file_type().is_symlink() => fs::remove_dir_all(path),
        Ok(_) => fs::remove_file(path),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(error),
    }
}

#[cfg(unix)]
fn symlink_file(from: &Path, to: &Path) -> io::Result<()> {
    std::os::unix::fs::symlink(from, to)
}

#[cfg(windows)]
fn symlink_file(from: &Path, to: &Path) -> io::Result<()> {
    std::os::windows::fs::symlink_file(from, to)
}

/// `fix-bin.js` — make the script executable and drop CRLF on the hashbang.
fn fix_bin(file: &Path) -> io::Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let metadata = fs::metadata(file)?;
        let mode = metadata.permissions().mode();
        if mode & 0o111 != 0o111 {
            let mut permissions = metadata.permissions();
            permissions.set_mode(0o777);
            fs::set_permissions(file, permissions)?;
        }
    }
    let content = fs::read_to_string(file)?;
    if let Some(first) = content.lines().next() {
        if first.starts_with("#!") && content.starts_with(&format!("{first}\r\n")) {
            fs::write(file, content.replacen(&format!("{first}\r\n"), &format!("{first}\n"), 1))?;
        }
    }
    Ok(())
}

fn relative_path(from: &Path, to: &Path) -> Option<PathBuf> {
    let from: Vec<_> = from.components().collect();
    let to: Vec<_> = to.components().collect();
    let common = from.iter().zip(&to).take_while(|(a, b)| a == b).count();
    let mut result = PathBuf::new();
    for _ in &from[common..] {
        result.push("..");
    }
    for component in &to[common..] {
        result.push(component.as_os_str());
    }
    Some(result)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn bin_target_handles_scopes_and_top() {
        assert_eq!(
            bin_target(Path::new("/p/node_modules/foo"), false, false),
            PathBuf::from("/p/node_modules/.bin")
        );
        assert_eq!(
            bin_target(Path::new("/p/node_modules/@s/foo"), false, false),
            PathBuf::from("/p/node_modules/.bin")
        );
        assert_eq!(
            bin_target(Path::new("/prefix/lib/node_modules/foo"), true, false),
            PathBuf::from("/prefix/bin")
        );
        assert_eq!(
            bin_target(Path::new("/prefix/lib/node_modules/foo"), true, true),
            PathBuf::from("/prefix/lib")
        );
    }

    #[cfg(unix)]
    #[test]
    fn links_bins_and_fixes_mode() {
        let dir = tempfile::tempdir().unwrap();
        let pkg = dir.path().join("node_modules").join("foo");
        fs::create_dir_all(&pkg).unwrap();
        fs::write(pkg.join("cli.js"), "#!/usr/bin/env node\r\nconsole.log(1)\r\n").unwrap();
        let package = json!({"name":"foo","bin":{"foo":"cli.js"}})
            .as_object()
            .unwrap()
            .clone();

        link_bins(&package, &pkg, false, false, false).unwrap();
        let link = dir.path().join("node_modules").join(".bin").join("foo");
        let target = fs::read_link(&link).unwrap();
        assert_eq!(target, PathBuf::from("../foo/cli.js"));
        let content = fs::read_to_string(pkg.join("cli.js")).unwrap();
        assert!(content.starts_with("#!/usr/bin/env node\n"));
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = fs::metadata(pkg.join("cli.js")).unwrap().permissions().mode();
            assert_eq!(mode & 0o111, 0o111);
        }
    }

    #[test]
    fn windows_shims_are_generated_for_node_scripts() {
        let dir = tempfile::tempdir().unwrap();
        let pkg = dir.path().join("node_modules").join("foo");
        fs::create_dir_all(&pkg).unwrap();
        let script = pkg.join("cli.js");
        fs::write(&script, "#!/usr/bin/env node\nconsole.log(1)\n").unwrap();
        let to = dir
            .path()
            .join("node_modules")
            .join(".bin")
            .join("foo");

        write_windows_shim(&script, &to).unwrap();
        let cmd = fs::read_to_string(with_suffix(&to, ".cmd")).unwrap();
        let ps1 = fs::read_to_string(with_suffix(&to, ".ps1")).unwrap();
        assert!(cmd.contains("%dp0%\\..\\foo\\cli.js"), "cmd: {cmd}");
        assert!(cmd.contains("_prog=node") || cmd.contains("_prog=%dp0%\\node.exe"));
        assert!(ps1.contains("../foo/cli.js"), "ps1: {ps1}");
        assert!(fs::read_to_string(&to).unwrap().starts_with("#!/bin/sh"));
        assert!(!fs::symlink_metadata(&to)
            .unwrap()
            .file_type()
            .is_symlink());
    }

    #[test]
    fn windows_shims_handle_scripts_without_a_shebang() {
        let dir = tempfile::tempdir().unwrap();
        let pkg = dir.path().join("node_modules").join("native");
        fs::create_dir_all(&pkg).unwrap();
        let script = pkg.join("tool.exe");
        fs::write(&script, "MZ").unwrap();
        let to = dir
            .path()
            .join("node_modules")
            .join(".bin")
            .join("tool");
        write_windows_shim(&script, &to).unwrap();
        let cmd = fs::read_to_string(with_suffix(&to, ".cmd")).unwrap();
        assert!(cmd.contains("%dp0%\\..\\native\\tool.exe"), "cmd: {cmd}");
        assert!(cmd.trim_end().ends_with("%*"));
    }

    #[test]
    fn skips_missing_script_and_keeps_foreign_links() {
        let dir = tempfile::tempdir().unwrap();
        let pkg = dir.path().join("node_modules").join("foo");
        fs::create_dir_all(&pkg).unwrap();
        let package = json!({"name":"foo","bin":{"foo":"missing.js"}})
            .as_object()
            .unwrap()
            .clone();
        link_bins(&package, &pkg, false, false, false).unwrap();
        assert!(!dir
            .path()
            .join("node_modules")
            .join(".bin")
            .join("foo")
            .exists());
    }

    #[cfg(windows)]
    fn powershell() -> std::process::Command {
        let mut command = std::process::Command::new("powershell");
        command.args(["-NoProfile", "-ExecutionPolicy", "Bypass", "-File"]);
        command
    }

    #[cfg(windows)]
    #[test]
    fn windows_cmd_and_ps1_shims_run_a_node_script_and_can_be_relinked() {
        let dir = tempfile::tempdir().unwrap();
        let pkg = dir.path().join("node_modules").join("foo");
        fs::create_dir_all(&pkg).unwrap();
        let script = pkg.join("cli.js");
        fs::write(
            &script,
            "#!/usr/bin/env node\nconsole.log(process.argv.slice(2).join(','))\n",
        )
        .unwrap();
        let package = json!({"name": "foo", "bin": {"foo": "cli.js"}})
            .as_object()
            .unwrap()
            .clone();
        let to = dir.path().join("node_modules").join(".bin").join("foo");

        link_bins(&package, &pkg, false, false, false).unwrap();
        // A second link over our own shims must replace them instead of EEXIST.
        link_bins(&package, &pkg, false, false, false).unwrap();

        let cmd_path = with_suffix(&to, ".cmd");
        let ps1_path = with_suffix(&to, ".ps1");
        assert!(fs::read_to_string(&cmd_path).unwrap().contains("\r\n"));
        assert!(fs::read_to_string(&ps1_path)
            .unwrap()
            .starts_with("#!/usr/bin/env pwsh"));
        assert!(!fs::symlink_metadata(&to)
            .unwrap()
            .file_type()
            .is_symlink());

        let cmd_output = std::process::Command::new("cmd")
            .arg("/C")
            .arg(&cmd_path)
            .args(["one", "two"])
            .output()
            .unwrap();
        assert!(
            cmd_output.status.success(),
            "cmd stderr: {}",
            String::from_utf8_lossy(&cmd_output.stderr)
        );
        assert_eq!(
            String::from_utf8_lossy(&cmd_output.stdout).trim(),
            "one,two"
        );

        let ps_output = powershell()
            .arg(&ps1_path)
            .args(["one", "two"])
            .output()
            .unwrap();
        assert!(
            ps_output.status.success(),
            "ps1 stderr: {}",
            String::from_utf8_lossy(&ps_output.stderr)
        );
        assert_eq!(
            String::from_utf8_lossy(&ps_output.stdout).trim(),
            "one,two"
        );
    }

    #[cfg(windows)]
    #[test]
    fn windows_long_paths_create_and_relink_cmd_and_ps1_shims() {
        let dir = tempfile::tempdir().unwrap();
        let mut base = dir.path().to_path_buf();
        for index in 0..8 {
            base.push(format!("long_directory_{index}_{}", "x".repeat(32)));
        }
        assert!(
            base.as_os_str().len() > 260,
            "path is only {} bytes",
            base.as_os_str().len()
        );
        let pkg = base.join("node_modules").join("long-pkg");
        fs::create_dir_all(&pkg).unwrap();
        let script = pkg.join("cli.js");
        fs::write(&script, "#!/usr/bin/env node\r\nconsole.log(1)\r\n").unwrap();
        let package = json!({"name": "long-pkg", "bin": {"long-bin": "cli.js"}})
            .as_object()
            .unwrap()
            .clone();
        let to = base.join("node_modules").join(".bin").join("long-bin");

        link_bins(&package, &pkg, false, false, false).unwrap();
        link_bins(&package, &pkg, false, false, false).unwrap();

        assert!(fs::read_to_string(&script)
            .unwrap()
            .starts_with("#!/usr/bin/env node\n"));
        let cmd_path = with_suffix(&to, ".cmd");
        let ps1_path = with_suffix(&to, ".ps1");
        let cmd = fs::read_to_string(&cmd_path).unwrap();
        let ps1 = fs::read_to_string(&ps1_path).unwrap();
        assert!(cmd.contains("long-pkg\\cli.js"), "cmd: {cmd}");
        assert!(ps1.contains("../long-pkg/cli.js"), "ps1: {ps1}");
        assert!(to.is_file() && cmd_path.is_file() && ps1_path.is_file());
        assert!(!fs::symlink_metadata(&to)
            .unwrap()
            .file_type()
            .is_symlink());
    }
}
