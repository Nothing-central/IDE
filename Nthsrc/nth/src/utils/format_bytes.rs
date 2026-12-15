//! Port of `lib/utils/format-bytes.js`.
//!
//! Byte counts for tarball file listings. Only supports up to GB, because that
//! is far larger than anything the registry accepts.

/// JS stringifies numbers without a trailing `.0`; `format!("{}", f64)` prints
/// `500.5` for fractions but `500` for whole numbers only through the integer
/// path, so pick the shorter of the two deliberately.
fn js_number(n: f64) -> String {
    if n.fract() == 0.0 && n.abs() < 1e21 {
        format!("{}", n as i64)
    } else {
        format!("{n}")
    }
}

/// `formatBytes(bytes, space = true)`
///
/// JS numbers are doubles; the comparisons below are on the same numeric values
/// and the `toFixed(1)` rounding is reproduced with `format!("{:.1}")`.
///
/// FLAG: Rust's `{:.1}` and JS `toFixed(1)` can disagree on exact decimal ties
/// (Rust formats from the binary double with round-half-to-even; `toFixed`
/// rounds half away from zero on the exact decimal value). No caller feeds such
/// a tie in practice, but the edge is not byte-for-byte identical.
pub fn format_bytes(bytes: f64, space: bool) -> String {
    let spacer = if space { " " } else { "" };

    if bytes < 1000.0 {
        // B — JS stringifies the number, so 500.5 prints as "500.5"
        return format!("{}{}B", js_number(bytes), spacer);
    }

    if bytes < 999_950.0 {
        // kB
        return format!("{:.1}{}kB", bytes / 1000.0, spacer);
    }

    if bytes < 999_950_000.0 {
        // MB
        return format!("{:.1}{}MB", bytes / 1_000_000.0, spacer);
    }

    // GB
    format!("{:.1}{}GB", bytes / 1_000_000_000.0, spacer)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn boundaries_match_the_js_thresholds() {
        assert_eq!(format_bytes(999.0, true), "999 B");
        assert_eq!(format_bytes(1000.0, true), "1.0 kB");
        // At 999950 the `< 999950` kB check fails, so JS moves to MB.
        assert_eq!(format_bytes(999_949.0, true), "999.9 kB");
        assert_eq!(format_bytes(999_950.0, true), "1.0 MB");
        assert_eq!(format_bytes(999_949_999.0, true), "999.9 MB");
        assert_eq!(format_bytes(999_950_000.0, true), "1.0 GB");
        assert_eq!(format_bytes(1200.0, false), "1.2kB");
    }
}
