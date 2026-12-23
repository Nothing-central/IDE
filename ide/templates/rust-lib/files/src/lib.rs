//! {{description}}

/// Clamp a value to the inclusive range `[min, max]`.
///
/// # Panics
///
/// Panics when `min > max`.
pub fn clamp(value: i64, min: i64, max: i64) -> i64 {
    assert!(min <= max, "min must be <= max");
    value.max(min).min(max)
}

/// Turn text into a URL-friendly slug.
pub fn slugify(text: &str) -> String {
    let mut out = String::new();
    let mut pending_dash = false;
    for ch in text.trim().chars() {
        if ch.is_ascii_alphanumeric() {
            if pending_dash && !out.is_empty() {
                out.push('-');
            }
            pending_dash = false;
            out.push(ch.to_ascii_lowercase());
        } else {
            pending_dash = true;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clamps_values() {
        assert_eq!(clamp(5, 0, 10), 5);
        assert_eq!(clamp(-3, 0, 10), 0);
        assert_eq!(clamp(42, 0, 10), 10);
    }

    #[test]
    fn slugifies_text() {
        assert_eq!(slugify("  Hello, World!  "), "hello-world");
    }
}
