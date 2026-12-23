//! Port of `lib/cli/validate-engines.js`.
//!
//! The JS file exists to catch syntax errors on Node versions too old to parse
//! the rest of the CLI: it installs `uncaughtException`/`unhandledRejection`
//! listeners, then loads `cli/entry.js`. A Rust binary has no equivalent of a
//! parse-time failure at run time, so the listeners cannot be installed the same
//! way. What is preserved is the message text, the loaded engine values and the
//! `off()` handshake that `cli/entry.js` calls once it knows its own syntax is
//! fine.
//!
//! FLAG: the two messages are computed from `package.json` in JS. Rust cannot
//! read `package.json` at compile time without a build script, and this port has
//! no `include_str!` wiring yet, so the two values are constants copied from
//! `cli-latest/cli-latest/package.json` (`version` and
//! `engines.node`). They must be kept in step with that file.

use crate::process::Process;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Once;

/// The npm release whose behavior this port follows (`cli-latest` version).
pub const NPM_COMPAT_VERSION: &str = crate::NPM_COMPAT_VERSION;
/// `package.json` `engines.node`.
pub const NODE_ENGINES: &str = "^22.22.2 || ^24.15.0 || >=26.0.0";

/// The object passed to the CLI entry point, and the `off` handle it gets back.
pub struct ValidateEngines {
    /// `process.version`
    pub node: String,
    /// `` `v${version}` ``
    pub npm: String,
    /// `engines.node`
    pub engines: String,
    pub unsupported_message: String,
    pub broken_message: String,
    /// Set by `off()`. The JS version removes the two listeners; here it records
    /// that the syntax-error guard no longer applies.
    disabled: AtomicBool,
}

impl ValidateEngines {
    /// `off: () => { process.off(...); process.off(...) }`
    pub fn off(&self) {
        self.disabled.store(true, Ordering::Relaxed);
    }

    pub fn is_off(&self) -> bool {
        self.disabled.load(Ordering::Relaxed)
    }

    /// The JS `syntaxErrorHandler`: print `brokenMessage` and the error, then
    /// `process.exit(1)`, but only for a `SyntaxError`.
    ///
    /// Returns `Some(1)` when the JS code would have exited, `None` when it would
    /// have rethrown. The caller is responsible for the actual exit, because Rust
    /// panics are not caught here.
    pub fn syntax_error_handler(&self, is_syntax_error: bool, error_display: &str) -> Option<i32> {
        if self.disabled.load(Ordering::Relaxed) {
            return None;
        }
        if is_syntax_error {
            eprintln!("{}\n\nERROR:", self.broken_message);
            eprintln!("{error_display}");
            return Some(1);
        }
        None
    }
}

/// Print one notice per process when `node` is not on PATH. Engine filtering
/// is skipped in that case instead of using the `v0.0.0` placeholder.
pub fn warn_missing_node_once() {
    static ONCE: Once = Once::new();
    ONCE.call_once(|| {
        libnthproclog::log::warn(vec![
            "nth".to_string(),
            "Node.js was not found on PATH; skipping engine checks.".to_string(),
        ]);
    });
}

/// `module.exports = (process, getCli) => { ... return cli(process, {...}) }`
///
/// `get_cli` is the JS `() => require(cliEntry)`: the caller supplies the entry
/// point, which is why this function takes a closure instead of importing
/// `cli/entry` (that module is not ported yet).
pub fn validate<R>(process: &Process, get_cli: impl FnOnce(&ValidateEngines) -> R) -> R {
    let node = process.version.clone();
    let npm = format!("v{NPM_COMPAT_VERSION}");
    let engines = NODE_ENGINES.to_string();
    let nth = crate::VERSION;

    let unsupported_message = format!(
        "nth {nth} (npm-compat {npm}) does not support Node.js {node}. This version of nth supports the following node versions: `{engines}`. You can find the latest version at https://nodejs.org/."
    );
    let broken_message = format!(
        "ERROR: nth {nth} (npm-compat {npm}) is known not to run on Node.js {node}.  This version of nth supports the following node versions: `{engines}`. You can find the latest version at https://nodejs.org/."
    );

    let engines = ValidateEngines {
        node,
        npm,
        engines,
        unsupported_message,
        broken_message,
        disabled: AtomicBool::new(false),
    };

    // `const cli = getCli()` — required only after the error handlers are set up.
    get_cli(&engines)
}
