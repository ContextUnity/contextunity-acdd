//! Leaf `IndexError` type isolated from higher-level query submodules (`analyze`, `lint`,
//! `symbols`, `traversal`) so `db/` maintains an acyclic module dependency graph.

use crate::db::reader::types::IndexRebuildRequired;
use crate::models::SourceSnapshotMismatch;
use acdd_core::contracts::limits::{format_budget_duration, QueryBudgetClass};
use std::fmt;
use std::time::Duration;

/// Structured metadata for a query interrupted by a SQLite execution budget.
#[derive(Debug, Clone)]
pub struct QueryInterrupt {
    pub message: String,
    pub duration: Option<Duration>,
    pub class: Option<QueryBudgetClass>,
}

impl QueryInterrupt {
    /// Creates an interrupt record with optional active budget duration and class.
    pub fn with_budget(
        message: String,
        duration: Option<Duration>,
        class: Option<QueryBudgetClass>,
    ) -> Self {
        Self {
            message,
            duration,
            class,
        }
    }
}

impl From<String> for QueryInterrupt {
    fn from(message: String) -> Self {
        Self::with_budget(message, None, None)
    }
}

impl From<&str> for QueryInterrupt {
    fn from(message: &str) -> Self {
        Self::from(message.to_owned())
    }
}

impl fmt::Display for QueryInterrupt {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

/// Typed diagnostic error for code-map database admission, query execution, and indexing.
#[derive(Debug)]
pub enum IndexError {
    /// The index database is missing, corrupt, or has an incompatible schema/workspace and must be rebuilt.
    RebuildRequired(String),
    /// A query was interrupted by its execution budget (`SQLITE_INTERRUPT`).
    OperationInterrupted(QueryInterrupt),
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
                Some(Self::OperationInterrupted(intr)) => {
                    return Self::OperationInterrupted(intr.clone());
                }
                Some(Self::RowBudgetExceeded(msg)) => return Self::RowBudgetExceeded(msg.clone()),
                _ => {}
            }
            if let Some(rusqlite::Error::SqliteFailure(sqlite_err, _)) =
                cause.downcast_ref::<rusqlite::Error>()
            {
                match sqlite_err.code {
                    rusqlite::ErrorCode::OperationInterrupted => {
                        let (duration, class, msg) =
                            match crate::db::paging::take_last_expired_budget() {
                                Some((dur, cls)) => {
                                    let formatted = format_budget_duration(dur);
                                    (
                                        Some(dur),
                                        cls,
                                        format!("graph query exceeded {formatted} SQLite budget"),
                                    )
                                }
                                None => (None, None, err.to_string()),
                            };
                        return Self::OperationInterrupted(QueryInterrupt::with_budget(
                            msg, duration, class,
                        ));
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

    /// Fail with the typed active-budget deadline error unless `in_budget` holds.
    pub(crate) fn within_budget_for(
        in_budget: bool,
        duration: Duration,
        class: Option<QueryBudgetClass>,
    ) -> anyhow::Result<()> {
        if in_budget {
            return Ok(());
        }
        let formatted = format_budget_duration(duration);
        Err(Self::OperationInterrupted(QueryInterrupt::with_budget(
            format!("graph query exceeds {formatted} budget"),
            Some(duration),
            class,
        ))
        .into())
    }

    /// Temporary 1-arg shim for unmigrated Wave 1 callers; assumes `Interactive` (2s).
    pub(crate) fn within_budget(in_budget: bool) -> anyhow::Result<()> {
        let class = QueryBudgetClass::Interactive;
        Self::within_budget_for(in_budget, class.duration(), Some(class))
    }

    /// Returns `true` when the error indicates the code-map index must be rebuilt.
    pub fn is_rebuild_required(&self) -> bool {
        matches!(self, Self::RebuildRequired(_))
    }

    /// Returns `true` when delta indexing detected a source snapshot mismatch.
    pub fn is_source_snapshot_mismatch(&self) -> bool {
        matches!(self, Self::SourceSnapshotMismatch(_))
    }

    /// Returns the typed interrupt metadata when a query was interrupted by the execution budget.
    pub fn operation_interrupt(&self) -> Option<&QueryInterrupt> {
        match self {
            Self::OperationInterrupted(intr) => Some(intr),
            _ => None,
        }
    }
}

impl fmt::Display for IndexError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::RebuildRequired(msg)
            | Self::RowBudgetExceeded(msg)
            | Self::SourceSnapshotMismatch(msg) => f.write_str(msg),
            Self::OperationInterrupted(intr) => fmt::Display::fmt(intr, f),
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
