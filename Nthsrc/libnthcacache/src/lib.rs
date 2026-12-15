//! Port of `cacache@21.0.1` (`lib/`, 15 files, 1,492 lines).
//!
//! One JS file maps to one Rust module:
//!
//! | JS                    | Rust                     |
//! |-----------------------|--------------------------|
//! | `lib/index.js`        | `src/lib.rs`             |
//! | `lib/get.js`          | `src/get.rs`             |
//! | `lib/put.js`          | `src/put.rs`             |
//! | `lib/rm.js`           | `src/rm.rs`              |
//! | `lib/verify.js`       | `src/verify.rs`          |
//! | `lib/memoization.js`  | `src/memoization.rs`     |
//! | `lib/entry-index.js`  | `src/entry_index.rs`     |
//! | `lib/content/*.js`    | `src/content/*.rs`       |
//! | `lib/util/*.js`       | `src/util/*.rs`          |
//!
//! General mapping:
//!
//! * JS is async only because `fs/promises` is async. This port is blocking
//!   `std::fs`, like the config port.
//! * Minipass streams become `Vec<u8>`/`Cursor` results and `Write` wrappers.
//!   `put.stream` returns a `PutStream` with `finish()`; `get.stream` returns a
//!   cursor over the verified bytes.
//! * `p-map` concurrency is not reproduced (`ls` and `verify` are sequential).
//! * The `lru-cache` memoization is a small FIFO/TTL map (flagged in its file).

pub mod content;
pub mod entry_index;
mod error;
pub mod get;
pub mod memoization;
pub mod put;
pub mod rm;
pub mod util;
pub mod verify;

pub use error::Error;

/// `cacache.index` namespace.
pub mod index {
    pub use crate::entry_index::{
        bucket_dir, bucket_entries, bucket_path, compact, hash_entry, hash_key, insert, ls,
        BucketEntry, CompactOpts, Entry, InsertOpts,
    };
}

pub use get::{by_digest, get, has_content, info};
pub use memoization::clear_memoized;
pub use put::{put, PutStream};
pub use rm::{all as rm_all, content as rm_content, entry as rm_entry};
pub use util::cache_dir;
pub use util::tmp as tmp;
pub use verify::{last_run, verify, VerifyOpts, VerifyStats};
