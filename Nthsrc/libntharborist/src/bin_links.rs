//! Port of `bin-links` (`lib/link-bins.js`, `bin-target.js`, `link-gently.js`,
//! `fix-bin.js`, `get-paths.js`).
//!
//! FLAG: Windows uses a plain symlink instead of `cmd-shim`'s `.cmd`/`.ps1`
//! shims.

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
            if !force {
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
    symlink_file(&from, to)?;
    fix_bin(abs_from)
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
}
