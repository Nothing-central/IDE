//! Port of `lib/read-package.js`.
//!
//! FLAG (`json-parse-even-better-errors`): JS adds a human-friendly context
//! line and strips a BOM. This port strips a leading BOM and uses
//! `serde_json`'s error text in the same `Invalid package.json: ...` wrapper.

use crate::PkgError;
use std::path::Path;

/// `read(filename)` — read UTF-8; wrap failures with the JS prefix.
pub fn read(filename: &Path) -> Result<String, PkgError> {
    match std::fs::read_to_string(filename) {
        Ok(data) => Ok(data),
        Err(err) => Err(PkgError::new(format!(
            "Could not read package.json: {err}"
        ))),
    }
}

/// `parse(data)`
pub fn parse(data: &str) -> Result<serde_json::Value, PkgError> {
    let data = data.strip_prefix('\u{feff}').unwrap_or(data);
    match serde_json::from_str::<serde_json::Value>(data) {
        Ok(content) => Ok(content),
        Err(err) => Err(PkgError::new(format!("Invalid package.json: {err}"))),
    }
}

/// `readPackage(filename)`
pub fn read_package(filename: &Path) -> Result<serde_json::Value, PkgError> {
    parse(&read(filename)?)
}
