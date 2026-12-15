//! Port of `lib/cli/update-notifier.js`.
//!
//! FLAG: the JS module fetches `pacote.manifest('npm@*')` to find the latest
//! npm. `pacote` is not ported, so the network check and the banner cannot be
//! reproduced yet. The opt-out conditions (config, global self-update, CI) and
//! the weekly throttle are ported; when a check would be due this returns
//! `None` instead of fetching. Nothing is written to
//! `_update-notifier-last-checked`, so a future port will check immediately.
//!
//! `ci-info` is also reduced (see `libnthconfig::definitions`'s note): only the
//! common CI environment variables are read.

use crate::npm::Npm;
use std::time::{Duration, SystemTime};

const DAILY: Duration = Duration::from_secs(60 * 60 * 24);
const WEEKLY: Duration = Duration::from_secs(7 * 60 * 60 * 24);

fn is_ci() -> bool {
    [
        "CI",
        "CONTINUOUS_INTEGRATION",
        "BUILD_NUMBER",
        "RUN_ID",
        "GITHUB_ACTIONS",
        "GITLAB_CI",
        "CIRCLECI",
        "TRAVIS",
        "JENKINS_URL",
    ]
    .iter()
    .any(|key| std::env::var_os(key).is_some())
}

/// `module.exports = async npm => ...`
pub async fn update_notifier(npm: &mut Npm) -> Option<String> {
    if !npm.config.get("update-notifier").as_bool().unwrap_or(true) {
        return None;
    }

    let flat = npm.flat_options();
    if flat.get("global").and_then(|v| v.as_bool()) == Some(true)
        && matches!(npm.command(), Some("install") | Some("update"))
        && npm.argv.iter().any(|arg| {
            arg == "npm" || arg.starts_with("npm@")
        })
    {
        return None;
    }

    if is_ci() {
        return None;
    }

    // The throttle: JS stats `<cache>/../_update-notifier-last-checked`.
    let file = npm.cache().join("..").join("_update-notifier-last-checked");
    let last_checked = std::fs::metadata(&file)
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| t.elapsed().ok())
        .map(|elapsed| elapsed)
        .unwrap_or(WEEKLY + Duration::from_secs(1));
    let duration = WEEKLY;
    if last_checked < duration {
        return None;
    }

    // FLAG: `updateCheck()` needs pacote. Do not write the throttle file, so
    // the check stays due once pacote is ported.
    let _ = DAILY;
    None
}

/// `lastCheckedFile(npm)` — exposed for the future port and for tests.
pub fn last_checked_file(cache: &std::path::Path) -> std::path::PathBuf {
    cache.join("..").join("_update-notifier-last-checked")
}

/// Only used to make the JS `Date` arithmetic explicit; kept private.
#[allow(dead_code)]
fn now() -> SystemTime {
    SystemTime::now()
}
