//! Port of `lib/rm.js`.

use crate::content::rm::rm as content_rm;
use crate::entry_index;
use crate::error::Error;
use crate::memoization;
use std::path::Path;

/// `rm.entry(cache, key, opts)`
pub fn entry(cache: &Path, key: &str, remove_fully: bool) -> Result<(), Error> {
    memoization::clear_memoized();
    entry_index::delete(cache, key, remove_fully)
}

/// `rm.content(cache, integrity)`
pub fn content(cache: &Path, integrity: &str) -> Result<bool, Error> {
    memoization::clear_memoized();
    content_rm(cache, integrity)
}

/// `rm.all(cache)`
pub fn all(cache: &Path) -> Result<(), Error> {
    memoization::clear_memoized();
    let Ok(entries) = std::fs::read_dir(cache) else {
        return Ok(());
    };
    for entry in entries.flatten() {
        let name = entry.file_name();
        let name = name.to_string_lossy();
        if name.starts_with("content-v") || name.starts_with("index-v") {
            let path = entry.path();
            match entry.file_type() {
                Ok(file_type) if file_type.is_dir() => {
                    let _ = std::fs::remove_dir_all(&path);
                }
                _ => {
                    let _ = std::fs::remove_file(&path);
                }
            }
        }
    }
    let _ = std::fs::remove_file(cache.join("CACHEDIR.TAG"));
    Ok(())
}
