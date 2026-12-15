//! Port of `lib/put.js`.
//!
//! FLAG (`minipass`): `put.stream` is a `Write` value. Call `finish()` to write
//! the content and the index entry and to get the integrity. JS emits
//! `integrity` and `size` events after flush; the return value of `finish()`
//! carries both.

use crate::content::write::{self, ContentWriteStream, WriteOpts};
use crate::entry_index::{self, InsertOpts};
use crate::error::Error;
use crate::memoization as memo;
use libnthssri::Integrity;
use std::io::{self, Write};
use std::path::Path;

#[derive(Clone, Debug, Default)]
pub struct PutOpts {
    pub metadata: Option<serde_json::Value>,
    pub size: Option<u64>,
    pub integrity: Option<String>,
    pub algorithms: Vec<String>,
    pub tmp_prefix: Option<String>,
    pub memoize: bool,
    pub time: Option<u64>,
}

impl PutOpts {
    fn write_opts(&self) -> WriteOpts {
        WriteOpts {
            algorithms: if self.algorithms.is_empty() {
                vec!["sha512".to_string()]
            } else {
                self.algorithms.clone()
            },
            size: self.size,
            integrity: self.integrity.clone(),
            tmp_prefix: self.tmp_prefix.clone(),
            integrity_emitter: false,
        }
    }
}

/// `put(cache, key, data, opts)` — returns the integrity.
pub fn put(
    cache: &Path,
    key: &str,
    data: &[u8],
    opts: &PutOpts,
) -> Result<Integrity, Error> {
    let res = write::write(cache, data, &opts.write_opts())?;
    let insert_opts = InsertOpts {
        metadata: opts.metadata.clone(),
        size: Some(res.size),
        time: opts.time,
    };
    let entry = entry_index::insert(cache, key, Some(&res.integrity.to_string()), &insert_opts)?;
    if opts.memoize {
        if let Some(entry) = &entry {
            memo::put(cache, entry, data, true);
        }
    }
    Ok(res.integrity)
}

/// `put.stream(cache, key, opts)`
pub struct PutStream {
    cache: std::path::PathBuf,
    key: String,
    opts: PutOpts,
    content: ContentWriteStream,
    buffered: Vec<u8>,
}

impl PutStream {
    pub fn new(cache: &Path, key: &str, opts: &PutOpts) -> Result<Self, Error> {
        let content = ContentWriteStream::new(cache, opts.write_opts())?;
        Ok(PutStream {
            cache: cache.to_path_buf(),
            key: key.to_string(),
            opts: opts.clone(),
            content,
            buffered: Vec::new(),
        })
    }

    /// Flush the content stream and write the index entry.
    pub fn finish(self) -> Result<Integrity, Error> {
        let cache = self.cache;
        let key = self.key;
        let opts = self.opts;
        let buffered = std::mem::take(&mut self.buffered.clone());
        let res = self.content.finish()?;
        let insert_opts = InsertOpts {
            metadata: opts.metadata.clone(),
            size: Some(res.size),
            time: opts.time,
        };
        let integrity = res.integrity.to_string();
        let entry = entry_index::insert(&cache, &key, Some(&integrity), &insert_opts)?;
        if opts.memoize {
            if let Some(entry) = &entry {
                // JS memoizes the collected input bytes; `buffered` is that
                // collection.
                memo::put(&cache, entry, &buffered, true);
            }
        }
        Ok(res.integrity)
    }
}

impl Write for PutStream {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.buffered.extend_from_slice(buf);
        self.content.write(buf)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.content.flush()
    }
}
