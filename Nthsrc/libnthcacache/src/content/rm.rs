//! Port of `lib/content/rm.js`.

use super::path::content_path;
use super::read::has_content;
use crate::error::Error;
use std::path::Path;

/// `rm(cache, integrity)` — returns whether content was removed.
pub fn rm(cache: &Path, integrity: &str) -> Result<bool, Error> {
    let content = has_content(cache, Some(integrity))?;
    if let Some(content) = content {
        if !content.sri.is_empty() {
            let path = content_path(cache, &content.sri);
            match std::fs::remove_dir_all(&path) {
                Ok(()) => return Ok(true),
                Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
                #[allow(unused_variables)]
                Err(err) => {
                    // `fs.rm(..., { force: true })` also removes a file.
                    match std::fs::remove_file(&path) {
                        Ok(()) => return Ok(true),
                        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                        Err(e) => return Err(e.into()),
                    }
                }
            }
            return Ok(true);
        }
    }
    Ok(false)
}
