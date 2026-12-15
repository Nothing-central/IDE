//! Port of `lib/memoization.js`.
//!
//! FLAG (`lru-cache`): JS uses an `LRUCache` with 500 entries, 50 MB and a
//! 3 minute TTL. This port keeps an insertion-ordered map and evicts the
//! oldest entries when either limit is exceeded; reads do not refresh the
//! entry's position (JS `get` does), so hot entries can be evicted sooner.
//!
//! FLAG: `opts.memoize` may be a custom cache object in JS. The port models it
//! as a boolean; a false value bypasses the process-wide cache.

use crate::entry_index::Entry;
use std::collections::VecDeque;
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

const MAX_ENTRIES: usize = 500;
const MAX_SIZE: usize = 50 * 1024 * 1024;
const TTL: Duration = Duration::from_secs(3 * 60);

#[derive(Clone, Debug)]
enum MemoValue {
    Key { entry: Entry, data: Vec<u8> },
    Digest(Vec<u8>),
}

impl MemoValue {
    fn size(&self, key: &str) -> usize {
        if key.starts_with("key:") {
            match self {
                MemoValue::Key { data, .. } => data.len(),
                MemoValue::Digest(data) => data.len(),
            }
        } else {
            match self {
                MemoValue::Digest(data) => data.len(),
                MemoValue::Key { data, .. } => data.len(),
            }
        }
    }
}

struct Item {
    key: String,
    value: MemoValue,
    at: Instant,
}

#[derive(Default)]
struct Memo {
    items: Vec<Item>,
    total_size: usize,
}

fn memo() -> &'static Mutex<Memo> {
    static MEMO: OnceLock<Mutex<Memo>> = OnceLock::new();
    MEMO.get_or_init(|| Mutex::new(Memo::default()))
}

/// `clearMemoized()` — returns the old values this port can represent.
pub fn clear_memoized() -> usize {
    let mut memo = memo().lock().unwrap();
    let count = memo.items.len();
    memo.items.clear();
    memo.total_size = 0;
    count
}

fn evict(memo: &mut Memo) {
    let now = Instant::now();
    memo.items.retain(|item| now.duration_since(item.at) < TTL);
    memo.total_size = memo.items.iter().map(|item| item.value.size(&item.key)).sum();
    while memo.items.len() > MAX_ENTRIES || (memo.total_size > MAX_SIZE && !memo.items.is_empty()) {
        let item = memo.items.remove(0);
        memo.total_size = memo.total_size.saturating_sub(item.value.size(&item.key));
    }
}

fn set(key: String, value: MemoValue) {
    let mut memo = memo().lock().unwrap();
    memo.items.retain(|item| item.key != key);
    let size = value.size(&key);
    memo.total_size += size;
    memo.items.push(Item {
        key,
        value,
        at: Instant::now(),
    });
    evict(&mut memo);
}

fn get_entry(key: &str) -> Option<MemoValue> {
    let mut memo = memo().lock().unwrap();
    let now = Instant::now();
    let index = memo.items.iter().position(|item| {
        item.key == key && now.duration_since(item.at) < TTL
    })?;
    // JS `LRUCache#get` refreshes recency; move to the back.
    let item = memo.items.remove(index);
    let value = item.value.clone();
    memo.items.push(item);
    Some(value)
}

/// `put(cache, entry, data, opts)`
pub fn put(cache: &std::path::Path, entry: &Entry, data: &[u8], memoize: bool) {
    if !memoize {
        return;
    }
    set(
        format!("key:{}:{}", cache.display(), entry.key),
        MemoValue::Key {
            entry: entry.clone(),
            data: data.to_vec(),
        },
    );
    put_digest(cache, entry.integrity.as_deref().unwrap_or(""), data, memoize);
}

/// `put.byDigest(cache, integrity, data, opts)`
pub fn put_digest(cache: &std::path::Path, integrity: &str, data: &[u8], memoize: bool) {
    if !memoize {
        return;
    }
    set(
        format!("digest:{}:{integrity}", cache.display()),
        MemoValue::Digest(data.to_vec()),
    );
}

/// `get(cache, key, opts)` → `(entry, data)`
pub fn get(
    cache: &std::path::Path,
    key: &str,
    memoize: bool,
) -> Option<(Entry, Vec<u8>)> {
    if !memoize {
        return None;
    }
    let key = format!("key:{}:{key}", cache.display());
    match get_entry(&key)? {
        MemoValue::Key { entry, data } => Some((entry, data)),
        MemoValue::Digest(data) => Some((
            Entry {
                key: String::new(),
                ..Default::default()
            },
            data,
        )),
    }
}

/// `get.byDigest(cache, integrity, opts)`
pub fn get_digest(
    cache: &std::path::Path,
    integrity: &str,
    memoize: bool,
) -> Option<Vec<u8>> {
    if !memoize {
        return None;
    }
    let key = format!("digest:{}:{integrity}", cache.display());
    match get_entry(&key)? {
        MemoValue::Digest(data) => Some(data),
        MemoValue::Key { data, .. } => Some(data),
    }
}

/// Kept so `VecDeque` is named if a future FIFO policy needs it.
#[allow(dead_code)]
fn _fifo() -> VecDeque<()> {
    VecDeque::new()
}
