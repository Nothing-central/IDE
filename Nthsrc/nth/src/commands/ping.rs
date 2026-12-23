//! Port of `lib/commands/ping.js`.
//!
//! JS waits inside `npm-registry-fetch`; nothing redraws the spinner during
//! that wait because `setInterval` did it. This port has no timer thread, so
//! the command drives `Display::tick()` from a 30 ms interval while the fetch
//! future is pending — the caller-driven animation the display rework asks for.

use crate::base_cmd::BaseCommand;
use crate::npm::{Npm, NpmError};
use libnthproclog::{log, output, Meta};
use std::time::{Duration, Instant};

pub const COMMAND: BaseCommand = BaseCommand {
    name: "ping",
    description: "Ping the configured registry",
    usage: &[""],
    params: &["registry"],
    skip_config_validation: false,
};

pub async fn exec(npm: &mut Npm) -> Result<(), NpmError> {
    let registry = npm.config.get("registry");
    let clean_registry = libnthredact::redact(&registry.as_str().unwrap_or(""));
    log::notice(vec!["PING".to_string(), clean_registry.clone()]);

    let start = Instant::now();
    let opts = npm.fetch_options();
    let details = {
        let display = &npm.display;
        let fut = crate::utils::ping::ping(&opts);
        tokio::pin!(fut);
        let mut interval = tokio::time::interval(Duration::from_millis(30));
        loop {
            tokio::select! {
                res = &mut fut => break res.map_err(NpmError::from_fetch)?,
                _ = interval.tick() => display.tick(),
            }
        }
    };
    let time = start.elapsed().as_millis() as u64;

    log::notice(vec!["PONG".to_string(), format!("{time}ms")]);

    if npm.flat_options()["json"].as_bool().unwrap_or(false) {
        let mut value = serde_json::Map::new();
        value.insert("registry".into(), serde_json::Value::String(clean_registry));
        value.insert("time".into(), serde_json::Value::Number(time.into()));
        value.insert("details".into(), details);
        output::buffer_json(serde_json::Value::Object(value), Meta::default());
    } else if details.as_object().is_some_and(|o| !o.is_empty()) {
        log::notice(vec![
            "PONG".to_string(),
            serde_json::to_string_pretty(&details).unwrap_or_default(),
        ]);
    }

    Ok(())
}
