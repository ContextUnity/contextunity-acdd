use crate::models::{compact_graph::CompactGraph, FileEntry};
use crate::scanner::SkippedFile;
use crate::semantic::typed_facts::SymbolCatalog;
use crate::store::reader::linked_facts::{verify_same_workspace_identity, ExpectedIdentity};
use crate::store::writer::{
    pipeline_session::PipelineDbSession, populate_owned, prepare_pipeline_schema,
    PopulateOwnedParams, PopulateReport,
};
use crate::store::{
    cache,
    commitments::{read_metadata, MetadataKey},
    reader as db_reader,
};
use acdd_core::config::Adapter;
use anyhow::{ensure, Result};
use rusqlite::{Connection, OpenFlags};
use std::path::Path;

/// Read-only snapshot of a verified existing code-map DB for fail-closed fast-path admission.
pub(crate) struct ExistingIndexSnapshot {
    pub(crate) output_root: String,
    pub(crate) counts: (u64, u64, u64),
    pub(crate) previous: Vec<FileEntry>,
    pub(crate) previous_skipped: Vec<SkippedFile>,
    pub(crate) stored_adapter: Adapter,
}

/// Opens a verified existing DB strictly read-only under a shared lock without mutating files.
pub(crate) fn probe_verified_index(
    db: &Path,
    identity: ExpectedIdentity<'_>,
) -> Result<ExistingIndexSnapshot> {
    let _lock = cache::shared_lock(db)?;
    let before = cache::identity(db)?;
    ensure!(!before.has_wal(), "existing database has active WAL");
    db_reader::validate_database_header(db)?;
    let conn = db_reader::open_raw_confined_readonly(db)?;
    conn.execute_batch("BEGIN DEFERRED;")?;
    verify_same_workspace_identity(&conn, identity)?;
    let output_root = read_metadata(&conn, MetadataKey::OutputRoot)?;
    cache::matches_with_reason(db, identity.canonical_root, &output_root, &before)?;
    let snapshot = ExistingIndexSnapshot {
        output_root,
        counts: crate::store::writer::delta::query_index_counts(&conn)?,
        previous: db_reader::inventory_snapshot(&conn)?,
        previous_skipped: db_reader::skipped_files(&conn)?,
        stored_adapter: db_reader::read_policy(identity.canonical_root, &conn)?,
    };
    ensure!(
        cache::identity(db)? == before,
        "database changed during probe"
    );
    Ok(snapshot)
}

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
) -> Result<PopulateReport> {
    populate_owned(session.connection_mut(), params, link)
}
