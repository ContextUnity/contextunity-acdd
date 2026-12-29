//! Typed error enum for `acdd-cas` with canonical `AcddError` conversions.

use acdd_core::errors::{AcddError, ErrorCode};
use std::{fmt, io, path::PathBuf};

/// Closed error domain for the Content-Addressed Vault.
#[derive(Debug)]
pub enum CasError {
    InvalidDigest(String),
    InvalidInput(String),
    SymlinkRejected(PathBuf),
    SizeLimitExceeded { actual: u64, max: u64 },
    DepthLimitExceeded { max: usize },
    NotFound(PathBuf),
    Io { context: String, source: io::Error },
}

impl CasError {
    /// Wraps an `std::io::Error` with contextual path or operation text.
    pub fn io(context: impl Into<String>, source: io::Error) -> Self {
        Self::Io {
            context: context.into(),
            source,
        }
    }

    fn metadata(&self) -> (ErrorCode, &'static str, &'static str) {
        use ErrorCode as C;
        match self {
            Self::InvalidDigest(_) => (C::WorkflowSchemaInvalid, "CAS_INVALID_DIGEST", "use hex"),
            Self::InvalidInput(_) => (C::WorkflowSchemaInvalid, "CAS_INVALID_INPUT", "bad input"),
            Self::SymlinkRejected(_) => (C::OutOfScopeChanges, "CAS_SYMLINK_REJECTED", "symlink"),
            Self::SizeLimitExceeded { .. } => (
                C::GuidanceBudgetExceeded,
                "CAS_SIZE_LIMIT_EXCEEDED",
                "chunk",
            ),
            Self::DepthLimitExceeded { .. } => (
                C::WorkflowSchemaInvalid,
                "CAS_DEPTH_LIMIT_EXCEEDED",
                "depth",
            ),
            Self::NotFound(_) => (C::GateVerificationFailed, "CAS_NOT_FOUND", "missing path"),
            Self::Io { .. } => (C::GateVerificationFailed, "CAS_IO_ERROR", "io error"),
        }
    }
}

impl fmt::Display for CasError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidDigest(m) => write!(f, "invalid CAS digest: {m}"),
            Self::InvalidInput(m) => write!(f, "invalid CAS input: {m}"),
            Self::SymlinkRejected(p) => write!(f, "symlink rejected: {}", p.display()),
            Self::SizeLimitExceeded { actual, max } => {
                write!(f, "CAS read size {actual} exceeds limit {max}")
            }
            Self::DepthLimitExceeded { max } => write!(f, "CAS tree depth exceeds maximum {max}"),
            Self::NotFound(p) => write!(f, "CAS path not found: {}", p.display()),
            Self::Io { context, source } => write!(f, "{context}: {source}"),
        }
    }
}

impl std::error::Error for CasError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Io { source, .. } => Some(source),
            _ => None,
        }
    }
}

impl From<CasError> for AcddError {
    fn from(err: CasError) -> Self {
        let (code, diag, hint) = err.metadata();
        AcddError::new(code, err.to_string())
            .with_diag_code(diag)
            .with_hint(hint)
    }
}
