//! Port of `@npmcli/arborist/lib/dep-valid.js`.
//!
//! FLAG: git matching is simplified and this implementation does not consult
//! lockfile metadata for movable git branches or legacy tarball requests.

use crate::node::NodeData;
use libnthnpkgarg::{resolve as npa_resolve, SpecType};
use libnthsemver::{satisfies, Options};

fn loose_semver() -> Options {
    Options {
        loose: true,
        include_prerelease: false,
        rtl: false,
    }
}

/// Returns true if `child` satisfies `requested` (and optional `accept` range)
/// from `requester`.
pub fn dep_valid(
    child: &NodeData,
    requested: &str,
    accept: Option<&str>,
    requester: &NodeData,
) -> bool {
    if child.removed {
        return false;
    }

    dep_valid_single(child, requested, requester)
        || accept.is_some_and(|range| dep_valid_single(child, range, requester))
}

fn real_path(path: &str, requester: &NodeData) -> Option<std::path::PathBuf> {
    let path = path.strip_prefix("file:").unwrap_or(path);
    let path = std::path::Path::new(path);
    let absolute = if path.is_absolute() {
        path.to_path_buf()
    } else {
        requester.path.join(path)
    };
    std::fs::canonicalize(absolute).ok()
}

fn dep_valid_single(child: &NodeData, requested: &str, requester: &NodeData) -> bool {
    if requested.is_empty() || requested == "*" {
        return true;
    }

    let Ok(parsed) = npa_resolve(
        Some(&child.name),
        Some(requested),
        Some(&requester.path),
        None,
    ) else {
        return false;
    };

    let spec = match parsed.type_ {
        Some(SpecType::Alias) => match parsed.sub_spec {
            Some(sub) => {
                if sub.name.as_deref() != Some(child.pkg_name.as_str()) {
                    return false;
                }
                *sub
            }
            None => return false,
        },
        _ => parsed,
    };

    match spec.type_ {
        Some(SpecType::Version) | Some(SpecType::Range) => {
            let Some(ver) = child.version() else {
                return false;
            };
            let range = spec.fetch_spec.as_deref().unwrap_or(requested);
            satisfies(ver, range, loose_semver())
        }
        Some(SpecType::Tag) => child.resolved.as_deref().is_some_and(|resolved| {
            npa_resolve(
                Some(&child.name),
                Some(resolved),
                Some(&requester.path),
                None,
            )
            .is_ok_and(|resolution| resolution.type_ == Some(SpecType::Remote))
        }),
        Some(SpecType::Directory) => {
            if let Some(fetch_spec) = &spec.fetch_spec {
                let target = std::path::Path::new(fetch_spec);
                // npa resolves the path lexically; compare real paths so a
                // symlinked parent directory still matches.
                let real = std::fs::canonicalize(target).unwrap_or_else(|_| target.to_path_buf());
                child.is_link && (child.realpath == target || child.realpath == real)
            } else {
                false
            }
        }
        Some(SpecType::File) | Some(SpecType::Remote) => {
            if child.is_link {
                return false;
            }
            if let (Some(resolved), Some(fetch_spec)) = (&child.resolved, &spec.fetch_spec) {
                if resolved == fetch_spec || resolved.trim_start_matches("file:") == fetch_spec {
                    return true;
                }
                // `resolved` is stored relative to the project, the fetch spec
                // is absolute: compare real paths for local tarballs.
                match (real_path(resolved, requester), real_path(fetch_spec, requester)) {
                    (Some(a), Some(b)) => a == b,
                    _ => false,
                }
            } else {
                false
            }
        }
        Some(SpecType::Git) => {
            // Git specs match if resolved URL starts with the same repo base.
            if let (Some(resolved), Some(fetch_spec)) = (&child.resolved, &spec.fetch_spec) {
                resolved.contains(fetch_spec)
            } else {
                false
            }
        }
        Some(SpecType::Alias) | None => false,
    }
}
