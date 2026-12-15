//! Port of `lib/content/write.js`.
//!
//! FLAG (`@npmcli/fs` `moveFile`): a same-directory `rename` is used, which is
//! atomic like the JS move. An existing destination is kept (`overwrite:false`).

use super::path::content_path;
use crate::error::Error;
use crate::util::cache_dir;
use crate::util::tmp::tmp_name;
use libnthssri::{check_data, from_data, CheckOpts, Create, Integrity};
use std::io::{self, Write};
use std::path::{Path, PathBuf};

#[derive(Clone, Debug, Default)]
pub struct WriteOpts {
    pub algorithms: Vec<String>,
    pub size: Option<u64>,
    pub integrity: Option<String>,
    pub tmp_prefix: Option<String>,
    /// JS `opts.integrityEmitter` — the caller hashes in parallel. `PutStream`
    /// uses this so it can emit the same events.
    pub integrity_emitter: bool,
}

/// `{ integrity, size }`
#[derive(Clone, Debug)]
pub struct WriteResult {
    pub integrity: Integrity,
    pub size: u64,
}

/// `write(cache, data, opts)`
pub fn write(cache: &Path, data: &[u8], opts: &WriteOpts) -> Result<WriteResult, Error> {
    if let Some(size) = opts.size {
        if data.len() as u64 != size {
            return Err(size_error(size, data.len() as u64));
        }
    }

    let algorithms: Vec<&str> = if opts.algorithms.is_empty() {
        libnthssri::DEFAULT_ALGORITHMS.to_vec()
    } else {
        opts.algorithms.iter().map(String::as_str).collect()
    };
    let sri = from_data(data, &algorithms, &[]);
    if let Some(integrity) = &opts.integrity {
        let mut check = CheckOpts::default();
        check.error = true;
        let ok = check_data(data, Some(integrity), &check);
        match ok {
            Ok(Some(_)) => {}
            _ => return Err(checksum_error(integrity, &sri)),
        }
    }

    for (_, hashes) in sri.hashes.iter() {
        for hash in hashes {
            let target = tmp_name(cache, opts.tmp_prefix.as_deref());
            cache_dir::mkdir(cache)?;
            if let Some(parent) = target.parent() {
                std::fs::create_dir_all(parent)?;
            }
            let mut file = match std::fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&target)
            {
                Ok(file) => file,
                Err(err) => return Err(err.into()),
            };
            file.write_all(data)?;
            drop(file);
            let destination = content_path(cache, &hash.to_string());
            place(&target, &destination)?;
        }
    }

    Ok(WriteResult {
        integrity: sri,
        size: data.len() as u64,
    })
}

/// Move `target` to `destination`; an existing destination wins.
fn place(target: &Path, destination: &Path) -> Result<(), Error> {
    if let Some(parent) = destination.parent() {
        std::fs::create_dir_all(parent)?;
    }
    if destination.exists() {
        let _ = std::fs::remove_file(target);
        return Ok(());
    }
    match std::fs::rename(target, destination) {
        Ok(()) => Ok(()),
        Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => {
            let _ = std::fs::remove_file(target);
            Ok(())
        }
        Err(err) => {
            let _ = std::fs::remove_file(target);
            Err(err.into())
        }
    }
}

/// `write.stream(cache, opts)` — write-only; `finish()` writes the content and
/// returns the same `{ integrity, size }` the JS stream emits.
pub struct ContentWriteStream {
    cache: PathBuf,
    opts: WriteOpts,
    tmp: Option<(PathBuf, std::fs::File)>,
    hashers: Create,
    size: u64,
}

impl ContentWriteStream {
    pub fn new(cache: &Path, opts: WriteOpts) -> Result<Self, Error> {
        cache_dir::mkdir(cache)?;
        let target = tmp_name(cache, opts.tmp_prefix.as_deref());
        if let Some(parent) = target.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let file = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&target)?;
        let algorithms = if opts.integrity_emitter {
            Vec::new()
        } else if opts.algorithms.is_empty() {
            vec!["sha512".to_string()]
        } else {
            opts.algorithms.clone()
        };
        let algorithm_refs: Vec<&str> = algorithms.iter().map(String::as_str).collect();
        let hashers = Create::new(&algorithm_refs, &[]);
        Ok(ContentWriteStream {
            cache: cache.to_path_buf(),
            opts,
            tmp: Some((target, file)),
            hashers,
            size: 0,
        })
    }

    pub fn size(&self) -> u64 {
        self.size
    }

    /// Finish the write: move the temp file into the content store.
    pub fn finish(mut self) -> Result<WriteResult, Error> {
        let integrity = self.hashers.digest();
        let (target, mut file) = self
            .tmp
            .take()
            .ok_or_else(|| Error::coded("Cache input stream was empty", "ENODATA"))?;
        file.flush()?;
        drop(file);
        if integrity.is_empty() {
            return Err(Error::coded("Cache input stream was empty", "ENODATA"));
        }
        if let Some(expected) = &self.opts.integrity {
            let data = std::fs::read(&target)?;
            let mut check = CheckOpts::default();
            check.error = true;
            if check_data(&data, Some(expected), &check).is_err() {
                let _ = std::fs::remove_file(&target);
                return Err(checksum_error(expected, &integrity));
            }
        }
        for hashes in integrity.hashes.values() {
            for hash in hashes {
                place(&target, &content_path(&self.cache, &hash.to_string()))?;
            }
        }
        Ok(WriteResult {
            integrity,
            size: self.size,
        })
    }
}

impl Write for ContentWriteStream {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        let Some((_, file)) = self.tmp.as_mut() else {
            return Err(io::Error::new(
                io::ErrorKind::BrokenPipe,
                "write after finish",
            ));
        };
        self.hashers.update(buf);
        self.size += buf.len() as u64;
        file.write(buf)
    }

    fn flush(&mut self) -> io::Result<()> {
        match self.tmp.as_mut() {
            Some((_, file)) => file.flush(),
            None => Ok(()),
        }
    }
}

fn size_error(expected: u64, found: u64) -> Error {
    Error {
        message: format!(
            "Bad data size: expected inserted data to be {expected} bytes, but got {found} instead"
        ),
        code: Some("EBADSIZE".to_string()),
        expected: Some(expected.to_string()),
        found: Some(found.to_string()),
        ..Default::default()
    }
}

fn checksum_error(expected: &str, found: &Integrity) -> Error {
    Error {
        message: format!("Integrity check failed:\n  Wanted: {expected}\n   Found: {found}"),
        code: Some("EINTEGRITY".to_string()),
        expected: Some(expected.to_string()),
        found: Some(found.to_string()),
        ..Default::default()
    }
}
