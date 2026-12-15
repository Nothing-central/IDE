pub fn compare_identifiers(a: &str, b: &str) -> i8 {
    let an = !a.is_empty() && a.bytes().all(|c| c.is_ascii_digit());
    let bn = !b.is_empty() && b.bytes().all(|c| c.is_ascii_digit());
    match (an, bn) {
        (true, true) => compare_numeric_strings(a, b),
        (true, false) => -1,
        (false, true) => 1,
        _ => match a.cmp(b) {
            Ordering::Less => -1,
            Ordering::Equal => 0,
            Ordering::Greater => 1,
        },
    }
}

fn compare_numeric_strings(a: &str, b: &str) -> i8 {
    let a = a.parse::<f64>().unwrap_or(f64::INFINITY);
    let b = b.parse::<f64>().unwrap_or(f64::INFINITY);
    if a == b {
        0
    } else if a < b {
        -1
    } else {
        1
    }
}

pub fn rcompare_identifiers(a: &str, b: &str) -> i8 {
    compare_identifiers(b, a)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn numeric_identifiers_sort_before_text() {
        assert_eq!(compare_identifiers("2", "10"), -1);
        assert_eq!(compare_identifiers("7", "alpha"), -1);
        assert_eq!(compare_identifiers("beta", "alpha"), 1);
        assert_eq!(
            compare_identifiers("9007199254740992", "9007199254740993"),
            0
        );
        assert_eq!(rcompare_identifiers("1", "2"), 1);
    }
}
use std::cmp::Ordering;
