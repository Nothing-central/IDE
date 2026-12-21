//! Node.js version detection for engine checks.
//!
//! The Rust binary has no JavaScript runtime. When `node` is available on
//! `PATH`, ask it once for `node --version` (read-only, never used for install
//! work). `NTH_PROCESS_VERSION` (tests) and `NTH_NODE_VERSION` can override the
//! detected value. When no Node.js is found, return `None` so callers can skip
//! engine filtering instead of pretending the version is `v0.0.0`.

use std::process::{Command, Stdio};
use std::sync::OnceLock;

static DETECTED: OnceLock<Option<String>> = OnceLock::new();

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
    let (Some(major), Some(minor), Some(patch)) =
        (parts.next(), parts.next(), parts.next())
    else {
        return false;
    };
    if parts.next().is_some() {
        return false;
    }
    [major, minor, patch].iter().all(|part| {
        !part.is_empty() && part.bytes().all(|byte| byte.is_ascii_digit())
    })
}

fn parse_output(bytes: &[u8]) -> Option<String> {
    let text = String::from_utf8(bytes.to_vec()).ok()?;
    let line = text.lines().next()?.trim();
    valid_node_version(line).then(|| line.to_string())
}

fn detect() -> Option<String> {
    if let Some(version) = nonempty_env("NTH_PROCESS_VERSION") {
        return Some(version);
    }
    if let Some(version) = nonempty_env("NTH_NODE_VERSION") {
        return Some(version);
    }
    let output = Command::new("node")
        .arg("--version")
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    parse_output(&output.stdout)
}

/// The Node.js version to use for engine checks, or `None` when `node` is not
/// on `PATH`. Runs the detection once per process.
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
}
