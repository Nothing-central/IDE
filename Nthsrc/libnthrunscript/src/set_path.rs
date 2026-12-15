// set_path.rs
// (was set-path.js)

use std::collections::HashMap;
use std::path::{Path, MAIN_SEPARATOR};

// JS uses path.delimiter (: on posix, ; on windows) — std::path::MAIN_SEPARATOR
// is the dir separator, not the PATH delimiter. We need the PATH delimiter.
#[cfg(windows)]
const PATH_DELIMITER: char = ';';
#[cfg(not(windows))]
const PATH_DELIMITER: char = ':';

// JS: resolve(__dirname, '../lib/node-gyp-bin')
// In Rust there's no __dirname — this path is relative to where the binary runs.
// FLAGGED: this needs to be resolved at runtime from the executable's location,
// or passed in as a config value. For now it's a compile-time stub pointing at
// a path that won't exist in most environments. Not silently dropped — flagged.
fn node_gyp_bin_path() -> String {
    // owed: real resolution from executable path or install prefix
    "node-gyp-bin".to_string()
}

pub fn set_path(
    project_path: &str,
    bin_paths: Option<&Vec<String>>,
    env: &mut HashMap<String, String>,
) {
    // CHANGED: JS mutates and returns env — Rust mutates in place, returns nothing.
    // Callers already have the HashMap; no return value needed.

    // Collect all PATH-like keys (case-insensitive, matches JS's /^path$/i)
    // and merge their values into one deduped PATH string.
    let path_keys: Vec<String> = env
        .keys()
        .filter(|k| k.to_lowercase() == "path")
        .cloned()
        .collect();

    let mut seen: Vec<String> = Vec::new();
    for key in &path_keys {
        if let Some(val) = env.get(key) {
            for entry in val.split(PATH_DELIMITER) {
                if !entry.is_empty() && !seen.contains(&entry.to_string()) {
                    seen.push(entry.to_string());
                }
            }
        }
    }
    let merged_path = seen.join(&PATH_DELIMITER.to_string());

    // Build the new PATH array
    let mut path_arr: Vec<String> = Vec::new();

    if let Some(bins) = bin_paths {
        for bin in bins {
            if bin.contains(PATH_DELIMITER) {
                // JS: log.warn — owed: proc-log port. Stubbed to stderr for now.
                let event = env.get("npm_lifecycle_event").cloned().unwrap_or_default();
                let context = if event.is_empty() {
                    "script execution".to_string()
                } else {
                    format!("\"{}\" script", event)
                };
                eprintln!(
                    "warn run-script Path contains delimiter (\"{}\"), {} may not behave as expected.",
                    PATH_DELIMITER, context
                );
            }
        }
        path_arr.extend(bins.iter().cloned());
    }

    // Walk up from project_path adding node_modules/.bin at each level
    // JS: do { pathArr.push(resolve(p, 'node_modules', '.bin')); pp = p; p = dirname(p) } while (p !== pp)
    let mut p = Path::new(project_path);
    loop {
        path_arr.push(
            p.join("node_modules")
                .join(".bin")
                .to_string_lossy()
                .to_string(),
        );
        match p.parent() {
            Some(parent) if parent != p => p = parent,
            _ => break,
        }
    }

    path_arr.push(node_gyp_bin_path());
    path_arr.push(merged_path);

    let path_val = path_arr.join(&PATH_DELIMITER.to_string());

    // Write back to all PATH-like keys
    for key in &path_keys {
        env.insert(key.clone(), path_val.clone());
    }
}
