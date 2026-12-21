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
pub mod base_cmd;
pub mod cli;

/// Version string used in cache keys: the nth crate version plus the npm
/// version this port follows.
pub fn nth_version_string() -> String {
    format!("nth {} (npm {})", env!("CARGO_PKG_VERSION"), crate::npm::VERSION)
}

pub mod commands;
pub mod npm;
pub mod process;
pub mod utils;

pub use api::{
    ApiError, Change, ChangeAction, InstallReport, InstallRequest, Nth, UninstallRequest,
};
pub use libntharborist::SaveType;
