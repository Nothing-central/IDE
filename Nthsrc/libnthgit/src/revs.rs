// revs.rs
use std::collections::HashMap;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use crate::lines_to_revs;
pub use crate::lines_to_revs::RevDoc;
pub use crate::lines_to_revs::Revs;
pub use crate::make_error::GitError;
use crate::spawn::{self, SpawnOpts};

/// `revs.js` rejects with its own error values; the port uses the shared git
/// error type (they all carry the same `stderr`).
pub type RevsError = GitError;

const MAX_CACHE_ENTRIES: usize = 100;
const CACHE_TTL: Duration = Duration::from_secs(5 * 60);

struct CacheEntry {
    revs: Revs,
    inserted_at: Instant,
    last_used: Instant, // for LRU eviction ordering
}

static REVS_CACHE: Mutex<Option<HashMap<String, CacheEntry>>> = Mutex::new(None);

pub struct RevsOpts {
    pub no_git_rev_cache: bool,
    pub spawn_opts: SpawnOpts,
}

pub async fn get_revs(repo: &str, opts: &RevsOpts) -> Result<Revs, RevsError> {
    if !opts.no_git_rev_cache {
        if let Some(revs) = get_from_cache(repo) {
            return Ok(revs);
        }
    }

    let output = spawn::spawn(&["ls-remote", repo], &opts.spawn_opts).await?;
    let lines: Vec<&str> = output.stdout.trim().split('\n').collect();
    let revs = lines_to_revs::lines_to_revs(&lines);

    set_cache(repo, revs.clone());
    Ok(revs)
}

fn get_from_cache(repo: &str) -> Option<Revs> {
    let mut guard = REVS_CACHE.lock().unwrap();
    let map = guard.get_or_insert_with(HashMap::new);

    let expired = match map.get(repo) {
        Some(entry) => entry.inserted_at.elapsed() > CACHE_TTL,
        None => return None,
    };

    if expired {
        map.remove(repo);
        return None;
    }

    let revs = map.get_mut(repo).map(|entry| {
        entry.last_used = Instant::now();
        entry.revs.clone()
    });
    revs
}

fn set_cache(repo: &str, revs: Revs) {
    let mut guard = REVS_CACHE.lock().unwrap();
    let map = guard.get_or_insert_with(HashMap::new);

    if map.len() >= MAX_CACHE_ENTRIES && !map.contains_key(repo) {
        // evict least-recently-used entry
        if let Some(oldest_key) = map
            .iter()
            .min_by_key(|(_, v)| v.last_used)
            .map(|(k, _)| k.clone())
        {
            map.remove(&oldest_key);
        }
    }

    let now = Instant::now();
    map.insert(
        repo.to_string(),
        CacheEntry {
            revs,
            inserted_at: now,
            last_used: now,
        },
    );
}
