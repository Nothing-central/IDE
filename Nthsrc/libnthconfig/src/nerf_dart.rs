//! Port of `lib/nerf-dart.js`.
//!
//! ```js
//! const parsed = new URL(url)
//! const from = `${parsed.protocol}//${parsed.host}${parsed.pathname}`
//! const rel = new URL('.', from)
//! return `//${rel.host}${rel.pathname}`
//! ```
//!
//! JS throws a `TypeError` for an invalid URL. The Rust port returns `None`
//! for that case so callers decide; `Config::clearCredentialsByURI` and
//! `getCredentialsByURI` still call it with `registry`, which always parses.

/// Map a URL to its registry identifier (`//host/path/`).
pub fn nerf_dart(url: &str) -> Option<String> {
    let parsed = url::Url::parse(url).ok()?;
    // JS `parsed.protocol` includes the colon; `url::Url::scheme()` does not.
    let from = format!(
        "{}://{}{}",
        parsed.scheme(),
        host_with_port(&parsed),
        parsed.path()
    );
    let base = url::Url::parse(&from).ok()?;
    let relative = base.join(".").ok()?;
    Some(format!(
        "//{}{}",
        host_with_port(&relative),
        relative.path()
    ))
}

/// `url.host` in JS: hostname plus `:port` when the port is non-default.
fn host_with_port(url: &url::Url) -> String {
    match (url.host_str(), url.port()) {
        (Some(host), Some(port)) => format!("{host}:{port}"),
        (Some(host), None) => host.to_string(),
        (None, _) => String::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn maps_to_directory() {
        assert_eq!(
            nerf_dart("https://registry.npmjs.org/").as_deref(),
            Some("//registry.npmjs.org/")
        );
        assert_eq!(
            nerf_dart("https://registry.example.com/npm/foo").as_deref(),
            Some("//registry.example.com/npm/")
        );
        assert_eq!(nerf_dart("not a url"), None);
    }
}
