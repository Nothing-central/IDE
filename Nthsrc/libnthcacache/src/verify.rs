//! Port of `lib/verify.js`.
//!
//! FLAG (`glob`): `**` under `content-v*` is a recursive directory walk here.
//! FLAG (`p-map`): the concurrency limit is not reproduced; every step is
//! sequential.
//! FLAG (`opts.log.silly`): the log callback is not part of the port; the
//! returned `runTime` map replaces the timing lines.

use crate::content::path::{content_dir, content_path};
use crate::entry_index::{self, Entry};
use crate::error::Error;
use crate::util::cache_dir;
use crate::util::glob::walk_files;
use indexmap::IndexMap;
use libnthssri::{check_stream, from_hex, parse, CheckOpts, ParseOpts};
use std::path::Path;

#[derive(Clone, Debug, Default)]
pub struct VerifyOpts {
    pub filter: Option<fn(&Entry) -> bool>,
}

#[derive(Clone, Debug, Default)]
pub struct VerifyStats {
    pub start_time: u64,
    pub end_time: u64,
    pub run_time: IndexMap<String, u64>,
    pub verified_content: u64,
    pub reclaimed_count: u64,
    pub reclaimed_size: u64,
    pub bad_content_count: u64,
    pub kept_size: u64,
    pub missing_content: u64,
    pub rejected_entries: u64,
    pub total_entries: u64,
}

/// `verify(cache, opts)`
pub fn verify(cache: &Path, opts: &VerifyOpts) -> Result<VerifyStats, Error> {
    let mut stats = VerifyStats {
        start_time: entry_index::now_ms(),
        ..Default::default()
    };

    let start = std::time::Instant::now();
    cache_dir::mkdir(cache)?;
    stats
        .run_time
        .insert("fixPerms".to_string(), start.elapsed().as_millis() as u64);

    let start = std::time::Instant::now();
    garbage_collect(cache, opts, &mut stats)?;
    stats
        .run_time
        .insert("garbageCollect".to_string(), start.elapsed().as_millis() as u64);

    let start = std::time::Instant::now();
    rebuild_index(cache, opts, &mut stats)?;
    stats
        .run_time
        .insert("rebuildIndex".to_string(), start.elapsed().as_millis() as u64);

    let start = std::time::Instant::now();
    let _ = std::fs::remove_dir_all(cache.join("tmp"));
    stats
        .run_time
        .insert("cleanTmp".to_string(), start.elapsed().as_millis() as u64);

    let start = std::time::Instant::now();
    std::fs::write(cache.join("_lastverified"), entry_index::now_ms().to_string())?;
    stats
        .run_time
        .insert("writeVerifile".to_string(), start.elapsed().as_millis() as u64);

    stats.end_time = entry_index::now_ms();
    stats.run_time.insert(
        "markStartTime".to_string(),
        0,
    );
    stats.run_time.insert("markEndTime".to_string(), 0);
    stats
        .run_time
        .insert("total".to_string(), stats.end_time - stats.start_time);
    Ok(stats)
}

fn garbage_collect(
    cache: &Path,
    opts: &VerifyOpts,
    stats: &mut VerifyStats,
) -> Result<(), Error> {
    let mut live: std::collections::HashSet<String> = std::collections::HashSet::new();
    for entry in entry_index::ls(cache)?.values() {
        if opts.filter.is_some_and(|f| !f(entry)) {
            continue;
        }
        let Some(integrity) = &entry.integrity else {
            continue;
        };
        if let Some(parsed) = parse(integrity, &ParseOpts::default()) {
            for hashes in parsed.hashes.values() {
                for hash in hashes {
                    live.insert(hash.to_string());
                }
            }
        }
    }

    let dir = content_dir(cache);
    for file in walk_files(&dir) {
        let components: Vec<String> = file
            .components()
            .map(|c| c.as_os_str().to_string_lossy().into_owned())
            .collect();
        if components.len() < 4 {
            continue;
        }
        let digest: String = components[components.len() - 3..].concat();
        let algo = components[components.len() - 4].clone();
        let Some(integrity) = from_hex(&digest, &algo, &ParseOpts::default()) else {
            continue;
        };
        if live.contains(&integrity.to_string()) {
            let info = verify_content(&file, &integrity.to_string());
            let size = info.0;
            if !info.1 {
                stats.reclaimed_count += 1;
                stats.bad_content_count += 1;
                stats.reclaimed_size += size;
            } else {
                stats.verified_content += 1;
                stats.kept_size += size;
            }
        } else {
            stats.reclaimed_count += 1;
            let size = std::fs::metadata(&file).map(|m| m.len()).unwrap_or(0);
            let _ = std::fs::remove_file(&file);
            stats.reclaimed_size += size;
        }
    }
    Ok(())
}

/// `verifyContent(filepath, sri)` → `(size, valid)`
fn verify_content(file: &Path, sri: &str) -> (u64, bool) {
    let Ok(size) = std::fs::metadata(file).map(|m| m.len()) else {
        return (0, false);
    };
    let Ok(reader) = std::fs::File::open(file) else {
        return (0, false);
    };
    match check_stream(reader, sri, &CheckOpts::default()) {
        Ok(Ok(Some(_))) => (size, true),
        Ok(_) => {
            let _ = std::fs::remove_file(file);
            (size, false)
        }
        Err(_) => (size, false),
    }
}

fn rebuild_index(
    cache: &Path,
    opts: &VerifyOpts,
    stats: &mut VerifyStats,
) -> Result<(), Error> {
    let entries = entry_index::ls(cache)?;
    let mut buckets: IndexMap<String, Vec<Entry>> = IndexMap::new();
    for entry in entries.values() {
        let hashed = entry_index::hash_key(&entry.key);
        let excluded = opts.filter.is_some_and(|f| !f(entry));
        if excluded {
            stats.rejected_entries += 1;
            buckets.entry(hashed).or_default();
            continue;
        }
        buckets.entry(hashed).or_default().push(entry.clone());
    }

    for (_, bucket_entries) in buckets {
        if let Some(first) = bucket_entries.first() {
            let path = entry_index::bucket_path(cache, &first.key);
            let _ = std::fs::remove_file(&path);
        }
        for entry in bucket_entries {
            let content = match &entry.integrity {
                Some(integrity) => content_path(cache, integrity),
                None => continue,
            };
            if !content.exists() {
                stats.rejected_entries += 1;
                stats.missing_content += 1;
                continue;
            }
            let insert_opts = entry_index::InsertOpts {
                metadata: entry.metadata.clone(),
                size: entry.size,
                time: Some(entry.time),
            };
            entry_index::insert(
                cache,
                &entry.key,
                entry.integrity.as_deref(),
                &insert_opts,
            )?;
            stats.total_entries += 1;
        }
    }
    Ok(())
}

/// `verify.lastRun(cache)`
pub fn last_run(cache: &Path) -> Result<u64, Error> {
    let data = std::fs::read_to_string(cache.join("_lastverified"))?;
    Ok(data.trim().parse::<u64>().unwrap_or(0))
}
