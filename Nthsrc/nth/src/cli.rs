//! Port of `lib/cli.js`.
//!
//! JS:
//! ```js
//! try { const { enableCompileCache } = require('node:module'); if (enableCompileCache) enableCompileCache() } catch (e) {}
//! const validateEngines = require('./cli/validate-engines.js')
//! const cliEntry = require('node:path').resolve(__dirname, 'cli/entry.js')
//! module.exports = (process) => validateEngines(process, () => require(cliEntry))
//! ```
//!
//! `enableCompileCache()` warms V8's on-disk compile cache. There is no Rust
//! counterpart and nothing observable to preserve, so it has no equivalent here.

#[cfg(feature = "cli")]
pub mod entry;
#[cfg(feature = "cli")]
pub mod exit_handler;
#[cfg(feature = "cli")]
pub mod update_notifier;
pub mod validate_engines;

use crate::process::Process;
use validate_engines::ValidateEngines;

/// `module.exports = (process) => validateEngines(process, () => require(cliEntry))`
pub fn run<R>(process: &Process, get_cli: impl FnOnce(&ValidateEngines) -> R) -> R {
    validate_engines::validate(process, get_cli)
}
