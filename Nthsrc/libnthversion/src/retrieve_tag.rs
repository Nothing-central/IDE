// retrieve_tag.rs
use libnthgit::errors::GitError;
use libnthgit::spawn::{spawn, SpawnOpts};

#[derive(Debug)]
#[allow(dead_code)]
pub enum RetrieveTagError {
    Git(GitError),
    InvalidTag(String),
}

pub async fn retrieve_tag(spawn_opts: &SpawnOpts) -> Result<String, RetrieveTagError> {
    let output = spawn(
        &["describe", "--tags", "--abbrev=0", "--match=*.*.*"],
        spawn_opts,
    )
    .await
    .map_err(RetrieveTagError::Git)?;

    let tag = output.stdout.trim().to_string();

    match coerce_version(&tag) {
        Some(ver) => Ok(ver),
        None => Err(RetrieveTagError::InvalidTag(tag)),
    }
}

fn coerce_version(tag: &str) -> Option<String> {
    // node-semver's coerce() scans for the first version-like substring and
    // extracts it, tolerating leading "v", missing patch, loose junk, etc.
    // The semver crate has no equivalent. What we do here:
    // 1. strip leading non-numeric chars (handles "v", "V", "release-" prefixes)
    // 2. take only the first word (handles trailing junk like "-alpha.1+build")
    // 3. pad missing minor/patch with ".0"
    // This covers the common cases. It does NOT match coerce() exactly on
    // pathological inputs — flagged, not silently assumed equivalent.
    let stripped = tag.trim_start_matches(|c: char| !c.is_ascii_digit());
    let first = stripped.split_whitespace().next().unwrap_or("");

    // pad to x.y.z
    let dots = first.chars().filter(|&c| c == '.').count();
    let padded = match dots {
        0 => format!("{}.0.0", first),
        1 => format!("{}.0", first),
        _ => first.to_string(),
    };

    semver::Version::parse(&padded).ok().map(|v| v.to_string())
}
