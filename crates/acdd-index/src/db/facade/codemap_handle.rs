//! Leaf `IndexError` type isolated from higher-level query submodules (`analyze`, `lint`,
//! `symbols`, `traversal`) so `db/` maintains an acyclic module dependency graph.

use crate::db::reader::types::IndexRebuildRequired;
use crate::models::SourceSnapshotMismatch;
use std::fmt;

/// Typed diagnostic error for code-map database admission, query execution, and indexing.
#[derive(Debug)]
pub enum IndexError {
    /// The index database is missing, corrupt, or has an incompatible schema/workspace and must be rebuilt.
    RebuildRequired(String),
    /// A query was interrupted by its execution budget (`SQLITE_INTERRUPT`).
    OperationInterrupted(String),
    /// A query exceeded the 8 MiB row-budget cap (`SQLITE_TOOBIG` or row budget overflow).
    RowBudgetExceeded(String),
    /// Incremental delta indexing detected a source snapshot mismatch against the working tree.
    SourceSnapshotMismatch(String),
    /// Underlying storage, confinement, or query execution error.
    Storage(anyhow::Error),
}

impl IndexError {
    /// Classify an `anyhow::Error` from index admission, query execution, or pipeline runs.
    pub fn from_anyhow(err: anyhow::Error) -> Self {
        if let Some(rebuild) = err.downcast_ref::<IndexRebuildRequired>() {
            return Self::RebuildRequired(rebuild.0.to_owned());
        }
        if err.is::<SourceSnapshotMismatch>() {
            return Self::SourceSnapshotMismatch(err.to_string());
        }
        for cause in err.chain() {
            match cause.downcast_ref::<Self>() {
                Some(Self::OperationInterrupted(msg)) => {
                    return Self::OperationInterrupted(msg.clone());
                }
                Some(Self::RowBudgetExceeded(msg)) => return Self::RowBudgetExceeded(msg.clone()),
                _ => {}
            }
            if let Some(rusqlite::Error::SqliteFailure(sqlite_err, _)) =
                cause.downcast_ref::<rusqlite::Error>()
            {
                match sqlite_err.code {
                    rusqlite::ErrorCode::OperationInterrupted => {
                        return Self::OperationInterrupted(err.to_string());
                    }
                    rusqlite::ErrorCode::TooBig => {
                        return Self::RowBudgetExceeded(err.to_string());
                    }
                    _ => {}
                }
            }
        }
        Self::Storage(err)
    }

    /// Fail with the typed graph-deadline error unless `in_budget` holds.
    pub(crate) fn within_budget(in_budget: bool) -> anyhow::Result<()> {
        if in_budget {
            return Ok(());
        }
        Err(Self::OperationInterrupted("graph query exceeds two second budget".to_owned()).into())
    }

    /// Returns `true` when the error indicates the code-map index must be rebuilt.
    pub fn is_rebuild_required(&self) -> bool {
        matches!(self, Self::RebuildRequired(_))
    }

    /// Returns `true` when delta indexing detected a source snapshot mismatch.
    pub fn is_source_snapshot_mismatch(&self) -> bool {
        matches!(self, Self::SourceSnapshotMismatch(_))
    }

    /// Returns `true` when a query was interrupted by the execution budget.
    pub fn is_operation_interrupted(&self) -> bool {
        matches!(self, Self::OperationInterrupted(_))
    }
}

impl fmt::Display for IndexError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::RebuildRequired(msg)
            | Self::OperationInterrupted(msg)
            | Self::RowBudgetExceeded(msg)
            | Self::SourceSnapshotMismatch(msg) => f.write_str(msg),
            Self::Storage(err) => fmt::Display::fmt(err, f),
        }
    }
}

impl std::error::Error for IndexError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Storage(err) => Some(err.as_ref()),
            _ => None,
        }
    }
}
