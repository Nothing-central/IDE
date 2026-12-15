//! Error type for this crate.
//!
//! JS uses plain `Error` objects with ad-hoc properties (the `NotFoundError`
//! class in `entry-index.js` plus `code`/`path`/`sri`/`expected`/`found` added
//! by the content helpers). This struct is that bag.

use std::fmt;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Error {
    pub message: String,
    pub code: Option<String>,
    pub cache: Option<String>,
    pub key: Option<String>,
    pub path: Option<String>,
    pub sri: Option<String>,
    pub expected: Option<String>,
    pub found: Option<String>,
}

impl Error {
    pub fn new(message: impl Into<String>) -> Self {
        Error {
            message: message.into(),
            ..Default::default()
        }
    }

    pub fn coded(message: impl Into<String>, code: &str) -> Self {
        Error {
            message: message.into(),
            code: Some(code.to_string()),
            ..Default::default()
        }
    }

    pub fn is(&self, code: &str) -> bool {
        self.code.as_deref() == Some(code)
    }

    pub fn is_not_found(&self) -> bool {
        self.is("ENOENT")
    }

    /// `new index.NotFoundError(cache, key)`
    pub fn not_found(cache: &std::path::Path, key: &str) -> Self {
        Error {
            message: format!("No cache entry for {key} found in {}", cache.display()),
            code: Some("ENOENT".to_string()),
            cache: Some(cache.display().to_string()),
            key: Some(key.to_string()),
            ..Default::default()
        }
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for Error {}

impl From<std::io::Error> for Error {
    fn from(err: std::io::Error) -> Self {
        let code = match err.kind() {
            std::io::ErrorKind::NotFound => Some("ENOENT".to_string()),
            std::io::ErrorKind::PermissionDenied => Some("EPERM".to_string()),
            std::io::ErrorKind::AlreadyExists => Some("EEXIST".to_string()),
            _ => None,
        };
        Error {
            message: err.to_string(),
            code,
            ..Default::default()
        }
    }
}

impl From<serde_json::Error> for Error {
    fn from(err: serde_json::Error) -> Self {
        Error::new(err.to_string())
    }
}
