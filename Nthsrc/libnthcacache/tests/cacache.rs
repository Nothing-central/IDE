//! Round-trip tests against the real cache layout.

use libnthcacache::{get, put, rm, verify};
use std::path::Path;

fn temp_cache() -> tempfile::TempDir {
    tempfile::tempdir().unwrap()
}

#[test]
fn put_get_and_digest_round_trip() {
    let dir = temp_cache();
    let cache = dir.path();
    let data = b"hello cache";
    let integrity = put::put(
        cache,
        "key-1",
        data,
        &put::PutOpts {
            memoize: false,
            metadata: Some(serde_json::json!({"a": 1})),
            ..Default::default()
        },
    )
    .unwrap();

    let result = get::get(cache, "key-1", &get::GetOpts::default()).unwrap();
    assert_eq!(result.data, data);
    assert_eq!(result.metadata, Some(serde_json::json!({"a": 1})));

    let by_digest =
        get::by_digest(cache, &integrity.to_string(), &get::GetOpts::default()).unwrap();
    assert_eq!(by_digest, data);

    // CACHEDIR.TAG and the content path exist.
    assert!(cache.join("CACHEDIR.TAG").exists());
    assert!(Path::new(&result.integrity.map(|i| {
        let parsed = libnthssri::parse(&i, &libnthssri::ParseOpts::default()).unwrap();
        libnthcacache::content::path::content_path(cache, &parsed.to_string())
    }).unwrap()).exists());
}

#[test]
fn miss_reports_not_found() {
    let dir = temp_cache();
    let err = get::get(dir.path(), "missing", &get::GetOpts::default()).unwrap_err();
    assert_eq!(err.code.as_deref(), Some("ENOENT"));
    assert!(err.message.contains("No cache entry for missing"));
}

#[test]
fn info_ls_and_delete() {
    let dir = temp_cache();
    let cache = dir.path();
    put::put(cache, "a", b"aaa", &put::PutOpts::default()).unwrap();
    put::put(cache, "b", b"bbb", &put::PutOpts::default()).unwrap();

    assert_eq!(get::info(cache, "a", &get::GetOpts::default()).unwrap().unwrap().key, "a");
    let all = libnthcacache::index::ls(cache).unwrap();
    assert_eq!(all.len(), 2);

    rm::entry(cache, "a", false).unwrap();
    assert!(get::get(cache, "a", &get::GetOpts::default()).is_err());
    assert!(get::get(cache, "b", &get::GetOpts::default()).is_ok());
}

#[test]
fn memoized_get_returns_same_data() {
    let dir = temp_cache();
    let cache = dir.path();
    put::put(
        cache,
        "memo",
        b"memo-data",
        &put::PutOpts {
            memoize: true,
            ..Default::default()
        },
    )
    .unwrap();
    let first = get::get(cache, "memo", &get::GetOpts { memoize: true, ..Default::default() }).unwrap();
    let second = get::get(cache, "memo", &get::GetOpts { memoize: true, ..Default::default() }).unwrap();
    assert_eq!(first.data, second.data);
}

#[test]
fn verify_reclaims_dead_content() {
    let dir = temp_cache();
    let cache = dir.path();
    let integrity = put::put(cache, "k", b"body", &put::PutOpts::default()).unwrap();
    // Delete the index entry without clearing content: verify reclaims it.
    rm::entry(cache, "k", true).unwrap();
    let stats = verify::verify(cache, &verify::VerifyOpts::default()).unwrap();
    assert!(stats.reclaimed_count >= 1);
    assert!(libnthcacache::has_content(cache, Some(&integrity.to_string())).unwrap().is_none());
    assert!(verify::last_run(cache).unwrap() > 0);
}
