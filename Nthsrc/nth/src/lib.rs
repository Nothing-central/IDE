//! The embeddable `nth` library.
//!
//! `nth` is a Rust port of the npm CLI. The binary in `main.rs` is a thin
//! wrapper: everything below is also usable as a plain Rust library crate, with
//! no JavaScript runtime, no Node.js install and no child process.
//!
//! The public contract for embedders is described in `Nthsrc/api.md`. The
//! stable surface is `nth::api`; the modules below it are the direct ports of
//! the npm JavaScript files and follow the same one-file-per-file convention.

pub mod api;
#[cfg(feature = "cli")]
pub mod base_cmd;
pub mod cli;

/// The nth release version.
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

/// The npm release whose behavior this port follows.
pub const NPM_COMPAT_VERSION: &str = libnthconfig::NPM_COMPAT_VERSION;

/// The `--version` line: nth's own version plus the npm behavior series.
pub fn version_string() -> String {
    let major = NPM_COMPAT_VERSION
        .split('.')
        .next()
        .unwrap_or(NPM_COMPAT_VERSION);
    format!("nth {VERSION} (npm-compatible with {major}.x behavior)")
}

/// Version string used in cache keys: the nth crate version plus the npm
/// compatibility version this port follows.
pub fn nth_version_string() -> String {
    format!("nth {VERSION} (npm-compat {NPM_COMPAT_VERSION})")
}

#[cfg(feature = "cli")]
pub mod commands;
#[cfg(feature = "cli")]
pub mod npm;
pub mod process;
#[cfg(feature = "cli")]
pub mod utils;

pub use api::{
    ApiError, Change, ChangeAction, InstallReport, InstallRequest, Nth, UninstallRequest,
};
pub use libntharborist::SaveType;
