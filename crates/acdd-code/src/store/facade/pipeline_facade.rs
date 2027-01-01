use crate::models::compact_graph::CompactGraph;
use crate::semantic::typed_facts::SymbolCatalog;
use crate::store::writer::{
    pipeline_session::PipelineDbSession, populate_owned, prepare_pipeline_schema,
    PopulateOwnedParams,
};
use anyhow::Result;
use rusqlite::{Connection, OpenFlags};
use serde_json::Value;
use std::path::Path;

/// Opens a temporary candidate database and prepares the pipeline schema.
pub(crate) fn open_temporary_session(
    path: &Path,
    memory_budget: u64,
    fail_consumer: bool,
) -> Result<PipelineDbSession> {
    let mut connection = Connection::open_with_flags(
        path,
        OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_NOFOLLOW,
    )?;
    connection.execute_batch("PRAGMA page_size=32768;")?;
    prepare_pipeline_schema(&mut connection, memory_budget, fail_consumer)?;
    Ok(PipelineDbSession::from_connection(connection))
}

/// Links the catalog while populating owned tables on a `PipelineDbSession`.
pub(crate) fn populate_owned_session(
    session: &mut PipelineDbSession,
    params: PopulateOwnedParams<'_>,
    link: impl FnOnce(&SymbolCatalog) -> CompactGraph + Send,
) -> Result<Value> {
    let report = populate_owned(session.connection_mut(), params, link)?;
    Ok(serde_json::to_value(report)?)
}
