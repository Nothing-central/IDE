use crate::classes::semver::{SemVer, SemverError};
use crate::internal::parse_options::Options;
use std::fmt;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Comparator {
    pub operator: String,
    pub semver: Option<SemVer>,
    pub value: String,
    pub loose: bool,
    pub options: Options,
}

impl Comparator {
    pub fn new(input: &str, options: impl Into<Options>) -> Result<Self, SemverError> {
        let options = options.into();
        let comp = crate::internal::constants::trim_ecmascript_whitespace(input)
            .split(|c| crate::internal::constants::is_ecmascript_whitespace(c))
            .filter(|s| !s.is_empty())
            .collect::<Vec<_>>()
            .join(" ");
        let (operator, version) = split_operator(&comp);
        if !matches!(operator, "" | ">" | ">=" | "<" | "<=" | "=") {
            return Err(SemverError(format!("Invalid comparator: {comp}")));
        }
        let operator = if operator == "=" { "" } else { operator };
        let semver = if version.is_empty() {
            if comp.is_empty() {
                None
            } else {
                return Err(SemverError(format!("Invalid comparator: {comp}")));
            }
        } else {
            Some(
                SemVer::new(version, options)
                    .map_err(|_| SemverError(format!("Invalid comparator: {comp}")))?,
            )
        };
        let value = match &semver {
            None => String::new(),
            Some(v) => format!("{operator}{}", v.version),
        };
        Ok(Self {
            operator: operator.to_owned(),
            semver,
            value,
            loose: options.loose,
            options,
        })
    }

    pub fn test(&self, version: &SemVer) -> bool {
        let Some(bound) = self.semver.as_ref() else {
            return true;
        };
        compare_operator(version.compare(bound), &self.operator)
    }

    pub fn intersects(&self, other: &Self, options: impl Into<Options>) -> bool {
        let options = options.into();
        let (Some(a), Some(b)) = (&self.semver, &other.semver) else {
            return true;
        };
        if options.include_prerelease && (self.value == "<0.0.0-0" || other.value == "<0.0.0-0") {
            return false;
        }
        if !options.include_prerelease
            && (self.value.starts_with("<0.0.0") || other.value.starts_with("<0.0.0"))
        {
            return false;
        }
        if self.operator.starts_with('>') && other.operator.starts_with('>')
            || self.operator.starts_with('<') && other.operator.starts_with('<')
        {
            return true;
        }
        if a.version == b.version && self.operator.contains('=') && other.operator.contains('=') {
            return true;
        }
        if a.compare(b) < 0 && self.operator.starts_with('>') && other.operator.starts_with('<') {
            return true;
        }
        if a.compare(b) > 0 && self.operator.starts_with('<') && other.operator.starts_with('>') {
            return true;
        }
        false
    }
}

impl fmt::Display for Comparator {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.value)
    }
}

pub fn split_operator(comp: &str) -> (&str, &str) {
    for op in [">=", "<=", ">", "<", "="] {
        if let Some(version) = comp.strip_prefix(op) {
            return (op, version.trim());
        }
    }
    ("", comp.trim())
}

pub fn compare_operator(order: i8, operator: &str) -> bool {
    match operator {
        "" | "=" => order == 0,
        ">" => order > 0,
        ">=" => order >= 0,
        "<" => order < 0,
        "<=" => order <= 0,
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn normalizes_and_tests_comparators() {
        let c = Comparator::new(">= 1.2.3", false).unwrap();
        assert_eq!(c.value, ">=1.2.3");
        assert!(c.test(&SemVer::new("1.2.4", false).unwrap()));
        assert!(!c.test(&SemVer::new("1.2.2", false).unwrap()));
        assert!(Comparator::new("*", false).is_err());
    }
}
