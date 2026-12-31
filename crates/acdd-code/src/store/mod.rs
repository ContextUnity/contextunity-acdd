//! SQLite lattice storage, schema management, writer ingest, and low-level row readers.

pub mod ast_search;
pub mod cache;
pub mod commitments;
pub mod facade;
pub mod lattice;
pub mod metrics;
pub mod paging;
pub mod reader;
pub mod schema;
pub mod source;
pub mod symbols;
pub mod test_scope;
pub mod writer;

pub use facade::codemap_handle::IndexError;
pub use source::LiveSourceOverlay;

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

/// Stable SQL filter discriminant (`0` = production, `1` = test, `2` = documentation).
pub(crate) const fn symbol_classification_sql_code(
    classification: acdd_core::response::SymbolClassification,
) -> i64 {
    match classification {
        acdd_core::response::SymbolClassification::Production => 0,
        acdd_core::response::SymbolClassification::Test => 1,
        acdd_core::response::SymbolClassification::Documentation => 2,
    }
}
