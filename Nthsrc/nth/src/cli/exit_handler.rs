//! Port of `lib/cli/exit-handler.js`.
//!
//! Node's `process.on('exit' | 'uncaughtException' | 'unhandledRejection')`
//! has no Rust equivalent. The port keeps the same state machine and the same
//! user-visible lines, but `exit()` is called explicitly by `entry.rs`; there
//! are no process events to register or remove.
//!
//! FLAG (`lib/utils/error-message.js`): JS runs every error through
//! `errorMessage()` (EACCES/EJSONPARSE summaries, stack splitting). That module
//! is not ported, so `#logConsoleError()` prints the plain message here.

use crate::npm::{Npm, NpmError};
use libnthproclog::{log, output, Meta};

pub struct ExitHandler {
    exited: bool,
    exit_error_message: bool,
    no_npm_error: bool,
}

impl Default for ExitHandler {
    fn default() -> Self {
        Self::new()
    }
}

impl ExitHandler {
    pub fn new() -> Self {
        ExitHandler {
            exited: false,
            exit_error_message: false,
            no_npm_error: false,
        }
    }

    /// `registerUncaughtHandlers()` — nothing to register without process
    /// events; kept so the entry point reads like the JS one.
    pub fn register_uncaught_handlers(&self) {}

    /// `exit(err)` — returns the code the process should use.
    ///
    /// `exit_code` stands in for `process.exitCode` (set by commands such as
    /// `checkExpected` in the JS base class).
    pub fn exit(
        &mut self,
        npm: Option<&mut Npm>,
        err: Option<NpmError>,
        exit_code: Option<i32>,
    ) -> i32 {
        self.exited = true;

        let mut npm = npm;
        let Some(npm_ref) = npm.as_deref_mut() else {
            self.log_no_npm_error(err.as_ref());
            let code = err
                .as_ref()
                .and_then(|e| e.exit_code)
                .or(exit_code)
                .unwrap_or(1);
            return code;
        };

        if !npm_ref.loaded {
            self.log_console_error(
                err.as_ref()
                    .map(NpmError::to_string)
                    .unwrap_or_else(|| "Exit prior to config file resolving".to_string())
                    .as_str(),
            );
            let code = err
                .as_ref()
                .and_then(|e| e.exit_code)
                .or(exit_code)
                .unwrap_or(1);
            return code;
        }

        self.exit_error_message = err.as_ref().is_some_and(|e| !e.suppress_error);

        let code = err
            .as_ref()
            .and_then(|e| e.exit_code)
            .or(exit_code)
            .unwrap_or_else(|| if err.is_some() { 1 } else { 0 });

        // `process.stderr.write('', () => process.stdout.write('', () =>
        // process.exit(exitCode)))` — flush both streams before exiting.
        use std::io::Write;
        let _ = std::io::stderr().flush();
        let _ = std::io::stdout().flush();

        self.handle_process_exit(code, npm_ref)
    }

    /// `#handleProcessExit(code)` — the messages the JS `exit` event prints.
    fn handle_process_exit(&mut self, code: i32, npm: &mut Npm) -> i32 {
        let exit_code = if self.exited {
            code
        } else if code != 0 {
            code
        } else {
            1
        };

        if !npm.loaded && !self.exited {
            self.log_console_error(&format!(
                "Process exited unexpectedly with code: {exit_code}"
            ));
            return exit_code;
        }

        log::verbose(vec![
            "cwd".to_string(),
            std::env::current_dir()
                .map(|p| p.to_string_lossy().into_owned())
                .unwrap_or_default(),
        ]);
        log::verbose(vec!["os".to_string(), format!("{} {}", os_type(), os_release())]);
        log::verbose(vec![
            "node".to_string(),
            std::env::var("NTH_PROCESS_VERSION").unwrap_or_else(|_| "v0.0.0".into()),
        ]);
        log::verbose(vec!["npm ".to_string(), format!("v{}", npm.version())]);

        if let Some(message) = npm.update_notification.clone() {
            let mut meta = Meta::default();
            meta.force = Some(true);
            log::emit_with("notice", vec![String::new(), message], meta);
        }

        if !self.exited {
            log::error(vec![String::new(), "Exit handler never called!".to_string()]);
            log::error(vec![
                String::new(),
                "This is an error with npm itself. Please report this error at:".to_string(),
            ]);
            log::error(vec![
                String::new(),
                "  <https://github.com/npm/cli/issues>".to_string(),
            ]);
            if npm.silent() {
                output::error(String::new());
            }
        }

        log::verbose(vec!["exit".to_string(), exit_code.to_string()]);

        if exit_code != 0 {
            log::verbose(vec!["code".to_string(), exit_code.to_string()]);
        } else {
            log::info(vec!["ok".to_string()]);
        }

        // FLAG: `LogFile` is not ported, so there are never any log files to
        // point at. Printing `exitErrorMessage()` here would claim a write
        // failure; suppress it until the log file lands. The error itself is
        // already printed by `Npm::report_error()`.
        if self.exit_error_message && !npm.log_files().is_empty() {
            log::error(vec![String::new(), npm.exit_error_message()]);
        }

        exit_code
    }

    /// `#logNoNpmError(err)`
    fn log_no_npm_error(&mut self, err: Option<&NpmError>) -> bool {
        if !self.no_npm_error {
            self.no_npm_error = true;
            self.log_console_error(&match err {
                Some(err) => format!("Exit prior to setting npm in exit handler\n{err}"),
                None => "Exit prior to setting npm in exit handler".to_string(),
            });
        }
        true
    }

    /// `#logConsoleError(err)`
    fn log_console_error(&self, message: &str) {
        eprintln!("{message}");
    }
}

fn os_type() -> String {
    match std::env::consts::OS {
        "macos" => "Darwin".to_string(),
        "linux" => "Linux".to_string(),
        "windows" => "Windows_NT".to_string(),
        other => other.to_string(),
    }
}

fn os_release() -> String {
    // Node's `os.release()` is `uname -r`. On Linux that is this file; on other
    // platforms report the kernel-independent fallback.
    std::fs::read_to_string("/proc/sys/kernel/osrelease")
        .map(|s| s.trim().to_string())
        .unwrap_or_else(|_| std::env::consts::OS.to_string())
}
