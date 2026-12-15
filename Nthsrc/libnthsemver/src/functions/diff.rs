use crate::classes::semver::SemVer;

pub fn diff(a: &str, b: &str) -> Option<String> {
    let a = SemVer::new(a, false).ok()?;
    let b = SemVer::new(b, false).ok()?;
    let order = a.compare(&b);
    if order == 0 {
        return None;
    }
    let (high, low) = if order > 0 { (&a, &b) } else { (&b, &a) };
    let high_pre = !high.prerelease.is_empty();
    let low_pre = !low.prerelease.is_empty();
    if low_pre && !high_pre {
        if low.patch == 0 && low.minor == 0 {
            return Some("major".into());
        }
        if low.compare_main(high) == 0 {
            return Some(
                if low.minor != 0 && low.patch == 0 {
                    "minor"
                } else {
                    "patch"
                }
                .into(),
            );
        }
    }
    let prefix = if high_pre { "pre" } else { "" };
    if a.major != b.major {
        Some(format!("{prefix}major"))
    } else if a.minor != b.minor {
        Some(format!("{prefix}minor"))
    } else if a.patch != b.patch {
        Some(format!("{prefix}patch"))
    } else {
        Some("prerelease".into())
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn identifies_release_diff() {
        assert_eq!(super::diff("1.0.0", "1.1.0").as_deref(), Some("minor"));
        assert_eq!(super::diff("1.0.0", "1.0.0+build"), None);
    }
}
