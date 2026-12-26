//! SQLite index database storage, schema management, and query helpers.

pub mod analyze;
pub mod ast_search;
pub mod cache;
pub mod commitments;
pub mod facade;
#[cfg(feature = "lint")]
pub mod lint;
pub mod paging;
pub mod reader;
#[cfg(feature = "lint")]
pub use facade::codemap::evaluate_edit_pulse;
pub use facade::codemap::{CodeMapReader, LockedCodeMapSession};
pub use facade::codemap_handle::IndexError;
pub mod schema;
pub mod source;
pub use source::LiveSourceOverlay;
pub mod symbols;
pub mod test_scope;
pub mod traversal;
pub mod writer;

impl rusqlite::types::FromSql for crate::models::SymbolNodeId {
    fn column_result(value: rusqlite::types::ValueRef<'_>) -> rusqlite::types::FromSqlResult<Self> {
        String::column_result(value).map(Self)
    }
}

impl rusqlite::types::ToSql for crate::models::SymbolNodeId {
    fn to_sql(&self) -> rusqlite::Result<rusqlite::types::ToSqlOutput<'_>> {
        Ok(rusqlite::types::ToSqlOutput::Borrowed(
            rusqlite::types::ValueRef::Text(self.0.as_bytes()),
        ))
    }
}

/// Returns `true` when `err` or any error in its cause chain is a SQLite / index interrupt.
pub(crate) fn is_interrupted_err(err: &anyhow::Error) -> bool {
    err.chain().any(|cause| {
        matches!(
            cause.downcast_ref::<IndexError>(),
            Some(IndexError::OperationInterrupted(_))
        ) || matches!(
            cause.downcast_ref::<rusqlite::Error>(),
            Some(rusqlite::Error::SqliteFailure(sqlite_err, _))
                if sqlite_err.code == rusqlite::ErrorCode::OperationInterrupted
        )
    })
}
