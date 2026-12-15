//! Port of `lib/content/path.js`.

use crate::util::hash_to_segments::hash_to_segments;
use libnthssri::{parse_single, ParseOpts};
use std::path::{Path, PathBuf};

/// `cacache@21` `cache-version.content`.
pub const CONTENT_VERSION: &str = "2";

/// `contentDir(cache)`
pub fn content_dir(cache: &Path) -> PathBuf {
    cache.join(format!("content-v{CONTENT_VERSION}"))
}

/// `contentPath(cache, integrity)` — the strongest hash in `integrity`.
pub fn content_path(cache: &Path, integrity: &str) -> PathBuf {
    let hash = parse_single(
        integrity,
        &ParseOpts {
            strict: false,
            options: Vec::new(),
        },
    )
    .unwrap_or(libnthssri::Hash {
        algorithm: String::new(),
        digest: String::new(),
        options: Vec::new(),
    });
    let segments = hash_to_segments(&hash.hex_digest());
    let mut path = content_dir(cache).join(&hash.algorithm);
    for segment in segments {
        path = path.join(segment);
    }
    path
}
