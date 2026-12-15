// errors.rs
const MAX_RETRY: u32 = 3;

#[derive(Debug)]
pub enum GitError {
    Connection { stderr: String },
    Pathspec { stderr: String },
    Unknown { stderr: String },
    NoGit, // the ENOGIT case, merged in here so spawn.rs has one error type to return,
           // not two separate ones fighting each other
}

impl GitError {
    pub fn should_retry(&self, attempt: u32) -> bool {
        match self {
            GitError::Connection { .. } => attempt < MAX_RETRY,
            GitError::Pathspec { .. } => false,
            GitError::Unknown { .. } => false,
            GitError::NoGit => false,
        }
    }

    pub fn stderr(&self) -> Option<&str> {
        match self {
            GitError::Connection { stderr }
            | GitError::Pathspec { stderr }
            | GitError::Unknown { stderr } => Some(stderr),
            GitError::NoGit => None,
        }
    }
}

impl std::fmt::Display for GitError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            GitError::Connection { .. } => write!(f, "A git connection error occurred"),
            GitError::Pathspec { .. } => write!(f, "The git reference could not be found"),
            GitError::Unknown { .. } => write!(f, "An unknown git error occurred"),
            GitError::NoGit => write!(f, "No git binary found in $PATH"),
        }
    }
}

impl std::error::Error for GitError {}
