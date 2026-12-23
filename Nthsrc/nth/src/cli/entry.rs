//! Port of `lib/cli/entry.js`.
//!
//! FLAG: `require('graceful-fs').gracefulify(require('node:fs'))` has no Rust
//! counterpart; `std::fs` is used directly and a failing read is a normal
//! `io::Error` (no retry/EMFILE queue).
//!
//! FLAG: `process.title = 'npm'` is not portable. The computed title is
//! logged (and stored on `Npm`) but the OS process title is left alone.
//!
//! FLAG: `updateNotifier(npm).then(...)` is fired without awaiting in JS. Here
//! it runs after the command because Rust cannot hold `&mut Npm` in two
//! futures; the current notifier never fetches (see `update_notifier.rs`), so
//! the ordering is not observable yet.

use crate::cli::exit_handler::ExitHandler;
use crate::cli::update_notifier::update_notifier;
use crate::cli::validate_engines::ValidateEngines;
use crate::npm::Npm;
use crate::process::Process;
use libnthproclog::{log, output};
use libnthsemver::satisfies;

/// `module.exports = async (process, validateEngines) => ...`
pub async fn cli(process: &Process, engines: &ValidateEngines) -> i32 {
    let mut exit_handler = ExitHandler::new();
    let mut npm = Npm::new(process);

    log::verbose(vec![
        "cli".to_string(),
        process
            .argv
            .iter()
            .take(2)
            .cloned()
            .collect::<Vec<_>>()
            .join(" "),
    ]);
    log::info(vec!["using".to_string(), format!("nth@{}", npm.version())]);
    log::info(vec![
        "using".to_string(),
        format!("node@{}", process.version),
    ]);

    engines.off();
    exit_handler.register_uncaught_handlers();

    if libnthinstallchecks::node_version().is_none() {
        crate::cli::validate_engines::warn_missing_node_once();
    } else if !satisfies(&engines.node, &engines.engines, true) {
        log::warn(vec!["cli".to_string(), engines.unsupported_message.clone()]);
    }

    let result = match npm.load().await {
        Ok(result) => result,
        Err(err) => {
            let code = err.exit_code;
            return exit_handler.exit(Some(&mut npm), Some(err), code);
        }
    };

    if !result.exec {
        return exit_handler.exit(Some(&mut npm), None, None);
    }

    let Some(command) = result.command else {
        output::standard(npm.usage());
        return exit_handler.exit(Some(&mut npm), None, Some(1));
    };

    // Options are prefixed by a hyphen-minus (-, \u2d). Other dash-type chars
    // look similar but are invalid.
    let non_dash_args: Vec<String> = npm
        .argv
        .iter()
        .filter(|arg| {
            arg.chars().next().is_some_and(|c| {
                matches!(
                    c,
                    '\u{2010}'..='\u{2015}' | '\u{2212}' | '\u{FE58}' | '\u{FE63}' | '\u{FF0D}'
                )
            })
        })
        .cloned()
        .collect();
    if !non_dash_args.is_empty() {
        log::error(vec![
            "arg".to_string(),
            "Argument starts with non-ascii dash, this is probably invalid:".to_string(),
            libnthredact::redact_log(&non_dash_args.join(", ")),
        ]);
    }

    let exec_result = npm.exec(&command, &result.args).await;
    match update_notifier(&mut npm).await {
        Some(message) => npm.update_notification = Some(message),
        None => {}
    }

    match exec_result {
        Ok(()) => exit_handler.exit(Some(&mut npm), None, None),
        Err(err) => {
            npm.report_error(&err);
            npm.finish(Some(&err));
            let code = err.exit_code;
            exit_handler.exit(Some(&mut npm), Some(err), code)
        }
    }
}
