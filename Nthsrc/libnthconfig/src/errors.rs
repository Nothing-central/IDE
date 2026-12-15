//! Port of `lib/errors.js`.
//!
//! The JS message ends with a stray backtick inside the template literal
//! (`...your configuration.\``); it is reproduced verbatim so the message is
//! byte-identical.

/// `problem.action`
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AuthAction {
    Delete,
    Rename,
}

/// One entry of `ErrInvalidAuth#problems`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AuthProblem {
    pub action: AuthAction,
    pub key: String,
    /// `action === 'rename'` only.
    pub from: Option<String>,
    pub to: Option<String>,
    pub where_: String,
}

impl AuthProblem {
    pub fn delete(key: impl Into<String>, where_: impl Into<String>) -> Self {
        AuthProblem {
            action: AuthAction::Delete,
            key: key.into(),
            from: None,
            to: None,
            where_: where_.into(),
        }
    }

    pub fn rename(
        from: impl Into<String>,
        to: impl Into<String>,
        where_: impl Into<String>,
    ) -> Self {
        let from = from.into();
        AuthProblem {
            action: AuthAction::Rename,
            key: from.clone(),
            from: Some(from),
            to: Some(to.into()),
            where_: where_.into(),
        }
    }
}

/// `ErrInvalidAuth`
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ErrInvalidAuth {
    pub message: String,
    pub problems: Vec<AuthProblem>,
}

impl ErrInvalidAuth {
    /// `code = 'ERR_INVALID_AUTH'`
    pub const CODE: &'static str = "ERR_INVALID_AUTH";

    pub fn new(problems: Vec<AuthProblem>) -> Self {
        let mut message = String::from("Invalid auth configuration found: ");
        let parts: Vec<String> = problems
            .iter()
            .map(|problem| match problem.action {
                AuthAction::Delete => format!(
                    "`{}` is not allowed in {} config",
                    problem.key, problem.where_
                ),
                AuthAction::Rename => format!(
                    "`{}` must be renamed to `{}` in {} config",
                    problem.from.as_deref().unwrap_or(&problem.key),
                    problem.to.as_deref().unwrap_or(""),
                    problem.where_
                ),
            })
            .collect();
        message.push_str(&parts.join(", "));
        message.push_str("\nPlease run `npm config fix` to repair your configuration.`");
        ErrInvalidAuth { message, problems }
    }
}

impl std::fmt::Display for ErrInvalidAuth {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for ErrInvalidAuth {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn message_matches_js() {
        let err = ErrInvalidAuth::new(vec![
            AuthProblem::delete("_authtoken", "user"),
            AuthProblem::rename("_auth", "//registry.npmjs.org/:_auth", "global"),
        ]);
        assert_eq!(
            err.message,
            "Invalid auth configuration found: `_authtoken` is not allowed in user config, \
             `_auth` must be renamed to `//registry.npmjs.org/:_auth` in global config\n\
             Please run `npm config fix` to repair your configuration.`"
        );
    }
}
