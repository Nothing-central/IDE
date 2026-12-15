//! Port of `lib/utils/validate-uuid.js`.

/// `UUID_REGEX` is exposed as a predicate rather than a regex object because
/// Rust has no JS-style regex literals shared as module state. The pattern is
/// exactly `/^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$/i`.
pub fn is_uuid(value: &str) -> bool {
    let bytes = value.as_bytes();
    if bytes.len() != 36 {
        return false;
    }
    for (i, b) in bytes.iter().enumerate() {
        match i {
            8 | 13 | 18 | 23 => {
                if *b != b'-' {
                    return false;
                }
            }
            _ => {
                if !b.is_ascii_hexdigit() {
                    return false;
                }
            }
        }
    }
    true
}

/// `validateUUID(value, fieldName)` — throws `` `${fieldName} must be a valid UUID` ``.
pub fn validate_uuid(value: &str, field_name: &str) -> Result<(), String> {
    if !is_uuid(value) {
        return Err(format!("{field_name} must be a valid UUID"));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_and_rejects() {
        assert!(is_uuid("123e4567-e89b-12d3-a456-426614174000"));
        assert!(is_uuid("123E4567-E89B-12D3-A456-426614174000"));
        assert!(!is_uuid("123e4567-e89b-12d3-a456-42661417400"));
        assert!(!is_uuid("123e4567-e89b-12d3-a456-42661417400z"));
        assert_eq!(
            validate_uuid("nope", "staged id"),
            Err("staged id must be a valid UUID".to_string())
        );
    }
}
