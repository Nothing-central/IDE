//! Port of `lib/util/tmp.js`.
//!
//! FLAG (`@npmcli/fs`): `withTempDir` is `tempfile::Builder::tempdir_in`. JS
//! also passes `owner: 'inherit'`; Rust file creation already uses the process
//! umask, and there is no portable "inherit owner" flag.

use crate::error::Error;
use crate::util::cache_dir;
use rand::Rng;
use std::path::{Path, PathBuf};

/// `tmpName(cache, tmpPrefix)` — `crypto.randomUUID()` with dashes.
pub fn tmp_name(cache: &Path, tmp_prefix: Option<&str>) -> PathBuf {
    let mut bytes = [0u8; 16];
    rand::thread_rng().fill(&mut bytes);
    bytes[6] = (bytes[6] & 0x0f) | 0x40;
    bytes[8] = (bytes[8] & 0x3f) | 0x80;
    let hex: String = bytes.iter().map(|b| format!("{b:02x}")).collect();
    let id = format!(
        "{}-{}-{}-{}-{}",
        &hex[0..8],
        &hex[8..12],
        &hex[12..16],
        &hex[16..20],
        &hex[20..32]
    );
    let name = match tmp_prefix {
        Some(prefix) => format!("{prefix}-{id}"),
        None => id,
    };
    cache.join("tmp").join(name)
}

/// `mkdir(cache, opts)` — create `cache/tmp/` and a unique temp directory.
pub fn mkdir(cache: &Path, tmp_prefix: Option<&str>) -> Result<PathBuf, Error> {
    let tmp_dir = cache.join("tmp");
    cache_dir::mkdir(cache)?;
    std::fs::create_dir_all(&tmp_dir)?;
    let prefix = tmp_prefix.unwrap_or("");
    let dir = tempfile::Builder::new()
        .prefix(prefix)
        .tempdir_in(&tmp_dir)?;
    // JS `fs.mkdtemp` returns the path and leaves it behind; `TempDir` would
    // remove it on drop, so keep the directory.
    Ok(dir.keep())
}

/// `withTmp(cache, opts, cb)`
pub fn with_tmp<T>(
    cache: &Path,
    tmp_prefix: Option<&str>,
    cb: impl FnOnce(&Path) -> Result<T, Error>,
) -> Result<T, Error> {
    cache_dir::mkdir(cache)?;
    let dir = tempfile::Builder::new()
        .prefix(tmp_prefix.unwrap_or(""))
        .tempdir_in(cache.join("tmp"))?;
    cb(dir.path())
}
