//! Tar support for pacote, built on the Rust `tar` and `flate2` crates.
//!
//! FLAG: the JS `tar` package (node-tar) is not ported line by line. npm uses a
//! small part of it: create a gzipped tarball with `prefix: 'package/'`,
//! `portable: true`, a fixed 1985 mtime and level-9 gzip; extract with
//! `strip: 1`, no chmod and no mtime preservation. Those paths are implemented
//! here. PAX headers, sparse files and hardlinks are not reproduced.

use flate2::read::GzDecoder;
use flate2::write::GzEncoder;
use flate2::{Compression, GzBuilder};
use std::collections::{HashMap, HashSet};
use std::io::{self, Read, Write};
use std::path::{Component, Path, PathBuf};
use tar::{Archive, Builder, EntryType, Header};

/// `new Date('1985-10-26T08:15:00.000Z')` in seconds.
pub const PORTABLE_MTIME: u64 = 499_162_500;

#[derive(Debug, Clone)]
pub struct CreateOptions {
    pub cwd: PathBuf,
    /// e.g. `package/`
    pub prefix: String,
    pub gzip: bool,
    pub mtime: u64,
    /// Paths (relative to `cwd`) that get the executable bits set.
    pub exec_paths: HashSet<String>,
    /// Optional in-memory file overrides keyed by relative path (used by
    /// `DirFetcher` to strip `patchedDependencies` from `package.json`).
    pub overrides: HashMap<String, Vec<u8>>,
}

impl CreateOptions {
    pub fn portable(cwd: impl Into<PathBuf>) -> Self {
        Self {
            cwd: cwd.into(),
            prefix: "package/".to_string(),
            gzip: true,
            mtime: PORTABLE_MTIME,
            exec_paths: HashSet::new(),
            overrides: HashMap::new(),
        }
    }
}

/// `tar.c(options, files)` — returns the tarball bytes.
pub fn create(opts: &CreateOptions, files: &[String]) -> io::Result<Vec<u8>> {
    let mut out = Vec::new();
    {
        let encoder: Box<dyn Write> = if opts.gzip {
            Box::new(
                GzBuilder::new()
                    .mtime(0)
                    .write(out.by_ref(), Compression::new(9)),
            )
        } else {
            Box::new(&mut out)
        };
        let mut builder = Builder::new(encoder);
        // Deterministic metadata like node-tar's `portable`.
        builder.mode(tar::HeaderMode::Deterministic);

        for file in files {
            let relative = file.trim_start_matches("./");
            let stored = format!("{}{}", opts.prefix, relative);
            if let Some(bytes) = opts.overrides.get(relative) {
                let mut mode = std::fs::symlink_metadata(opts.cwd.join(relative))
                    .map(|m| mode_of(&m))
                    .unwrap_or(0o644);
                if opts.exec_paths.contains(relative) {
                    mode |= 0o111;
                }
                let mut header = Header::new_gnu();
                header.set_entry_type(EntryType::Regular);
                header.set_size(bytes.len() as u64);
                header.set_mode(mode);
                header.set_uid(0);
                header.set_gid(0);
                header.set_mtime(opts.mtime);
                header.set_username("").ok();
                header.set_groupname("").ok();
                builder.append_data(&mut header, &stored, bytes.as_slice())?;
                continue;
            }
            let path = opts.cwd.join(relative);
            let Ok(metadata) = std::fs::symlink_metadata(&path) else {
                continue;
            };
            if metadata.file_type().is_symlink() {
                let target = std::fs::read_link(&path)?;
                let mut header = Header::new_gnu();
                header.set_entry_type(EntryType::Symlink);
                header.set_size(0);
                header.set_mode(0o777);
                header.set_uid(0);
                header.set_gid(0);
                header.set_mtime(opts.mtime);
                header.set_username("").ok();
                header.set_groupname("").ok();
                header.set_link_name(target)?;
                header.set_cksum();
                builder.append_data(&mut header, &stored, io::empty())?;
                continue;
            }
            if !metadata.is_file() {
                continue;
            }
            let mode = {
                let mut mode = mode_of(&metadata);
                if opts.exec_paths.contains(relative) {
                    mode |= 0o111;
                }
                mode
            };
            let mut header = Header::new_gnu();
            header.set_entry_type(EntryType::Regular);
            header.set_size(metadata.len());
            header.set_mode(mode);
            header.set_uid(0);
            header.set_gid(0);
            header.set_mtime(opts.mtime);
            header.set_username("").ok();
            header.set_groupname("").ok();
            let mut file = std::fs::File::open(&path)?;
            builder.append_data(&mut header, &stored, &mut file)?;
        }
        builder.finish()?;
    }
    Ok(out)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EntryKind {
    File,
    Directory,
    Symlink,
    Other,
}

#[derive(Debug, Clone)]
pub struct Entry {
    pub path: String,
    pub mode: u32,
    pub kind: EntryKind,
}

pub struct ExtractOptions {
    pub strip: usize,
    pub file_mode: u32,
    pub dir_mode: u32,
    pub umask: u32,
    pub exec_paths: HashSet<String>,
    /// Return false to skip an entry. May rewrite `entry.path`.
    pub filter: Option<Box<dyn FnMut(&mut Entry) -> bool>>,
}

impl Default for ExtractOptions {
    fn default() -> Self {
        Self {
            strip: 1,
            file_mode: 0o666,
            dir_mode: 0o777,
            umask: 0,
            exec_paths: HashSet::new(),
            filter: None,
        }
    }
}

#[derive(Debug, Clone)]
pub struct TarEntryInfo {
    pub path: String,
    pub size: u64,
    pub mode: u32,
}

/// `tar.t({ onentry })` — lists entries (with byte size and mode) in a tarball.
pub fn list_entries(data: &[u8]) -> io::Result<Vec<TarEntryInfo>> {
    let reader: Box<dyn Read> = if data.starts_with(&[0x1f, 0x8b]) {
        Box::new(GzDecoder::new(data))
    } else {
        Box::new(data)
    };
    let mut archive = Archive::new(reader);
    let mut entries = Vec::new();
    for entry in archive.entries()? {
        let entry = entry?;
        let path_bytes = entry.path_bytes().to_vec();
        let path = String::from_utf8_lossy(&path_bytes)
            .trim_start_matches("./")
            .replace('\\', "/");
        if path.is_empty() {
            continue;
        }
        let size = entry.header().size().unwrap_or(0);
        let mode = entry.header().mode().unwrap_or(0o644);
        entries.push(TarEntryInfo { path, size, mode });
    }
    Ok(entries)
}

/// `tar.x({ cwd, strip, noChmod, noMtime, filter })` — returns the paths written.
pub fn extract(data: &[u8], dest: &Path, mut opts: ExtractOptions) -> io::Result<Vec<String>> {
    let mut extracted = Vec::new();
    let reader: Box<dyn Read> = if data.starts_with(&[0x1f, 0x8b]) {
        Box::new(GzDecoder::new(data))
    } else {
        Box::new(data)
    };
    let mut archive = Archive::new(reader);

    for entry in archive.entries()? {
        let mut entry = entry?;
        let path_bytes = entry.path_bytes().to_vec();
        let raw = String::from_utf8_lossy(&path_bytes)
            .trim_start_matches("./")
            .replace('\\', "/");
        if raw.is_empty() {
            continue;
        }
        let kind = match entry.header().entry_type() {
            EntryType::Regular | EntryType::Continuous => EntryKind::File,
            EntryType::Directory => EntryKind::Directory,
            EntryType::Symlink | EntryType::Link => EntryKind::Symlink,
            _ => EntryKind::Other,
        };
        let mut info = Entry {
            path: strip_components(&raw, opts.strip),
            mode: entry.header().mode().unwrap_or(0o644),
            kind,
        };
        if info.path.is_empty() {
            continue;
        }
        if let Some(filter) = opts.filter.as_mut() {
            if !filter(&mut info) {
                continue;
            }
        }
        if info.kind == EntryKind::Symlink || info.kind == EntryKind::Other {
            continue;
        }
        let Some(target) = safe_join(dest, &info.path) else {
            continue;
        };
        if info.kind == EntryKind::Directory {
            std::fs::create_dir_all(&target)?;
            set_mode(&target, info.mode, opts.dir_mode, opts.umask, 0);
            extracted.push(info.path.clone());
            continue;
        }
        if let Some(parent) = target.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let mut buffer = Vec::new();
        entry.read_to_end(&mut buffer)?;
        std::fs::write(&target, buffer)?;
        let exe = if opts.exec_paths.contains(&info.path) {
            0o111
        } else {
            0
        };
        set_mode(&target, info.mode, opts.file_mode, opts.umask, exe);
        extracted.push(info.path.clone());
    }
    Ok(extracted)
}

fn set_mode(path: &Path, archived: u32, minimum: u32, umask: u32, extra: u32) {
    let mode = (((archived | minimum) & !umask) | extra | 0o600) & 0o777;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode));
    }
    #[cfg(not(unix))]
    {
        let _ = (path, mode);
    }
}

#[cfg(unix)]
fn mode_of(metadata: &std::fs::Metadata) -> u32 {
    use std::os::unix::fs::PermissionsExt;
    metadata.permissions().mode() & 0o777
}

#[cfg(not(unix))]
fn mode_of(_metadata: &std::fs::Metadata) -> u32 {
    0o644
}

fn strip_components(path: &str, count: usize) -> String {
    path.split('/').skip(count).collect::<Vec<_>>().join("/")
}

fn safe_join(dest: &Path, relative: &str) -> Option<PathBuf> {
    let candidate = Path::new(relative);
    if candidate.components().any(|c| {
        matches!(
            c,
            Component::ParentDir | Component::RootDir | Component::Prefix(_)
        )
    }) {
        return None;
    }
    Some(dest.join(candidate))
}

/// List the entries of a tarball without writing them.
pub fn list(data: &[u8]) -> io::Result<Vec<Entry>> {
    let reader: Box<dyn Read> = if data.starts_with(&[0x1f, 0x8b]) {
        Box::new(GzDecoder::new(data))
    } else {
        Box::new(data)
    };
    let mut archive = Archive::new(reader);
    let mut entries = Vec::new();
    for entry in archive.entries()? {
        let entry = entry?;
        let raw = String::from_utf8_lossy(&entry.path_bytes())
            .trim_start_matches("./")
            .to_string();
        let kind = match entry.header().entry_type() {
            EntryType::Regular | EntryType::Continuous => EntryKind::File,
            EntryType::Directory => EntryKind::Directory,
            EntryType::Symlink | EntryType::Link => EntryKind::Symlink,
            _ => EntryKind::Other,
        };
        entries.push(Entry {
            path: raw,
            mode: entry.header().mode().unwrap_or(0),
            kind,
        });
    }
    Ok(entries)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn create_and_extract_round_trip() {
        let src = tempfile::tempdir().unwrap();
        std::fs::write(src.path().join("index.js"), "console.log(1)\n").unwrap();
        std::fs::create_dir(src.path().join("lib")).unwrap();
        std::fs::write(src.path().join("lib/a.js"), "a\n").unwrap();
        std::fs::write(src.path().join("cli.js"), "#!/usr/bin/env node\n").unwrap();

        let mut opts = CreateOptions::portable(src.path());
        opts.exec_paths.insert("cli.js".to_string());
        let data = create(
            &opts,
            &[
                "index.js".to_string(),
                "lib/a.js".to_string(),
                "cli.js".to_string(),
            ],
        )
        .unwrap();
        assert!(data.starts_with(&[0x1f, 0x8b]));

        let listed = list(&data).unwrap();
        assert!(listed.iter().any(|e| e.path == "package/index.js"));
        assert!(listed.iter().any(|e| e.path == "package/lib/a.js"));

        let dest = tempfile::tempdir().unwrap();
        let extracted = extract(
            &data,
            dest.path(),
            ExtractOptions {
                exec_paths: ["cli.js".to_string()].into_iter().collect(),
                ..Default::default()
            },
        )
        .unwrap();
        assert!(extracted.contains(&"index.js".to_string()));
        assert_eq!(
            std::fs::read_to_string(dest.path().join("lib/a.js")).unwrap(),
            "a\n"
        );
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(dest.path().join("cli.js"))
                .unwrap()
                .permissions()
                .mode();
            assert_eq!(mode & 0o111, 0o111);
        }
    }

    #[test]
    fn extract_filter_can_skip_and_rename() {
        let src = tempfile::tempdir().unwrap();
        std::fs::write(src.path().join(".gitignore"), "x\n").unwrap();
        std::fs::write(src.path().join("a.js"), "a\n").unwrap();
        let data = create(
            &CreateOptions::portable(src.path()),
            &[".gitignore".to_string(), "a.js".to_string()],
        )
        .unwrap();

        let dest = tempfile::tempdir().unwrap();
        let extracted = extract(
            &data,
            dest.path(),
            ExtractOptions {
                filter: Some(Box::new(|entry| {
                    if entry.path == ".gitignore" {
                        entry.path = ".npmignore".to_string();
                    }
                    entry.path != "skip"
                })),
                ..Default::default()
            },
        )
        .unwrap();
        assert!(extracted.contains(&".npmignore".to_string()));
        assert!(dest.path().join(".npmignore").exists());
    }

    #[test]
    fn refuses_parent_traversal() {
        assert!(safe_join(Path::new("/tmp/x"), "../evil").is_none());
        assert!(safe_join(Path::new("/tmp/x"), "a/../b").is_none());
        assert!(safe_join(Path::new("/tmp/x"), "a/b").is_some());
    }
}
