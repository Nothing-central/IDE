// find.rs
use crate::is::{self, IsOpts};
use std::path::{Path, PathBuf};

pub struct FindOpts {
    pub cwd: Option<PathBuf>,
    pub root: Option<PathBuf>,
}

pub async fn find(opts: FindOpts) -> Option<PathBuf> {
    let mut cwd = opts.cwd.unwrap_or_else(|| std::env::current_dir().unwrap());
    let root = opts.root;

    loop {
        if is::is(IsOpts { cwd: cwd.clone() }).await {
            return Some(cwd);
        }

        let next = match cwd.parent() {
            Some(p) => p.to_path_buf(),
            None => cwd.clone(), // filesystem root has no parent — matches JS's
                                 // dirname(root) === root behavior
        };

        let hit_root = root.as_ref().map_or(false, |r| &cwd == r);
        let no_progress = cwd == next;

        if hit_root || no_progress {
            return None;
        }

        cwd = next;
    }
}
