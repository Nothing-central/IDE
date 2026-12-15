use crate::internal::constants::{
    is_ecmascript_whitespace, trim_ecmascript_whitespace, MAX_LENGTH, MAX_SAFE_INTEGER,
};
use crate::internal::identifiers::compare_identifiers;
use crate::internal::parse_options::Options;
use std::fmt;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Identifier {
    Number(u64),
    Text(String),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum IdentifierBase {
    Zero,
    One,
    Omit,
}

impl From<bool> for IdentifierBase {
    fn from(value: bool) -> Self {
        if value {
            Self::One
        } else {
            Self::Omit
        }
    }
}

impl IdentifierBase {
    pub fn from_cli_value(value: &str) -> Self {
        if value == "false" {
            Self::Omit
        } else if value.parse::<f64>().is_ok_and(|number| number != 0.0) {
            Self::One
        } else {
            Self::Zero
        }
    }
}

impl Identifier {
    pub fn as_string(&self) -> String {
        match self {
            Self::Number(n) => n.to_string(),
            Self::Text(s) => s.clone(),
        }
    }

    fn compare(&self, other: &Self) -> i8 {
        compare_identifiers(&self.as_string(), &other.as_string())
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SemVer {
    pub raw: String,
    pub version: String,
    pub major: u64,
    pub minor: u64,
    pub patch: u64,
    pub prerelease: Vec<Identifier>,
    pub build: Vec<String>,
    pub options: Options,
    pub loose: bool,
    pub include_prerelease: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SemverError(pub String);

impl fmt::Display for SemverError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for SemverError {}

impl fmt::Display for SemVer {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.version)
    }
}

impl SemVer {
    pub fn new(version: &str, options: impl Into<Options>) -> Result<Self, SemverError> {
        let options = options.into();
        // FLAG: source counts UTF-16 code units; this mirrors that limit, while Rust
        // string storage and indexing remain UTF-8 bytes/scalars.
        if version.encode_utf16().count() > MAX_LENGTH {
            return Err(SemverError(format!(
                "version is longer than {MAX_LENGTH} characters"
            )));
        }

        let input = trim_ecmascript_whitespace(version);
        let mut body = input;
        if options.loose {
            body = body
                .trim_start_matches(|c: char| c == 'v' || c == '=' || is_ecmascript_whitespace(c));
        } else if let Some(stripped) = body.strip_prefix('v') {
            body = stripped;
        }

        let (before_build, build_part) = match body.split_once('+') {
            Some((head, tail)) if !tail.contains('+') => (head, Some(tail)),
            Some(_) => return invalid_version(version),
            None => (body, None),
        };
        let mut build = Vec::new();
        if let Some(part) = build_part {
            if part.is_empty() || part.split('.').any(|s| !valid_identifier(s)) {
                return invalid_version(version);
            }
            build = part.split('.').map(str::to_owned).collect();
        }

        let (core_and_pre, mut pre_part) = match before_build.split_once('-') {
            Some((core, pre)) => (core, Some(pre.to_owned())),
            None => (before_build, None),
        };
        let mut components: Vec<String> = core_and_pre.split('.').map(str::to_owned).collect();
        if options.loose && pre_part.is_none() && components.len() == 3 {
            let third = components[2].clone();
            let digit_count = third.bytes().take_while(u8::is_ascii_digit).count();
            if digit_count > 0 && digit_count < third.len() {
                components[2] = third[..digit_count].to_owned();
                pre_part = Some(third[digit_count..].to_owned());
            }
        }
        if components.len() != 3
            || components
                .iter()
                .any(|s| s.is_empty() || !s.bytes().all(|b| b.is_ascii_digit()))
        {
            return invalid_version(version);
        }
        let mut nums = [0u64; 3];
        for (i, part) in components.iter().enumerate() {
            if !options.loose && part.len() > 1 && part.starts_with('0') {
                return invalid_version(version);
            }
            nums[i] = part.parse::<u64>().map_err(|_| {
                SemverError(format!(
                    "Invalid {} version",
                    ["major", "minor", "patch"][i]
                ))
            })?;
            if nums[i] > MAX_SAFE_INTEGER {
                return Err(SemverError(format!(
                    "Invalid {} version",
                    ["major", "minor", "patch"][i]
                )));
            }
        }

        let mut prerelease = Vec::new();
        if let Some(pre) = pre_part {
            if pre.is_empty() {
                return invalid_version(version);
            }
            prerelease = parse_identifiers(&pre, options.loose, true)
                .ok_or_else(|| SemverError(format!("Invalid Version: {version}")))?;
        }

        let mut parsed = Self {
            raw: version.to_owned(),
            version: String::new(),
            major: nums[0],
            minor: nums[1],
            patch: nums[2],
            prerelease,
            build,
            options,
            loose: options.loose,
            include_prerelease: options.include_prerelease,
        };
        parsed.format();
        Ok(parsed)
    }

    pub fn format(&mut self) -> String {
        let mut value = format!("{}.{}.{}", self.major, self.minor, self.patch);
        if !self.prerelease.is_empty() {
            value.push('-');
            value.push_str(
                &self
                    .prerelease
                    .iter()
                    .map(Identifier::as_string)
                    .collect::<Vec<_>>()
                    .join("."),
            );
        }
        self.version = value.clone();
        value
    }

    pub fn compare(&self, other: &Self) -> i8 {
        self.compare_main(other)
            .then_nonzero(|| self.compare_pre(other))
    }

    pub fn compare_main(&self, other: &Self) -> i8 {
        match (self.major, self.minor, self.patch).cmp(&(other.major, other.minor, other.patch)) {
            std::cmp::Ordering::Less => -1,
            std::cmp::Ordering::Equal => 0,
            std::cmp::Ordering::Greater => 1,
        }
    }

    pub fn compare_pre(&self, other: &Self) -> i8 {
        match (self.prerelease.is_empty(), other.prerelease.is_empty()) {
            (true, true) => return 0,
            (true, false) => return 1,
            (false, true) => return -1,
            _ => {}
        }
        for (a, b) in self.prerelease.iter().zip(&other.prerelease) {
            let cmp = a.compare(b);
            if cmp != 0 {
                return cmp;
            }
        }
        match self.prerelease.len().cmp(&other.prerelease.len()) {
            std::cmp::Ordering::Less => -1,
            std::cmp::Ordering::Equal => 0,
            std::cmp::Ordering::Greater => 1,
        }
    }

    pub fn compare_build(&self, other: &Self) -> i8 {
        for (a, b) in self.build.iter().zip(&other.build) {
            let cmp = compare_identifiers(a, b);
            if cmp != 0 {
                return cmp;
            }
        }
        match self.build.len().cmp(&other.build.len()) {
            std::cmp::Ordering::Less => -1,
            std::cmp::Ordering::Equal => 0,
            std::cmp::Ordering::Greater => 1,
        }
    }

    pub fn inc(
        &mut self,
        release: &str,
        identifier: Option<&str>,
        identifier_base: Option<IdentifierBase>,
    ) -> Result<&str, SemverError> {
        if release.starts_with("pre") {
            if identifier.is_none_or(str::is_empty) && identifier_base == Some(IdentifierBase::Omit)
            {
                return Err(SemverError(
                    "invalid increment argument: identifier is empty".into(),
                ));
            }
            if let Some(id) = identifier {
                let candidate = format!("0.0.0-{id}");
                let parsed = Self::new(&candidate, self.options)?;
                if parsed
                    .prerelease
                    .iter()
                    .map(Identifier::as_string)
                    .collect::<Vec<_>>()
                    .join(".")
                    != id
                {
                    return Err(SemverError(format!("invalid identifier: {id}")));
                }
            }
        }

        match release {
            "premajor" => {
                self.prerelease.clear();
                self.patch = 0;
                self.minor = 0;
                self.major += 1;
                self.inc("pre", identifier, identifier_base)?;
            }
            "preminor" => {
                self.prerelease.clear();
                self.patch = 0;
                self.minor += 1;
                self.inc("pre", identifier, identifier_base)?;
            }
            "prepatch" => {
                self.prerelease.clear();
                self.inc("patch", identifier, identifier_base)?;
                self.inc("pre", identifier, identifier_base)?;
            }
            "prerelease" => {
                if self.prerelease.is_empty() {
                    self.inc("patch", identifier, identifier_base)?;
                }
                self.inc("pre", identifier, identifier_base)?;
            }
            "release" => {
                if self.prerelease.is_empty() {
                    return Err(SemverError(format!(
                        "version {} is not a prerelease",
                        self.raw
                    )));
                }
                self.prerelease.clear();
            }
            "major" => {
                if self.minor != 0 || self.patch != 0 || self.prerelease.is_empty() {
                    self.major += 1;
                }
                self.minor = 0;
                self.patch = 0;
                self.prerelease.clear();
            }
            "minor" => {
                if self.patch != 0 || self.prerelease.is_empty() {
                    self.minor += 1;
                }
                self.patch = 0;
                self.prerelease.clear();
            }
            "patch" => {
                if self.prerelease.is_empty() {
                    self.patch += 1;
                }
                self.prerelease.clear();
            }
            "pre" => {
                let base = if identifier_base == Some(IdentifierBase::One) {
                    1
                } else {
                    0
                };
                if self.prerelease.is_empty() {
                    self.prerelease.push(Identifier::Number(base));
                } else {
                    let mut incremented = false;
                    for id in self.prerelease.iter_mut().rev() {
                        if let Identifier::Number(n) = id {
                            *n += 1;
                            incremented = true;
                            break;
                        }
                    }
                    if !incremented {
                        let current = self
                            .prerelease
                            .iter()
                            .map(Identifier::as_string)
                            .collect::<Vec<_>>()
                            .join(".");
                        if identifier == Some(current.as_str())
                            && identifier_base == Some(IdentifierBase::Omit)
                        {
                            return Err(SemverError(
                                "invalid increment argument: identifier already exists".into(),
                            ));
                        }
                        self.prerelease.push(Identifier::Number(base));
                    }
                }
                if let Some(id) = identifier.filter(|s| !s.is_empty()) {
                    let base_ids = if identifier_base == Some(IdentifierBase::Omit) {
                        vec![id.to_owned()]
                    } else {
                        vec![id.to_owned(), base.to_string()]
                    };
                    let current = self
                        .prerelease
                        .iter()
                        .map(Identifier::as_string)
                        .collect::<Vec<_>>();
                    let prefix: Vec<_> = id.split('.').collect();
                    let matches_prefix = prefix.len() <= current.len()
                        && prefix
                            .iter()
                            .zip(&current)
                            .all(|(a, b)| compare_identifiers(a, b) == 0);
                    let index_has_numeric = current
                        .get(prefix.len())
                        .is_some_and(|s| s.bytes().all(|b| b.is_ascii_digit()));
                    if !matches_prefix || !index_has_numeric {
                        self.prerelease = base_ids
                            .iter()
                            .map(|s| {
                                s.parse::<u64>()
                                    .map(Identifier::Number)
                                    .unwrap_or_else(|_| Identifier::Text(s.clone()))
                            })
                            .collect();
                    }
                }
            }
            _ => {
                return Err(SemverError(format!(
                    "invalid increment argument: {release}"
                )))
            }
        }
        self.raw = self.format();
        if !self.build.is_empty() {
            self.raw.push('+');
            self.raw.push_str(&self.build.join("."));
        }
        Ok(&self.version)
    }
}

trait ThenNonzero {
    fn then_nonzero(self, next: impl FnOnce() -> i8) -> i8;
}
impl ThenNonzero for i8 {
    fn then_nonzero(self, next: impl FnOnce() -> i8) -> i8 {
        if self == 0 {
            next()
        } else {
            self
        }
    }
}

fn invalid_version<T>(version: &str) -> Result<T, SemverError> {
    Err(SemverError(format!("Invalid Version: {version}")))
}

fn valid_identifier(value: &str) -> bool {
    !value.is_empty()
        && value
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-')
}

fn parse_identifiers(value: &str, loose: bool, prerelease: bool) -> Option<Vec<Identifier>> {
    let mut result = Vec::new();
    for id in value.split('.') {
        if !valid_identifier(id) {
            return None;
        }
        let numeric = id.bytes().all(|b| b.is_ascii_digit());
        if prerelease && numeric && !loose && id.len() > 1 && id.starts_with('0') {
            return None;
        }
        if numeric {
            if let Ok(n) = id.parse::<u64>() {
                if n < MAX_SAFE_INTEGER {
                    result.push(Identifier::Number(n));
                    continue;
                }
            }
        }
        result.push(Identifier::Text(id.to_owned()));
    }
    Some(result)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn parses_and_formats_versions() {
        let v = SemVer::new("v1.2.3-beta.2+build.4", false).unwrap();
        assert_eq!(v.version, "1.2.3-beta.2");
        assert_eq!(v.build, ["build", "4"]);
        assert_eq!(
            SemVer::new("01.2.3", false).unwrap_err().to_string(),
            "Invalid Version: 01.2.3"
        );
        assert_eq!(SemVer::new("01.2.3", true).unwrap().version, "1.2.3");
        assert_eq!(
            SemVer::new("1.2.3alpha", true).unwrap().version,
            "1.2.3-alpha"
        );
    }
    #[test]
    fn ordering_ignores_build_and_orders_prereleases() {
        let a = SemVer::new("1.0.0-alpha.2", false).unwrap();
        let b = SemVer::new("1.0.0-alpha.10", false).unwrap();
        assert_eq!(a.compare(&b), -1);
        assert_eq!(
            SemVer::new("1.0.0+one", false)
                .unwrap()
                .compare(&SemVer::new("1.0.0+two", false).unwrap()),
            0
        );
    }
    #[test]
    fn increments_releases_and_prereleases() {
        let mut v = SemVer::new("1.2.3", false).unwrap();
        assert_eq!(
            v.inc("prerelease", Some("beta"), Some(IdentifierBase::Omit))
                .unwrap(),
            "1.2.4-beta"
        );
    }

    #[test]
    fn identifier_base_distinguishes_zero_one_and_omitted_suffix() {
        assert_eq!(IdentifierBase::from_cli_value("0"), IdentifierBase::Zero);
        assert_eq!(IdentifierBase::from_cli_value("1"), IdentifierBase::One);
        assert_eq!(
            IdentifierBase::from_cli_value("false"),
            IdentifierBase::Omit
        );
    }
}
