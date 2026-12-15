//! Port of `lib/update-workspaces.js`.

use crate::PkgError;
use serde_json::{Map, Value};

/// `updateWorkspaces({ content, originalContent })`
pub fn update_workspaces(
    content: &Map<String, Value>,
    original_content: &Map<String, Value>,
) -> Result<Map<String, Value>, PkgError> {
    let Some(workspaces) = content.get("workspaces") else {
        return Ok(original_content.clone());
    };

    let Value::Array(workspaces) = workspaces else {
        return Err(PkgError::coded(
            "workspaces should be an array of strings.",
            "EWORKSPACESINVALID",
        ));
    };
    if workspaces.is_empty() || workspaces.iter().any(|w| !w.is_string()) {
        return Err(PkgError::coded(
            "workspaces should be an array of strings.",
            "EWORKSPACESINVALID",
        ));
    }

    let mut result = original_content.clone();
    result.insert("workspaces".to_string(), Value::Array(workspaces.clone()));
    Ok(result)
}
