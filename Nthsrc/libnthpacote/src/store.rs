//! Extracted package store used by `Fetcher::extract`.
//!
//! The store lives inside the configured cache directory (so it is isolated
//! with the rest of the cache). Each entry is keyed by the verified tarball
//! integrity plus every option that changes extraction output. Entries are
//! written to a temporary directory, verified by extraction success, marked
//! with an ok file, and then atomically renamed into place. A later run only
//! trusts an entry that has the marker file.
//!
//! Script-less packages are placed as hardlinks to read-only store files
//! (write bits cleared). An in-place edit of a hardlinked file in
//! `node_modules` fails with EACCES, and an atomic rename replaces only the
//! `node_modules` path, so the store copy cannot be changed through
//! `node_modules`. Packages that run install lifecycle scripts are copied and
//! restored writable; copies are also used when the caller forces them (root
//! install scripts, patch-package, or `NTH_STORE_COPY=1`) or when hardlinks
//! are not supported. A copy is always independent of the store.

use libnthtar::ExtractOptions;
use std::collections::HashSet;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

pub const MARKER: &str = ".nth-store-ok";
const FILES_LIST: &str = ".nth-store-files";
const STORE_DIR: &str = "_nth_store";
const STORE_VERSION: &str = "v1";

static TMP_COUNTER: AtomicU64 = AtomicU64::new(0);

/// Everything about extraction that changes the output tree.
#[derive(Clone, Debug, Default)]
pub struct PlacementParams {
    pub fmode: u32,
    pub dmode: u32,
    pub umask: u32,
    pub allow_git_ignore: bool,
    pub exec_paths: HashSet<String>,
}

/// `tar.x` options with pacote's extraction filter.
pub fn extract_options(params: &PlacementParams) -> ExtractOptions {
    let allow_git_ignore = params.allow_git_ignore;
    let mut saw_ignores: HashSet<String> = HashSet::new();
    ExtractOptions {
        strip: 1,
        file_mode: params.fmode,
        dir_mode: params.dmode,
        umask: params.umask,
        exec_paths: params.exec_paths.clone(),
        filter: Some(Box::new(move |entry| {
            if entry.kind != libnthtar::EntryKind::File {
                return false;
            }
            let base = entry.path.rsplit('/').next().unwrap_or(&entry.path).to_string();
            if base == ".npmignore" {
                saw_ignores.insert(entry.path.clone());
            } else if base == ".gitignore" && !allow_git_ignore {
                let renamed = entry.path.trim_end_matches(".gitignore").to_string() + ".npmignore";
                if saw_ignores.contains(&renamed) {
                    return false;
                }
                entry.path = renamed;
            }
            true
        })),
    }
}

fn fnv1a(bytes: &[u8], hash: &mut u64) {
    for &b in bytes {
        *hash ^= b as u64;
        *hash = hash.wrapping_mul(0x100000001b3);
    }
}

/// Store key for a tarball integrity and extraction options.
pub fn key(integrity: &str, params: &PlacementParams) -> String {
    let sanitized: String = integrity
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '_'
            }
        })
        .collect();
    let mut hash: u64 = 0xcbf29ce484222325;
    fnv1a(&params.fmode.to_le_bytes(), &mut hash);
    fnv1a(&params.dmode.to_le_bytes(), &mut hash);
    fnv1a(&params.umask.to_le_bytes(), &mut hash);
    fnv1a(&[params.allow_git_ignore as u8], &mut hash);
    let mut execs: Vec<&str> = params.exec_paths.iter().map(String::as_str).collect();
    execs.sort_unstable();
    for exec in execs {
        fnv1a(exec.as_bytes(), &mut hash);
        fnv1a(&[0], &mut hash);
    }
    format!("{sanitized}-{hash:016x}")
}

pub fn entry_path(cache: &Path, key: &str) -> PathBuf {
    cache.join(STORE_DIR).join(STORE_VERSION).join(key)
}

/// True when `entry` has the completion marker for `key`. A crash before the
/// atomic rename leaves only a temp directory, never a marked entry.
pub fn is_valid(entry: &Path, key: &str) -> bool {
    parse_marker(entry).is_some_and(|(marker_key, _)| marker_key == key)
}

fn parse_marker(entry: &Path) -> Option<(String, bool)> {
    let contents = fs::read_to_string(entry.join(MARKER)).ok()?;
    let line = contents.trim_end_matches('\n');
    let (marker_key, mode) = line.split_once('\t')?;
    Some((marker_key.to_string(), mode == "copy"))
}

/// True when the package runs install lifecycle scripts and must be copied
/// into node_modules instead of hardlinked.
pub fn requires_copy(entry: &Path) -> bool {
    parse_marker(entry).map(|(_, copy)| copy).unwrap_or(true)
}

fn package_has_install_scripts(dir: &Path) -> bool {
    let Ok(text) = fs::read_to_string(dir.join("package.json")) else {
        return true;
    };
    let Ok(value) = serde_json::from_str::<serde_json::Value>(&text) else {
        return true;
    };
    let Some(scripts) = value.get("scripts").and_then(|v| v.as_object()) else {
        return false;
    };
    ["preinstall", "install", "postinstall"]
        .iter()
        .any(|event| scripts.get(*event).is_some_and(|v| v.is_string()))
}

/// Extract `data` into the store atomically and return the entry path.
pub fn populate(
    data: &[u8],
    cache: &Path,
    key: &str,
    params: &PlacementParams,
) -> io::Result<PathBuf> {
    let final_dir = entry_path(cache, key);
    if is_valid(&final_dir, key) {
        return Ok(final_dir);
    }
    let tmp_root = cache.join(STORE_DIR).join("tmp");
    fs::create_dir_all(&tmp_root)?;
    let seq = TMP_COUNTER.fetch_add(1, Ordering::Relaxed);
    let tmp_dir = tmp_root.join(format!("{}-{}", std::process::id(), seq));
    let _ = fs::remove_dir_all(&tmp_dir);
    fs::create_dir_all(&tmp_dir)?;
    let result = (|| -> io::Result<()> {
        libnthtar::extract(data, &tmp_dir, extract_options(params))?;
        let copy = package_has_install_scripts(&tmp_dir);
        let mut listing: Vec<u8> = Vec::new();
        make_store_files_read_only(&tmp_dir, &tmp_dir, &mut listing)?;
        fs::write(tmp_dir.join(FILES_LIST), &listing)?;
        fs::write(
            tmp_dir.join(MARKER),
            format!("{key}\t{}\n", if copy { "copy" } else { "link" }),
        )?;
        if let Some(parent) = final_dir.parent() {
            fs::create_dir_all(parent)?;
        }
        match fs::rename(&tmp_dir, &final_dir) {
            Ok(()) => Ok(()),
            Err(_) if is_valid(&final_dir, key) => {
                let _ = fs::remove_dir_all(&tmp_dir);
                Ok(())
            }
            Err(_) => {
                // A stale invalid directory can block the rename. Remove it
                // and retry once; it has no marker so no run trusts it.
                if final_dir.exists() && !is_valid(&final_dir, key) {
                    let _ = fs::remove_dir_all(&final_dir);
                    if fs::rename(&tmp_dir, &final_dir).is_ok() {
                        return Ok(());
                    }
                }
                let _ = fs::remove_dir_all(&tmp_dir);
                Err(io::Error::new(
                    io::ErrorKind::Other,
                    "could not publish extracted package store entry",
                ))
            }
        }
    })();
    match result {
        Ok(()) => Ok(final_dir),
        Err(err) => {
            let _ = fs::remove_dir_all(&tmp_dir);
            Err(err)
        }
    }
}

fn make_store_files_read_only(
    root: &Path,
    dir: &Path,
    listing: &mut Vec<u8>,
) -> io::Result<()> {
    for item in fs::read_dir(dir)? {
        let item = item?;
        let file_type = item.file_type()?;
        let path = item.path();
        let relative = path
            .strip_prefix(root)
            .unwrap_or(&path)
            .to_string_lossy()
            .replace('\\', "/");
        if file_type.is_dir() {
            listing.push(b'd');
            listing.extend_from_slice(relative.as_bytes());
            listing.push(0);
            make_store_files_read_only(root, &path, listing)?;
        } else if file_type.is_file() {
            listing.push(b'f');
            listing.extend_from_slice(relative.as_bytes());
            listing.push(0);
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                if let Ok(meta) = item.metadata() {
                    let mode = meta.permissions().mode() & !0o222;
                    let _ = fs::set_permissions(&path, fs::Permissions::from_mode(mode));
                }
            }
        }
    }
    Ok(())
}

/// Place the files of one store entry into `dest`.
pub fn place_from_store(entry: &Path, dest: &Path) -> io::Result<()> {
    place_from_store_opt(entry, dest, false)
}

/// Place the files of one store entry into `dest`. With `force_copy`, every
/// file is copied and restored writable even for script-less packages.
pub fn place_from_store_opt(entry: &Path, dest: &Path, force_copy: bool) -> io::Result<()> {
    place_many(&[(entry.to_path_buf(), dest.to_path_buf())], force_copy)
}

/// Place several store entries into their destinations with one shared
/// parallel worker pool.
pub fn place_many(items: &[(PathBuf, PathBuf)], force_copy: bool) -> io::Result<()> {
    let mut files: Vec<(PathBuf, PathBuf, bool)> = Vec::new();
    for (entry, dest) in items {
        let copy = force_copy || requires_copy(entry);
        fs::create_dir_all(dest)?;
        match fs::read(entry.join(FILES_LIST)) {
            Ok(listing) => {
                for record in listing.split(|&b| b == 0) {
                    let Some((&kind, path_bytes)) = record.split_first() else {
                        continue;
                    };
                    if path_bytes.is_empty() {
                        continue;
                    }
                    let src_path = join_rel(entry, path_bytes);
                    let dest_path = join_rel(dest, path_bytes);
                    if kind == b'd' {
                        fs::create_dir_all(&dest_path)?;
                    } else if kind == b'f' {
                        files.push((src_path, dest_path, copy));
                    }
                }
            }
            Err(_) => {
                let mut found: Vec<(PathBuf, PathBuf)> = Vec::new();
                collect_files(entry, dest, &mut found)?;
                for (src, dst) in found {
                    files.push((src, dst, copy));
                }
            }
        }
    }
    place_files(files, force_copy)
}

#[cfg(unix)]
fn join_rel(base: &Path, bytes: &[u8]) -> PathBuf {
    use std::os::unix::ffi::OsStrExt;
    base.join(std::ffi::OsStr::from_bytes(bytes))
}

#[cfg(not(unix))]
fn join_rel(base: &Path, bytes: &[u8]) -> PathBuf {
    let relative = String::from_utf8_lossy(bytes);
    base.join(relative.as_ref())
}

fn place_files(files: Vec<(PathBuf, PathBuf, bool)>, force_copy: bool) -> io::Result<()> {
    let started = crate::timing::start();
    let threads = if files.len() > 256 {
        std::thread::available_parallelism()
            .map(|n| n.get())
            .unwrap_or(1)
            .min(8)
    } else {
        1
    };
    let result = if threads <= 1 {
        let mut result = Ok(());
        for (src, dst, copy) in &files {
            if let Err(err) = place_one(src, dst, *copy || force_copy) {
                result = Err(err);
                break;
            }
        }
        result
    } else {
        let failed = std::sync::atomic::AtomicBool::new(false);
        let error: std::sync::Mutex<Option<io::Error>> = std::sync::Mutex::new(None);
        let chunk = files.len().div_ceil(threads);
        std::thread::scope(|scope| {
            for worker in 0..threads {
                let start = worker * chunk;
                let end = ((worker + 1) * chunk).min(files.len());
                if start >= end {
                    break;
                }
                let files = &files;
                let failed = &failed;
                let error = &error;
                scope.spawn(move || {
                    for index in start..end {
                        if failed.load(Ordering::Relaxed) {
                            break;
                        }
                        let (src, dst, copy) = &files[index];
                        if let Err(err) = place_one(src, dst, *copy || force_copy) {
                            failed.store(true, Ordering::Relaxed);
                            if let Ok(mut slot) = error.lock() {
                                if slot.is_none() {
                                    *slot = Some(err);
                                }
                            }
                            break;
                        }
                    }
                });
            }
        });
        match error.into_inner() {
            Ok(Some(err)) => Err(err),
            _ => Ok(()),
        }
    };
    crate::timing::trace(format_args!(
        "place_files n={} threads={} ms={}",
        files.len(),
        threads,
        started.map(|t| t.elapsed().as_millis()).unwrap_or(0)
    ));
    result
}

fn collect_files(
    src: &Path,
    dest: &Path,
    files: &mut Vec<(PathBuf, PathBuf)>,
) -> io::Result<()> {
    for item in fs::read_dir(src)? {
        let item = item?;
        let name = item.file_name();
        if name == std::ffi::OsStr::new(MARKER)
            || name == std::ffi::OsStr::new(FILES_LIST)
        {
            continue;
        }
        let src_path = item.path();
        let dest_path = dest.join(&name);
        let file_type = item.file_type()?;
        if file_type.is_dir() {
            fs::create_dir_all(&dest_path)?;
            collect_files(&src_path, &dest_path, files)?;
        } else if file_type.is_file() {
            files.push((src_path, dest_path));
        }
    }
    Ok(())
}

fn place_one(src: &Path, dest: &Path, copy: bool) -> io::Result<()> {
    if !copy {
        match fs::hard_link(src, dest) {
            Ok(()) => return Ok(()),
            Err(err) if err.kind() == io::ErrorKind::AlreadyExists => {
                let _ = fs::remove_file(dest);
                if fs::hard_link(src, dest).is_ok() {
                    return Ok(());
                }
            }
            Err(_) => {}
        }
    }
    copy_file(src, dest)?;
    // Store files have their write bits cleared so hardlinks cannot be edited
    // in place. Copies (script packages, or hardlink fallback) are restored
    // to the writable mode extraction gives npm packages.
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if let Ok(meta) = fs::metadata(src) {
            let mode = (meta.permissions().mode() | 0o200) & 0o777;
            let _ = fs::set_permissions(dest, fs::Permissions::from_mode(mode));
        }
    }
    Ok(())
}

#[cfg(target_os = "linux")]
fn copy_file(src: &Path, dest: &Path) -> io::Result<()> {
    use std::os::unix::io::AsRawFd;
    let source = fs::File::open(src)?;
    let target = fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .open(dest)?;
    let mut offset: libc::off_t = 0;
    loop {
        let copied = unsafe {
            libc::copy_file_range(
                source.as_raw_fd(),
                &mut offset,
                target.as_raw_fd(),
                std::ptr::null_mut(),
                1 << 30,
                0,
            )
        };
        if copied > 0 {
            continue;
        }
        if copied == 0 {
            return Ok(());
        }
        let err = io::Error::last_os_error();
        if err.kind() == io::ErrorKind::Interrupted {
            continue;
        }
        // Fall back when copy_file_range is not supported by either file
        // system (for example, some cross-device copies).
        if matches!(err.raw_os_error(), Some(libc::EXDEV) | Some(libc::EOPNOTSUPP) | Some(libc::EINVAL) | Some(libc::ENOSYS)) {
            let copied = fs::copy(src, dest)?;
            let _ = copied;
            return Ok(());
        }
        return Err(err);
    }
}

#[cfg(not(target_os = "linux"))]
fn copy_file(src: &Path, dest: &Path) -> io::Result<()> {
    fs::copy(src, dest).map(|_| ())
}

#[cfg(test)]
mod tests {
    use super::*;
    use libnthtar::CreateOptions;

    fn fixture() -> (tempfile::TempDir, Vec<u8>) {
        let dir = tempfile::tempdir().unwrap();
        fs::create_dir_all(dir.path().join("lib")).unwrap();
        fs::write(
            dir.path().join("package.json"),
            r#"{"name":"store-fixture","version":"1.0.0"}"#,
        )
        .unwrap();
        fs::write(dir.path().join("index.js"), "module.exports = 'original'\n").unwrap();
        fs::write(dir.path().join("lib/a.js"), "a\n").unwrap();
        let data = libnthtar::create(
            &CreateOptions::portable(dir.path()),
            &[
                "package.json".to_string(),
                "index.js".to_string(),
                "lib/a.js".to_string(),
            ],
        )
        .unwrap();
        (dir, data)
    }

    #[test]
    fn editing_node_modules_does_not_change_store_copy() {
        let (_src, data) = fixture();
        let cache = tempfile::tempdir().unwrap();
        let params = PlacementParams::default();
        let key = key("sha512-store-test", &params);
        let entry = populate(&data, cache.path(), &key, &params).unwrap();
        assert!(is_valid(&entry, &key));
        assert!(!requires_copy(&entry));

        let dest = tempfile::tempdir().unwrap();
        place_from_store(&entry, dest.path()).unwrap();
        let installed = dest.path().join("index.js");
        let installed_meta = fs::metadata(&installed).unwrap();
        let store_meta = fs::metadata(entry.join("index.js")).unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::MetadataExt;
            // Script-less packages are hardlinked from the read-only store.
            assert_eq!(installed_meta.ino(), store_meta.ino());
            assert_eq!(installed_meta.mode() & 0o222, 0);
        }
        // An in-place edit of the shared inode is denied, so the store copy
        // cannot be changed through node_modules.
        let err = fs::write(&installed, "modified\n").unwrap_err();
        #[cfg(unix)]
        assert_eq!(err.kind(), io::ErrorKind::PermissionDenied);
        #[cfg(not(unix))]
        let _ = err;
        assert_eq!(
            fs::read_to_string(entry.join("index.js")).unwrap(),
            "module.exports = 'original'\n"
        );
        let dest2 = tempfile::tempdir().unwrap();
        place_from_store(&entry, dest2.path()).unwrap();
        assert_eq!(
            fs::read_to_string(dest2.path().join("index.js")).unwrap(),
            "module.exports = 'original'\n"
        );
        assert_eq!(
            fs::read_to_string(dest2.path().join("lib/a.js")).unwrap(),
            "a\n"
        );
        assert!(!dest2.path().join(MARKER).exists());
    }

    #[test]
    fn forced_copy_keeps_store_untouched_and_is_writable() {
        let (_src, data) = fixture();
        let cache = tempfile::tempdir().unwrap();
        let params = PlacementParams::default();
        let key = key("sha512-force-copy-test", &params);
        let entry = populate(&data, cache.path(), &key, &params).unwrap();
        assert!(!requires_copy(&entry));
        let dest = tempfile::tempdir().unwrap();
        place_from_store_opt(&entry, dest.path(), true).unwrap();
        let installed = dest.path().join("index.js");
        #[cfg(unix)]
        {
            use std::os::unix::fs::MetadataExt;
            assert_ne!(
                fs::metadata(&installed).unwrap().ino(),
                fs::metadata(entry.join("index.js")).unwrap().ino()
            );
        }
        fs::write(&installed, "patched by root script\n").unwrap();
        assert_eq!(
            fs::read_to_string(entry.join("index.js")).unwrap(),
            "module.exports = 'original'\n"
        );
    }

    #[test]
    fn script_packages_are_copied_and_edits_stay_local() {
        let (_src, _data) = fixture();
        let dir = tempfile::tempdir().unwrap();
        fs::write(
            dir.path().join("package.json"),
            r#"{"name":"script-pkg","version":"1.0.0","scripts":{"postinstall":"node build.js"}}"#,
        )
        .unwrap();
        fs::write(dir.path().join("index.js"), "original\n").unwrap();
        let data = libnthtar::create(
            &CreateOptions::portable(dir.path()),
            &["package.json".to_string(), "index.js".to_string()],
        )
        .unwrap();
        let cache = tempfile::tempdir().unwrap();
        let params = PlacementParams::default();
        let key = key("sha512-script-test", &params);
        let entry = populate(&data, cache.path(), &key, &params).unwrap();
        assert!(requires_copy(&entry));

        let dest = tempfile::tempdir().unwrap();
        place_from_store(&entry, dest.path()).unwrap();
        let installed = dest.path().join("index.js");
        #[cfg(unix)]
        {
            use std::os::unix::fs::MetadataExt;
            assert_ne!(
                fs::metadata(&installed).unwrap().ino(),
                fs::metadata(entry.join("index.js")).unwrap().ino()
            );
        }
        fs::write(&installed, "changed by script\n").unwrap();
        assert_eq!(
            fs::read_to_string(entry.join("index.js")).unwrap(),
            "original\n"
        );
    }

    #[test]
    fn incomplete_entries_and_temp_dirs_are_not_trusted() {
        let (_src, data) = fixture();
        let cache = tempfile::tempdir().unwrap();
        let params = PlacementParams::default();
        let key = key("sha512-crash-test", &params);
        // Simulate a half-written final directory without a marker and a
        // leftover temp directory from a killed process.
        let stale = entry_path(cache.path(), &key);
        fs::create_dir_all(&stale).unwrap();
        fs::write(stale.join("index.js"), "half written\n").unwrap();
        let tmp = cache.path().join(STORE_DIR).join("tmp").join("999-0");
        fs::create_dir_all(&tmp).unwrap();
        fs::write(tmp.join("index.js"), "half written\n").unwrap();

        assert!(!is_valid(&stale, &key));
        let entry = populate(&data, cache.path(), &key, &params).unwrap();
        assert!(is_valid(&entry, &key));
        assert_eq!(
            fs::read_to_string(entry.join("index.js")).unwrap(),
            "module.exports = 'original'\n"
        );
    }

    #[test]
    fn key_depends_on_options() {
        let a = PlacementParams::default();
        let mut b = PlacementParams::default();
        b.allow_git_ignore = true;
        assert_ne!(key("sha512-x", &a), key("sha512-x", &b));
    }
}
