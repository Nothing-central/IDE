// make_error.rs
pub use crate::errors::GitError;
use regex::Regex;

#[allow(dead_code)]
pub struct RawSpawnError {
    pub stderr: String,
    pub stdout: String,
    pub code: Option<i32>,
}

fn connection_error_re() -> Regex {
    Regex::new(
        &[
            "remote error: Internal Server Error",
            "The remote end hung up unexpectedly",
            "Connection timed out",
            "Operation timed out",
            "Failed to connect to .* Timed out",
            "Connection reset by peer",
            "SSL_ERROR_SYSCALL",
            "The requested URL returned error: 503",
        ]
        .join("|"),
    )
    .unwrap()
}

fn missing_pathspec_re() -> Regex {
    Regex::new(r"pathspec .* did not match any file\(s\) known to git").unwrap()
}

pub fn make_error(er: RawSpawnError) -> GitError {
    let message = er.stderr.clone();

    if connection_error_re().is_match(&message) {
        GitError::Connection { stderr: message }
    } else if missing_pathspec_re().is_match(&message) {
        GitError::Pathspec { stderr: message }
    } else {
        GitError::Unknown { stderr: message }
    }
    // er.stdout and er.code are still dropped here — GitError's variants only
    // carry stderr, not the full raw error. If you want those too, the variants
    // need more fields (stdout: String, code: Option<i32>) — say so if yes.
}
