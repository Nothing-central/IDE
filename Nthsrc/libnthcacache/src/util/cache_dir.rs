//! Port of `lib/util/cache-dir.js`.

use crate::error::Error;
use std::io::Write;
use std::path::Path;

pub const TAG_CONTENT: &str = "Signature: 8a477f597d28d172789f06886806bc55\n# This file is a cache directory tag created by cacache.\n# For information about cache directory tags, see https://bford.info/cachedir/\n";

/// `mkdir(cache)` — create the cache root and write `CACHEDIR.TAG`.
pub fn mkdir(cache: &Path) -> Result<(), Error> {
    std::fs::create_dir_all(cache)?;
    write_tag(cache)
}

/// `writeTag(cache)` — create with `flag: 'wx'`, ignore EEXIST.
pub fn write_tag(cache: &Path) -> Result<(), Error> {
    let path = cache.join("CACHEDIR.TAG");
    match std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&path)
    {
        Ok(mut file) => {
            file.write_all(TAG_CONTENT.as_bytes())?;
            Ok(())
        }
        Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => Ok(()),
        Err(err) => Err(err.into()),
    }
}
