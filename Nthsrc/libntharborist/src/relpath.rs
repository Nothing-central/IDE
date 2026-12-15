//! Port of `@npmcli/arborist/lib/relpath.js`.

use std::path::{Component, Path};

/// Compute a relative path and normalize separators to `/`.
pub fn relpath(from: &Path, to: &Path) -> Option<String> {
    let from: Vec<_> = from.components().collect();
    let to: Vec<_> = to.components().collect();
    let common = from.iter().zip(&to).take_while(|(a, b)| a == b).count();

    if from
        .first()
        .is_some_and(|c| matches!(c, Component::Prefix(_)))
        != to
            .first()
            .is_some_and(|c| matches!(c, Component::Prefix(_)))
    {
        return None;
    }

    let mut parts = Vec::new();
    for component in &from[common..] {
        if !matches!(component, Component::CurDir) {
            parts.push("..");
        }
    }
    for component in &to[common..] {
        match component {
            Component::Normal(part) => parts.push(part.to_str()?),
            Component::CurDir => {}
            Component::ParentDir => parts.push(".."),
            Component::RootDir | Component::Prefix(_) => return None,
        }
    }
    Some(parts.join("/").replace('\\', "/"))
}
