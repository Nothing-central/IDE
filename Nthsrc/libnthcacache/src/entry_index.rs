//! Port of `lib/entry-index.js`.
//!
//! The bucket file is newline-separated `<sha1(json)>\t<json>` records. The
//! JSON field order is the JS object order (`key`, `integrity`, `time`, `size`,
//! `metadata`); `undefined` fields are omitted, as `JSON.stringify` does.

use crate::content::path::content_path;
use crate::error::Error;
use crate::util::cache_dir;
use crate::util::glob::readdir_or_empty;
use crate::util::hash_to_segments::hash_to_segments;
use crate::util::tmp::tmp_name;
use indexmap::IndexMap;
use serde::{Deserialize, Serialize};
use sha1::Digest;
use std::path::{Path, PathBuf};

/// `cache-version.index` from `cacache@21`'s package.json.
pub const INDEX_VERSION: &str = "5";

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct BucketEntry {
    pub key: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub integrity: Option<String>,
    pub time: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub size: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub metadata: Option<serde_json::Value>,
}

/// The object `formatEntry` returns.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Entry {
    pub key: String,
    pub integrity: Option<String>,
    pub path: Option<PathBuf>,
    pub size: Option<u64>,
    pub time: u64,
    pub metadata: Option<serde_json::Value>,
}

fn format_entry(cache: &Path, entry: BucketEntry, keep_all: bool) -> Option<Entry> {
    if entry.integrity.is_none() && !keep_all {
        return None;
    }
    Some(Entry {
        path: entry
            .integrity
            .as_ref()
            .map(|integrity| content_path(cache, integrity)),
        key: entry.key,
        integrity: entry.integrity,
        size: entry.size,
        time: entry.time,
        metadata: entry.metadata,
    })
}

fn hash_hex(data: &[u8], algorithm: &str) -> String {
    match algorithm {
        "sha1" => {
            let digest = sha1::Sha1::digest(data);
            digest.iter().map(|b| format!("{b:02x}")).collect()
        }
        "sha256" => {
            use sha2::Digest as _;
            let digest = sha2::Sha256::digest(data);
            digest.iter().map(|b| format!("{b:02x}")).collect()
        }
        _ => String::new(),
    }
}

/// `hashKey(key)`
pub fn hash_key(key: &str) -> String {
    hash_hex(key.as_bytes(), "sha256")
}

/// `hashEntry(str)`
pub fn hash_entry(text: &str) -> String {
    hash_hex(text.as_bytes(), "sha1")
}

/// `bucketDir(cache)`
pub fn bucket_dir(cache: &Path) -> PathBuf {
    cache.join(format!("index-v{INDEX_VERSION}"))
}

/// `bucketPath(cache, key)`
pub fn bucket_path(cache: &Path, key: &str) -> PathBuf {
    let hashed = hash_key(key);
    let segments = hash_to_segments(&hashed);
    bucket_dir(cache)
        .join(&segments[0])
        .join(&segments[1])
        .join(&segments[2])
}

/// `bucketEntries(bucket)`
pub fn bucket_entries(path: &Path) -> Result<Vec<BucketEntry>, Error> {
    let data = std::fs::read_to_string(path)?;
    Ok(parse_bucket(&data))
}

fn parse_bucket(data: &str) -> Vec<BucketEntry> {
    let mut entries = Vec::new();
    for line in data.split('\n') {
        if line.is_empty() {
            continue;
        }
        let mut pieces = line.splitn(2, '\t');
        let hash = pieces.next().unwrap_or("");
        let Some(json) = pieces.next() else {
            continue;
        };
        if json.is_empty() || hash_entry(json) != hash {
            continue;
        }
        if let Ok(entry) = serde_json::from_str::<BucketEntry>(json) {
            entries.push(entry);
        }
    }
    entries
}

/// Options for `insert`.
#[derive(Clone, Debug, Default)]
pub struct InsertOpts {
    pub metadata: Option<serde_json::Value>,
    pub size: Option<u64>,
    pub time: Option<u64>,
}

/// `insert(cache, key, integrity, opts)`
pub fn insert(
    cache: &Path,
    key: &str,
    integrity: Option<&str>,
    opts: &InsertOpts,
) -> Result<Option<Entry>, Error> {
    let bucket = bucket_path(cache, key);
    let entry = BucketEntry {
        key: key.to_string(),
        integrity: integrity.map(libnthssri::stringify).filter(|s| !s.is_empty()),
        time: opts.time.unwrap_or_else(now_ms),
        size: opts.size,
        metadata: opts.metadata.clone(),
    };
    if let Err(err) = cache_dir::mkdir(cache) {
        if err.is_not_found() {
            return Ok(None);
        }
        return Err(err);
    }
    if let Some(parent) = bucket.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let stringified = serde_json::to_string(&entry)?;
    let line = format!("\n{}\t{}", hash_entry(&stringified), stringified);
    use std::io::Write;
    let mut file = std::fs::OpenOptions::new()
        .append(true)
        .create(true)
        .open(&bucket)?;
    file.write_all(line.as_bytes())?;
    Ok(format_entry(cache, entry, false))
}

/// `find(cache, key)`
pub fn find(cache: &Path, key: &str) -> Result<Option<Entry>, Error> {
    let bucket = bucket_path(cache, key);
    match bucket_entries(&bucket) {
        Ok(entries) => Ok(entries
            .into_iter()
            .fold(None, |latest, next| {
                if next.key == key {
                    format_entry(cache, next, false)
                } else {
                    latest
                }
            })),
        Err(err) if err.is_not_found() => Ok(None),
        Err(err) => Err(err),
    }
}

/// `delete(cache, key, opts)` — append a null-integrity tombstone, or remove
/// the bucket when `removeFully`.
pub fn delete(cache: &Path, key: &str, remove_fully: bool) -> Result<(), Error> {
    if !remove_fully {
        insert(cache, key, None, &InsertOpts::default())?;
        return Ok(());
    }
    let bucket = bucket_path(cache, key);
    match std::fs::remove_dir_all(&bucket) {
        Ok(()) => Ok(()),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(_) => match std::fs::remove_file(&bucket) {
            Ok(()) => Ok(()),
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(err) => Err(err.into()),
        },
    }
}

/// Options for `compact`.
#[derive(Clone, Debug, Default)]
pub struct CompactOpts {
    pub tmp_prefix: Option<String>,
    /// Keep entries with null integrity when this returns true.
    pub validate_entry: Option<fn(&BucketEntry) -> bool>,
}

/// `compact(cache, key, matchFn, opts)`
pub fn compact(
    cache: &Path,
    key: &str,
    match_fn: fn(&BucketEntry, &BucketEntry) -> bool,
    opts: &CompactOpts,
) -> Result<Vec<Entry>, Error> {
    let bucket = bucket_path(cache, key);
    let entries = bucket_entries(&bucket).unwrap_or_default();
    let mut new_entries: Vec<BucketEntry> = Vec::new();

    for entry in entries.into_iter().rev() {
        if entry.integrity.is_none() && opts.validate_entry.is_none() {
            break;
        }
        let valid = match opts.validate_entry {
            Some(validate) => validate(&entry),
            None => true,
        };
        if valid && !new_entries.iter().any(|old| match_fn(old, &entry)) {
            new_entries.insert(0, entry);
        }
    }

    let mut new_index = String::from("\n");
    new_index.push_str(
        &new_entries
            .iter()
            .map(|entry| {
                let stringified = serde_json::to_string(entry).unwrap_or_default();
                format!("{}\t{}", hash_entry(&stringified), stringified)
            })
            .collect::<Vec<_>>()
            .join("\n"),
    );

    let target = tmp_name(cache, opts.tmp_prefix.as_deref());
    cache_dir::mkdir(cache)?;
    if let Some(parent) = target.parent() {
        std::fs::create_dir_all(parent)?;
    }
    std::fs::write(&target, new_index)?;
    if let Some(parent) = bucket.parent() {
        std::fs::create_dir_all(parent)?;
    }
    if bucket.exists() {
        std::fs::remove_file(&bucket)?;
    }
    std::fs::rename(&target, &bucket)?;

    Ok(new_entries
        .into_iter()
        .rev()
        .filter_map(|entry| format_entry(cache, entry, true))
        .collect())
}

/// `lsStream`/`ls` — every readable bucket, newest entry per key wins.
pub fn ls(cache: &Path) -> Result<IndexMap<String, Entry>, Error> {
    let mut all: IndexMap<String, Entry> = IndexMap::new();
    let index_dir = bucket_dir(cache);

    for bucket in readdir_or_empty(&index_dir) {
        for subbucket in readdir_or_empty(&bucket) {
            for file in readdir_or_empty(&subbucket) {
                let Ok(entries) = bucket_entries(&file) else {
                    continue;
                };
                let mut reduced: IndexMap<String, BucketEntry> = IndexMap::new();
                for entry in entries {
                    reduced.insert(entry.key.clone(), entry);
                }
                for entry in reduced.into_values() {
                    if let Some(formatted) = format_entry(cache, entry, false) {
                        all.insert(formatted.key.clone(), formatted);
                    }
                }
            }
        }
    }
    Ok(all)
}

/// JS `Date.now()`.
pub fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}
