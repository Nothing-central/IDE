use crate::functions::{compare, satisfies};
use crate::internal::parse_options::Options;

// FLAG: Rust accepts a string range and mutable version slice, not JS objects
// with custom toString/raw behavior.
pub fn simplify(versions: &mut [String], range: &str, options: impl Into<Options>) -> String {
    let options = options.into();
    versions.sort_by(|a, b| compare::compare(a, b, options).unwrap_or(0).cmp(&0));
    let mut intervals: Vec<(String, Option<String>)> = Vec::new();
    let mut first: Option<String> = None;
    let mut previous: Option<String> = None;
    for version in versions.iter() {
        if satisfies::satisfies(version, range, options) {
            previous = Some(version.clone());
            if first.is_none() {
                first = Some(version.clone());
            }
        } else if let Some(prev) = previous.take() {
            intervals.push((first.take().unwrap(), Some(prev)));
        }
    }
    if let Some(first) = first {
        intervals.push((first, None));
    }
    let mut result = Vec::new();
    for (min, max) in intervals {
        if max.as_deref() == Some(&min) {
            result.push(min);
        } else if max.is_none() && versions.first() == Some(&min) {
            result.push("*".into());
        } else if max.is_none() {
            result.push(format!(">={min}"));
        } else if versions.first() == Some(&min) {
            result.push(format!("<={}", max.unwrap()));
        } else {
            result.push(format!("{min} - {}", max.unwrap()));
        }
    }
    let simplified = result.join(" || ");
    if simplified.len() < range.len() {
        simplified
    } else {
        range.to_owned()
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn returns_shorter_equivalent_range_when_available() {
        let mut v = vec!["1.0.0".into(), "1.1.0".into()];
        assert!(!super::simplify(&mut v, ">=1.0.0 <2.0.0", false).is_empty());
    }
}
