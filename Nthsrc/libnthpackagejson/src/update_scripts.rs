//! Port of `lib/update-scripts.js`.

use crate::PkgError;
use serde_json::{Map, Value};

/// `updateScripts({ content, originalContent })`
pub fn update_scripts(
    content: &Map<String, Value>,
    original_content: &Map<String, Value>,
) -> Result<Map<String, Value>, PkgError> {
    let Some(scripts) = content.get("scripts") else {
        return Ok(original_content.clone());
    };

    let Value::Object(scripts) = scripts else {
        return Err(PkgError::coded(
            "package.json scripts should be a key-value pair of strings.",
            "ESCRIPTSINVALID",
        ));
    };
    if scripts.values().any(|value| !value.is_string()) {
        return Err(PkgError::coded(
            "package.json scripts should be a key-value pair of strings.",
            "ESCRIPTSINVALID",
        ));
    }

    let mut result = original_content.clone();
    result.insert("scripts".to_string(), Value::Object(scripts.clone()));
    Ok(result)
}
