//! Port of `lib/get.js`.
//!
//! FLAG (`minipass`): `get.stream`/`get.stream.byDigest` return a
//! `std::io::Cursor` over the verified bytes. JS emits `metadata`, `integrity`
//! and `size` events on the stream; here those are fields of `GetResult` from
//! the non-stream callers. The bytes are the same.

use crate::content::read::{self, ContentInfo, ReadOpts};
use crate::entry_index::{self, Entry};
use crate::error::Error;
use crate::memoization as memo;
use std::io::Cursor;
use std::path::Path;

#[derive(Clone, Debug, Default)]
pub struct GetOpts {
    pub integrity: Option<String>,
    pub size: Option<u64>,
    pub memoize: bool,
}

/// The `{ metadata, data, integrity, size }` object.
#[derive(Clone, Debug)]
pub struct GetResult {
    pub data: Vec<u8>,
    pub metadata: Option<serde_json::Value>,
    pub integrity: Option<String>,
    pub size: Option<u64>,
}

/// `get(cache, key, opts)`
pub fn get(cache: &Path, key: &str, opts: &GetOpts) -> Result<GetResult, Error> {
    if let Some((entry, data)) = memo::get(cache, key, opts.memoize) {
        return Ok(GetResult {
            metadata: entry.metadata,
            data,
            integrity: entry.integrity,
            size: entry.size,
        });
    }

    let entry = entry_index::find(cache, key)?
        .ok_or_else(|| Error::not_found(cache, key))?;
    let read_opts = ReadOpts {
        integrity: opts.integrity.clone(),
        size: opts.size,
    };
    let data = read::read(cache, entry.integrity.as_deref().unwrap_or(""), &read_opts)?;
    if opts.memoize {
        memo::put(cache, &entry, &data, true);
    }
    Ok(GetResult {
        data,
        metadata: entry.metadata,
        size: entry.size,
        integrity: entry.integrity,
    })
}

/// `get.byDigest(cache, integrity, opts)`
pub fn by_digest(cache: &Path, integrity: &str, opts: &GetOpts) -> Result<Vec<u8>, Error> {
    if let Some(data) = memo::get_digest(cache, integrity, opts.memoize) {
        return Ok(data);
    }
    let read_opts = ReadOpts {
        integrity: opts.integrity.clone(),
        size: opts.size,
    };
    let data = read::read(cache, integrity, &read_opts)?;
    if opts.memoize {
        memo::put_digest(cache, integrity, &data, true);
    }
    Ok(data)
}

/// `get.stream(cache, key, opts)`
pub fn stream(cache: &Path, key: &str, opts: &GetOpts) -> Result<Cursor<Vec<u8>>, Error> {
    Ok(Cursor::new(get(cache, key, opts)?.data))
}

/// `get.stream.byDigest(cache, integrity, opts)`
pub fn stream_by_digest(
    cache: &Path,
    integrity: &str,
    opts: &GetOpts,
) -> Result<Cursor<Vec<u8>>, Error> {
    Ok(Cursor::new(by_digest(cache, integrity, opts)?))
}

/// `get.info(cache, key, opts)`
pub fn info(cache: &Path, key: &str, opts: &GetOpts) -> Result<Option<Entry>, Error> {
    if let Some((entry, _)) = memo::get(cache, key, opts.memoize) {
        return Ok(Some(entry));
    }
    entry_index::find(cache, key)
}

/// `get.copy(cache, key, dest, opts)`
pub fn copy(cache: &Path, key: &str, dest: &Path, _opts: &GetOpts) -> Result<GetResult, Error> {
    let entry = entry_index::find(cache, key)?
        .ok_or_else(|| Error::not_found(cache, key))?;
    read::copy(cache, entry.integrity.as_deref().unwrap_or(""), dest)?;
    Ok(GetResult {
        data: Vec::new(),
        metadata: entry.metadata,
        size: entry.size,
        integrity: entry.integrity,
    })
}

/// `get.copy.byDigest(cache, integrity, dest, opts)` — returns the integrity.
pub fn copy_by_digest(
    cache: &Path,
    integrity: &str,
    dest: &Path,
    _opts: &GetOpts,
) -> Result<String, Error> {
    read::copy(cache, integrity, dest)?;
    Ok(integrity.to_string())
}

/// `get.hasContent`
pub fn has_content(cache: &Path, integrity: Option<&str>) -> Result<Option<ContentInfo>, Error> {
    read::has_content(cache, integrity)
}
