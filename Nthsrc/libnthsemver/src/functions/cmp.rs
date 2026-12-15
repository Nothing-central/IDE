use crate::classes::semver::{SemVer, SemverError};
use crate::internal::parse_options::Options;

pub fn cmp(
    a: &str,
    operator: &str,
    b: &str,
    options: impl Into<Options>,
) -> Result<bool, SemverError> {
    let options = options.into();
    if operator == "===" {
        return Ok(a == b);
    }
    if operator == "!==" {
        return Ok(a != b);
    }
    let order = SemVer::new(a, options)?.compare(&SemVer::new(b, options)?);
    match operator {
        "" | "=" | "==" => Ok(order == 0),
        "!=" => Ok(order != 0),
        ">" => Ok(order > 0),
        ">=" => Ok(order >= 0),
        "<" => Ok(order < 0),
        "<=" => Ok(order <= 0),
        _ => Err(SemverError(format!("Invalid operator: {operator}"))),
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn supports_semver_and_string_operators() {
        assert!(super::cmp("1.0.0", "===", "1.0.0", false).unwrap());
        assert!(super::cmp("1.0.0", ">=", "1.0.0", false).unwrap());
        assert_eq!(
            super::cmp("1.0.0", "??", "1.0.0", false)
                .unwrap_err()
                .to_string(),
            "Invalid operator: ??"
        );
    }
}
