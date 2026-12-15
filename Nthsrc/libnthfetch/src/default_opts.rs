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

/// JS `process.arch` spelling for the current target.
/// FLAG: only the common targets are mapped; anything else passes Rust's
/// `ARCH` string through unchanged.
fn node_arch() -> &'static str {
    match std::env::consts::ARCH {
        "x86_64" => "x64",
        "aarch64" => "arm64",
        "x86" => "ia32",
        "powerpc64" => "ppc64",
        "powerpc" => "ppc",
        other => other,
    }
}

/// JS `process.platform` spelling for the current target.
/// FLAG: only the common targets are mapped; anything else passes Rust's
/// `OS` string through unchanged.
fn node_platform() -> &'static str {
    match std::env::consts::OS {
        "macos" => "darwin",
        "windows" => "win32",
        "solaris" => "sunos",
        other => other,
    }
}

/// JS: `${pkg.name}@${pkg.version}/node@${process.version}+${process.arch} (${process.platform})`
///
/// STRUCTURAL DIFFERENCE, FLAG: there is no Node here, so `node@<version>`
/// cannot be reproduced. It becomes `rust`, with no runtime version
/// (std offers no way to read the rustc version at runtime without a build
/// script). `pkg.name` / `pkg.version` come from THIS crate's Cargo metadata,
/// not npm-registry-fetch's package.json, so the string starts with
/// `libnthfetch@<ver>` rather than `npm-registry-fetch@<ver>`.
///
/// Registries that sniff the UA for `npm/` will not recognize it. Say the
/// word if you want a different UA string.
fn user_agent() -> String {
    format!(
        "{}@{}/rust+{} ({})",
        env!("CARGO_PKG_NAME"),
        env!("CARGO_PKG_VERSION"),
        node_arch(),
        node_platform(),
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
        assert!(ua.starts_with("libnthfetch@"));
        assert!(ua.contains("/rust+"));
        assert!(ua.ends_with(')'));
    }
}
