//! Port of `lib/util/hash-to-segments.js`.

/// `hashToSegments(hash)` — two 2-char segments, then the rest.
pub fn hash_to_segments(hash: &str) -> [String; 3] {
    let chars: Vec<char> = hash.chars().collect();
    let take = |from: usize, to: usize| -> String { chars[from.min(chars.len())..to.min(chars.len())].iter().collect() };
    [
        take(0, 2),
        take(2, 4),
        take(4, chars.len()),
    ]
}
