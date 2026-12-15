//! Port of `lib/content/read.js`.
//!
//! FLAG: JS streams the file for content larger than 64 MB and buffers below
//! that. The port always buffers. The read paths (`read`, `copy`,
//! `hasContent`) are synchronous, and `get` returns `Vec<u8>`.

use super::path::content_path;
use crate::error::Error;
use libnthssri::{check_data, parse, CheckOpts, Hash, ParseOpts};
use std::path::{Path, PathBuf};

const MAX_SINGLE_READ_SIZE: u64 = 64 * 1024 * 1024;

#[derive(Clone, Debug, Default)]
pub struct ReadOpts {
    pub integrity: Option<String>,
    pub size: Option<u64>,
}

/// `read(cache, integrity, opts)`
pub fn read(cache: &Path, integrity: &str, opts: &ReadOpts) -> Result<Vec<u8>, Error> {
    let path = with_content_sri(cache, integrity, &|cpath, _hash| Ok(cpath.to_path_buf()))?;
    let stat_size = match opts.size {
        Some(size) => size,
        None => std::fs::metadata(&path)?.len(),
    };
    let data = std::fs::read(&path)?;

    if stat_size != data.len() as u64 {
        return Err(size_error(stat_size, data.len() as u64));
    }
    let sri = parse(
        integrity,
        &ParseOpts {
            strict: false,
            options: Vec::new(),
        },
    );
    let _ = MAX_SINGLE_READ_SIZE;
    if let Some(sri) = sri {
        let expected = sri.to_string();
        let found = check_data(&data, Some(&expected), &CheckOpts::default()).map_err(|err| Error {
            message: err.message,
            code: Some(err.code.to_string()),
            sri: err.sri,
            expected: err.expected,
            found: err.found,
            ..Default::default()
        })?;
        if found.is_none() {
            return Err(integrity_error(integrity, &path));
        }
    }
    Ok(data)
}

/// `copy(cache, integrity, dest)`
pub fn copy(cache: &Path, integrity: &str, dest: &Path) -> Result<(), Error> {
    let cpath = with_content_sri(cache, integrity, &|cpath, _hash| Ok(cpath.to_path_buf()))?;
    std::fs::copy(cpath, dest)?;
    Ok(())
}

/// The `{ size, sri, path }` result of `hasContent`.
#[derive(Clone, Debug)]
pub struct ContentInfo {
    pub size: u64,
    pub sri: String,
    pub path: PathBuf,
}

/// `hasContent(cache, integrity)`
pub fn has_content(cache: &Path, integrity: Option<&str>) -> Result<Option<ContentInfo>, Error> {
    let Some(integrity) = integrity else {
        return Ok(None);
    };
    let result = with_content_sri(cache, integrity, &|cpath, hash| {
        let size = std::fs::metadata(cpath)?.len();
        Ok(ContentInfo {
            size,
            sri: hash.to_string(),
            path: cpath.to_path_buf(),
        })
    });
    match result {
        Ok(info) => Ok(Some(info)),
        Err(err) if err.is_not_found() => Ok(None),
        Err(err) if err.is("EPERM") && cfg!(windows) => Ok(None),
        Err(err) => Err(err),
    }
}

/// `withContentSri(cache, integrity, fn)` — pick the first digest that exists.
fn with_content_sri<T>(
    cache: &Path,
    integrity: &str,
    f: &dyn Fn(&Path, &Hash) -> Result<T, Error>,
) -> Result<T, Error> {
    let sri = parse(
        integrity,
        &ParseOpts {
            strict: false,
            options: Vec::new(),
        },
    )
    .ok_or_else(|| Error::coded(format!("No valid integrity hashes in {integrity}"), "ENOENT"))?;
    let algorithm = sri
        .pick_algorithm(&libnthssri::PickOpts::default(), &[])
        .ok_or_else(|| Error::coded(format!("No valid integrity hashes in {integrity}"), "ENOENT"))?;
    let digests = sri.hashes.get(&algorithm).cloned().unwrap_or_default();

    if digests.len() <= 1 {
        let Some(hash) = digests.first() else {
            return Err(Error::coded(
                format!("No matching content found for {sri}"),
                "ENOENT",
            ));
        };
        let cpath = content_path(cache, &hash.to_string());
        return f(&cpath, hash);
    }

    let mut results: Vec<Result<T, Error>> = Vec::new();
    for meta in &digests {
        match with_content_sri(cache, &meta.to_string(), f) {
            Ok(value) => return Ok(value),
            Err(err) if err.is_not_found() => results.push(Err(Error::coded(
                format!("No matching content found for {sri}"),
                "ENOENT",
            ))),
            Err(err) => results.push(Err(err)),
        }
    }
    if let Some(err) = results.iter().find(|r| r.as_ref().err().is_some_and(|e| e.is("ENOENT"))) {
        return match err {
            Err(err) => Err(err.clone()),
            Ok(_) => unreachable!(),
        };
    }
    match results.into_iter().next() {
        Some(Err(err)) => Err(err),
        _ => Err(Error::coded(
            format!("No matching content found for {sri}"),
            "ENOENT",
        )),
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

fn integrity_error(sri: &str, path: &Path) -> Error {
    Error {
        message: format!("Integrity verification failed for {sri} ({})", path.display()),
        code: Some("EINTEGRITY".to_string()),
        sri: Some(sri.to_string()),
        path: Some(path.display().to_string()),
        ..Default::default()
    }
}
