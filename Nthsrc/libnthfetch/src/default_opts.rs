//! libnthfetch — default_opts.rs
//! Port of npm-registry-fetch `lib/default-opts.js`.
//!
//! NEW CRATE `libnthfetch` (shared port of npm-registry-fetch; will replace
//! the stand-in `fetch` functions in libnthteam / libnthsearch / libnthpublish).
//! Needs adding to the root workspace `members`.
//!
//! JS:
//!   module.exports = {
//!     maxSockets: 12,
//!     method: 'GET',
//!     registry: 'https://registry.npmjs.org/',
//!     timeout: 5 * 60 * 1000, // 5 minutes
//!     strictSSL: true,
//!     noProxy: process.env.NOPROXY,
//!     userAgent: `${pkg.name}@${pkg.version}/node@${process.version}+${process.arch} (${process.platform})`,
//!   }
//!
//! Callers in JS do `{ ...defaultOpts, ...opts }`. That merge belongs to the
//! options type in lib.rs (index.js), not here; this file only holds the
//! defaults.

use std::sync::OnceLock;
use std::time::Duration;

/// The nth release version (must match `nth/Cargo.toml`).
pub const NTH_VERSION: &str = "0.3.0";
/// The npm release whose behavior this port follows.
pub const NPM_COMPAT_VERSION: &str = "12.2.3";

#[derive(Debug, Clone)]
pub struct DefaultOpts {
    /// `maxSockets: 12`
    pub max_sockets: u32,
    /// `method: 'GET'`
    pub method: &'static str,
    /// `registry: 'https://registry.npmjs.org/'`
    pub registry: &'static str,
    /// `timeout: 5 * 60 * 1000` (ms) -> 5 minutes
    pub timeout: Duration,
    /// `strictSSL: true`
    pub strict_ssl: bool,
    /// `noProxy: process.env.NOPROXY` — `None` when unset.
    /// FLAG: read once, lazily, on first call to `default_opts()` (JS reads
    /// it once at `require` time; close, not identical). A non-UTF-8 value
    /// becomes `None`; JS would carry the bytes through.
    pub no_proxy: Option<String>,
    /// See `user_agent()` for the flagged differences from the JS string.
    pub user_agent: String,
}

/// The fallback User-Agent when no config-provided user agent is passed:
/// `nth/<nth version> (npm-compat <npm compat version>) node/<node version>`.
fn user_agent() -> String {
    let node = std::env::var("NTH_PROCESS_VERSION")
        .or_else(|_| std::env::var("NTH_NODE_VERSION"))
        .ok()
        .filter(|value| !value.trim().is_empty())
        .unwrap_or_else(|| "unknown".to_string());
    format!(
        "nth/{} (npm-compat {}) node/{node}",
        NTH_VERSION, NPM_COMPAT_VERSION,
    )
}

/// The defaults object. Built once, on first use.
pub fn default_opts() -> &'static DefaultOpts {
    static DEFAULTS: OnceLock<DefaultOpts> = OnceLock::new();
    DEFAULTS.get_or_init(|| DefaultOpts {
        max_sockets: 12,
        method: "GET",
        registry: "https://registry.npmjs.org/",
        timeout: Duration::from_millis(5 * 60 * 1000), // 5 minutes
        strict_ssl: true,
        no_proxy: std::env::var("NOPROXY").ok(),
        user_agent: user_agent(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn constants_match_js() {
        let d = default_opts();
        assert_eq!(d.max_sockets, 12);
        assert_eq!(d.method, "GET");
        assert_eq!(d.registry, "https://registry.npmjs.org/");
        assert_eq!(d.timeout, Duration::from_secs(300));
        assert!(d.strict_ssl);
    }

    #[test]
    fn user_agent_shape() {
        let ua = default_opts().user_agent.as_str();
        assert!(ua.starts_with("nth/"));
        assert!(ua.contains(" (npm-compat 12.2.3) node/"));
    }
}
