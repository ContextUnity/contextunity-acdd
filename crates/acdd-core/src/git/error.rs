//! Typed error returned by `acdd_core::git` subprocess and repository operations.

/// Typed error returned by `acdd_core::git` subprocess and repository operations.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GitError(pub String);

impl GitError {
    pub(super) fn msg(message: impl Into<String>) -> Self {
        Self(message.into())
    }
}

impl std::fmt::Display for GitError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for GitError {}

impl From<std::io::Error> for GitError {
    fn from(err: std::io::Error) -> Self {
        Self(err.to_string())
    }
}

impl From<std::str::Utf8Error> for GitError {
    fn from(err: std::str::Utf8Error) -> Self {
        Self(err.to_string())
    }
}

impl From<std::string::FromUtf8Error> for GitError {
    fn from(err: std::string::FromUtf8Error) -> Self {
        Self(err.to_string())
    }
}

impl From<crate::contracts::ids::IdError> for GitError {
    fn from(err: crate::contracts::ids::IdError) -> Self {
        Self(err.to_string())
    }
}

impl From<crate::errors::AcddError> for GitError {
    fn from(err: crate::errors::AcddError) -> Self {
        Self(err.to_string())
    }
}

impl From<GitError> for crate::errors::AcddError {
    fn from(err: GitError) -> Self {
        Self::new(crate::errors::ErrorCode::ExternalGitDrift, err.0)
    }
}

pub(super) type Result<T> = std::result::Result<T, GitError>;
