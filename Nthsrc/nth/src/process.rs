// Node's `process` global has no Rust counterpart, but `lib/` reads it
// everywhere (`process.version`, `process.platform`, `process.env`,
// `process.stdout.columns`, `process.stdin.isTTY`, `process.exitCode`,
// `process.title`). This module is that surface.
//
// It is not a port of any file under `lib/`; it is the stand-in for the global
// that the ported files reference, in the same spirit as `libnthfetch`'s
// replacement of `make-fetch-happen`.

use std::collections::BTreeMap;

/// The parts of Node's `process` object that `lib/` uses.
#[derive(Debug, Clone)]
pub struct Process {
    /// `process.version`. Unlike Node, a Rust binary has no interpreter version
    /// to report. `current()` reads `NTH_PROCESS_VERSION` when set and otherwise
    /// reports `"v0.0.0"`; `cli/validate-engines.js`'s message therefore needs a
    /// real value supplied by the caller. FLAG: kept as a field (not deleted)
    /// because the message text is part of the ported behaviour.
    pub version: String,
    /// `process.platform` — `"win32"`, `"linux"`, `"darwin"`, ...
    pub platform: String,
    /// `process.env`
    pub env: BTreeMap<String, String>,
    /// `process.argv`
    pub argv: Vec<String>,
    /// `process.title`
    pub title: String,
    /// `process.stdin.isTTY`
    pub stdin_is_tty: bool,
    /// `process.stdout.isTTY`
    pub stdout_is_tty: bool,
    /// `process.stdout.columns` (`None` when not a TTY, like `undefined`)
    pub stdout_columns: Option<usize>,
    /// `process.exitCode`
    pub exit_code: Option<i32>,
}

impl Process {
    /// Snapshot the real environment.
    pub fn current() -> Self {
        let platform = match std::env::consts::OS {
            "macos" => "darwin".to_string(),
            other => other.to_string(),
        };
        Process {
            version: std::env::var("NTH_PROCESS_VERSION").unwrap_or_else(|_| "v0.0.0".to_string()),
            platform,
            env: std::env::vars().collect(),
            argv: std::env::args().collect(),
            title: String::new(),
            // Rust's std has no isatty; the CLI is expected to fill these in from
            // its terminal layer. FLAG: defaulting to false matches Node's
            // behaviour when output is redirected, which is the safe branch.
            stdin_is_tty: false,
            stdout_is_tty: false,
            stdout_columns: None,
            exit_code: None,
        }
    }

    /// `process.env.NAME`
    pub fn env_get(&self, name: &str) -> Option<&str> {
        self.env.get(name).map(String::as_str)
    }
}
