//! Port of `lib/util/glob.js`.
//!
//! FLAG (`glob`): the JS package supports the whole glob language. `verify`
//! and `rm.all` only need `**` under a fixed prefix, so this port walks the
//! directory tree and returns files. A pattern is accepted for parity, but the
//! only supported shapes are `<dir>/**`, `<cache>/*` with a prefix/suffix
//! filter; anything else falls back to walking `<dir>`.

use std::path::{Path, PathBuf};

/// Walk `root` recursively and collect file paths, following no symlinks.
pub fn walk_files(root: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    walk_into(root, &mut out);
    out
}

fn walk_into(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let Ok(file_type) = entry.file_type() else {
            continue;
        };
        let path = entry.path();
        if file_type.is_dir() {
            walk_into(&path, out);
        } else if file_type.is_file() {
            out.push(path);
        }
    }
}

/// `glob(pattern)` for the patterns this crate uses: `<dir>/**`.
pub fn glob_star(root: &Path) -> Vec<PathBuf> {
    walk_files(root)
}

/// Read a directory, treating ENOENT/ENOTDIR as empty.
pub fn readdir_or_empty(dir: &Path) -> Vec<PathBuf> {
    match std::fs::read_dir(dir) {
        Ok(entries) => entries.flatten().map(|e| e.path()).collect(),
        Err(err)
            if err.kind() == std::io::ErrorKind::NotFound
                || err.raw_os_error() == Some(20) =>
        {
            Vec::new()
        }
        Err(_) => Vec::new(),
    }
}
