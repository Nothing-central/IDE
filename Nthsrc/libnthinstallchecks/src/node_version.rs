//! Node.js version detection for engine checks.
//!
//! The Rust binary has no JavaScript runtime. When `node` is available on
//! `PATH`, ask it once for `node --version` (read-only, never used for install
//! work). `NTH_PROCESS_VERSION` (tests) and `NTH_NODE_VERSION` can override the
//! detected value. When no Node.js is found, return `None` so callers can skip
//! engine filtering instead of pretending the version is `v0.0.0`.
//!
//! `node --version` costs 150-200 ms per spawn on some systems, which would be
//! paid on every nth invocation. The detected version is cached in nth's own
//! cache directory (`$npm_config_cache` or `$XDG_CACHE_HOME/nth` /
//! `~/.cache/nth`, file `_nth_node_version`)
//! together with the resolved `node` path, its size and mtime. Any change to
//! the executable invalidates the record and re-runs detection. Only the
//! version string is stored; no package or store cache is read or written.

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::OnceLock;
use std::time::UNIX_EPOCH;

static DETECTED: OnceLock<Option<String>> = OnceLock::new();

const CACHE_FILE: &str = "_nth_node_version";

fn nonempty_env(name: &str) -> Option<String> {
    std::env::var(name)
        .ok()
        .map(|value| value.trim().to_string())
        .filter(|value| !value.is_empty())
}

/// Accept the `vX.Y.Z` form that `node --version` prints (with optional
/// prerelease/build suffix after the numeric core).
pub fn valid_node_version(value: &str) -> bool {
    let Some(rest) = value.strip_prefix('v') else {
        return false;
    };
    let core = rest.split(['-', '+']).next().unwrap_or("");
    let mut parts = core.split('.');
    let (Some(major), Some(minor), Some(patch)) = (parts.next(), parts.next(), parts.next()) else {
        return false;
    };
    if parts.next().is_some() {
        return false;
    }
    [major, minor, patch]
        .iter()
        .all(|part| !part.is_empty() && part.bytes().all(|byte| byte.is_ascii_digit()))
}

fn parse_output(bytes: &[u8]) -> Option<String> {
    let text = String::from_utf8(bytes.to_vec()).ok()?;
    let line = text.lines().next()?.trim();
    valid_node_version(line).then(|| line.to_string())
}

fn node_on_path() -> Option<PathBuf> {
    let path = std::env::var_os("PATH")?;
    let name = if cfg!(windows) { "node.exe" } else { "node" };
    for dir in std::env::split_paths(&path) {
        if dir.as_os_str().is_empty() {
            continue;
        }
        let candidate = dir.join(name);
        if candidate.is_file() {
            return Some(candidate);
        }
    }
    None
}

fn cache_root() -> Option<PathBuf> {
    if let Some(cache) = nonempty_env("npm_config_cache") {
        return Some(expand_tilde(&cache));
    }
    if let Some(xdg) = nonempty_env("XDG_CACHE_HOME") {
        return Some(expand_tilde(&xdg).join("nth"));
    }
    if cfg!(windows) {
        if let Some(local) = nonempty_env("LOCALAPPDATA") {
            return Some(PathBuf::from(local).join("nth"));
        }
    }
    let home = nonempty_env("HOME")?;
    Some(expand_tilde(&home).join(if cfg!(windows) { ".nth" } else { ".cache/nth" }))
}

fn expand_tilde(value: &str) -> PathBuf {
    if value == "~" || value.starts_with("~/") || value.starts_with("~\\") {
        if let Some(home) = nonempty_env("HOME") {
            let rest = value
                .trim_start_matches('~')
                .trim_start_matches(['/', '\\']);
            return PathBuf::from(home).join(rest);
        }
    }
    PathBuf::from(value)
}

struct NodeIdentity {
    path: String,
    size: u64,
    mtime_secs: i128,
    mtime_nanos: u32,
}

fn identity(path: &Path) -> Option<NodeIdentity> {
    let meta = std::fs::metadata(path).ok()?;
    let modified = meta.modified().ok()?.duration_since(UNIX_EPOCH).ok()?;
    let canonical = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    Some(NodeIdentity {
        path: canonical.to_string_lossy().into_owned(),
        size: meta.len(),
        mtime_secs: modified.as_secs() as i128,
        mtime_nanos: modified.subsec_nanos(),
    })
}

fn read_cached(cache: &Path, wanted: &NodeIdentity) -> Option<String> {
    let text = std::fs::read_to_string(cache.join(CACHE_FILE)).ok()?;
    let mut lines = text.lines();
    let version = lines.next()?;
    if !valid_node_version(version) {
        return None;
    }
    let path = lines.next()?;
    let size: u64 = lines.next()?.parse().ok()?;
    let mtime_secs: i128 = lines.next()?.parse().ok()?;
    let mtime_nanos: u32 = lines.next()?.parse().ok()?;
    (path == wanted.path
        && size == wanted.size
        && mtime_secs == wanted.mtime_secs
        && mtime_nanos == wanted.mtime_nanos)
        .then(|| version.to_string())
}

fn write_cached(cache: &Path, node: &NodeIdentity, version: &str) {
    let dir = cache;
    if std::fs::create_dir_all(dir).is_err() {
        return;
    }
    let tmp = dir.join(format!("{CACHE_FILE}.tmp.{}", std::process::id()));
    let body = format!(
        "{version}\n{}\n{}\n{}\n{}\n",
        node.path, node.size, node.mtime_secs, node.mtime_nanos
    );
    if std::fs::write(&tmp, body).is_ok() {
        if std::fs::rename(&tmp, dir.join(CACHE_FILE)).is_err() {
            let _ = std::fs::remove_file(&tmp);
        }
    }
}

fn detect() -> Option<String> {
    if let Some(version) = nonempty_env("NTH_PROCESS_VERSION") {
        return Some(version);
    }
    if let Some(version) = nonempty_env("NTH_NODE_VERSION") {
        return Some(version);
    }
    let node = node_on_path();
    let cache = cache_root();
    let node_identity = node.as_deref().and_then(identity);
    if let (Some(cache), Some(node)) = (&cache, &node_identity) {
        if let Some(version) = read_cached(cache, node) {
            return Some(version);
        }
    }
    let output = Command::new(node.as_deref().unwrap_or_else(|| Path::new("node")))
        .arg("--version")
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    let version = parse_output(&output.stdout)?;
    if let (Some(cache), Some(node)) = (&cache, &node_identity) {
        write_cached(cache, node, &version);
    }
    Some(version)
}

/// The Node.js version to use for engine checks, or `None` when `node` is not
/// on `PATH`. Detection runs once per process and is cached across runs by
/// the node executable's identity.
pub fn node_version() -> Option<String> {
    DETECTED.get_or_init(detect).clone()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_v_prefix_versions_only() {
        assert!(valid_node_version("v20.15.1"));
        assert!(valid_node_version("v22.12.0-rc.1"));
        assert!(!valid_node_version("20.15.1"));
        assert!(!valid_node_version("v20"));
        assert!(!valid_node_version("v20.x.1"));
        assert!(!valid_node_version("v0.0.0.0"));
    }

    #[test]
    fn parses_first_line_of_stdout() {
        assert_eq!(parse_output(b"v20.15.1\n"), Some("v20.15.1".to_string()));
        assert_eq!(parse_output(b"node: not found\n"), None);
        assert_eq!(parse_output(b""), None);
    }

    #[test]
    fn cached_version_requires_same_node_identity() {
        let dir =
            std::env::temp_dir().join(format!("nth-node-version-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let node = NodeIdentity {
            path: "/usr/bin/node".to_string(),
            size: 100,
            mtime_secs: 10,
            mtime_nanos: 20,
        };
        write_cached(&dir, &node, "v22.12.0");
        assert_eq!(read_cached(&dir, &node), Some("v22.12.0".to_string()));
        let other = NodeIdentity { size: 101, ..node };
        assert_eq!(read_cached(&dir, &other), None);
        let other_path = NodeIdentity {
            path: "/opt/node".to_string(),
            size: 100,
            mtime_secs: 10,
            mtime_nanos: 20,
        };
        assert_eq!(read_cached(&dir, &other_path), None);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
