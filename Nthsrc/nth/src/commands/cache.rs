//! `nth cache` — nth-specific cache information command.
//!
//! npm's `cache` command manages npm's cache. nth keeps its own cache and
//! only reports the path and size here; subcommands such as `clean` are not
//! ported.

use crate::base_cmd::BaseCommand;
use crate::npm::{Npm, NpmError};
use libnthproclog::output;
use std::path::Path;

pub const COMMAND: BaseCommand = BaseCommand {
    name: "cache",
    description: "Show the nth cache directory and its size",
    usage: &[""],
    params: &[],
    skip_config_validation: false,
};

fn dir_size(path: &Path) -> u64 {
    let Ok(entries) = std::fs::read_dir(path) else {
        return 0;
    };
    let mut total: u64 = 0;
    for entry in entries.flatten() {
        let path = entry.path();
        let Ok(meta) = std::fs::symlink_metadata(&path) else {
            continue;
        };
        if meta.is_dir() {
            total = total.saturating_add(dir_size(&path));
        } else {
            total = total.saturating_add(meta.len());
        }
    }
    total
}

fn human_size(bytes: u64) -> String {
    const UNITS: [&str; 5] = ["B", "KiB", "MiB", "GiB", "TiB"];
    let mut value = bytes as f64;
    let mut unit = 0;
    while value >= 1024.0 && unit < UNITS.len() - 1 {
        value /= 1024.0;
        unit += 1;
    }
    if unit == 0 {
        format!("{bytes} {}", UNITS[unit])
    } else {
        format!("{value:.1} {}", UNITS[unit])
    }
}

pub async fn exec(npm: &mut Npm, args: &[String]) -> Result<(), NpmError> {
    match args.first().map(String::as_str) {
        None | Some("info") => {}
        Some(other) => {
            return Err(COMMAND.usage_error(&format!("Unknown cache subcommand `{other}`")));
        }
    }

    let cache = npm.cache();
    let size = dir_size(&cache);
    output::standard(format!("nth cache: {}", cache.display()));
    output::standard(format!("size: {size} bytes ({})", human_size(size)));
    output::standard(
        "Old nth data in ~/.npm is not used by nth and can be removed by hand.".to_string(),
    );
    Ok(())
}
