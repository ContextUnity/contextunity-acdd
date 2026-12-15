use super::{
    batch::MultiValueBatch,
    ingest::{LocalFactsBatchWriter, StatementSkeletonsBatchWriter, STATEMENT_SKELETONS_INSERT},
    payload_store::PayloadStore,
    temp_table::TempTableGuard,
};
use crate::db::{cache::checkpoint, commitments as db_commitments, reader as db_reader};
use crate::models::FileEntry;
use acdd_core::config::{self, Adapter};
use anyhow::{bail, Context, Result};
use rusqlite::{params, Connection, OpenFlags, OptionalExtension};
use serde_json::Value;
use std::{fs::OpenOptions, path::Path};

/// Opaque SQLite session handle owned by `db::writer` for indexing pipeline operations.
pub struct PipelineDbSession {
    pub(super) connection: Connection,
}

impl PipelineDbSession {
    /// Opens an existing admitted code-map database for delta indexing and reads the policy it was
    /// admitted under.
    pub fn open_admitted(db: &Path, root: &Path) -> Result<(Self, Adapter)> {
        let connection = db_reader::open(db, root)?;
        let adapter = db_reader::read_policy(root, &connection)?;
        Ok((Self { connection }, adapter))
    }

    pub(crate) fn from_connection(connection: Connection) -> Self {
        Self { connection }
    }

    pub(in crate::db) fn connection_mut(&mut self) -> &mut Connection {
        &mut self.connection
    }

    pub fn query_metadata_opt(&self, key: &str) -> Result<Option<String>> {
        Ok(self
            .connection
            .query_row("SELECT value FROM metadata WHERE key=?1", [key], |row| {
                row.get::<_, String>(0)
            })
            .optional()?)
    }

    pub fn query_metadata(&self, key: &str) -> Result<String> {
        Ok(self
            .connection
            .query_row("SELECT value FROM metadata WHERE key=?1", [key], |row| {
                row.get::<_, String>(0)
            })?)
    }

    pub fn inventory_snapshot(&self) -> Result<Vec<FileEntry>> {
        db_reader::inventory_snapshot(&self.connection)
    }

    pub fn load_local_facts_blob_opt(&self, path: &str) -> Result<Option<Vec<u8>>> {
        Ok(self
            .connection
            .query_row(
                "SELECT facts_blob FROM local_facts WHERE path=?1",
                [path],
                |row| row.get(0),
            )
            .optional()?)
    }

    pub fn load_frontier_local_facts_blobs(&self) -> Result<Vec<(String, Vec<u8>)>> {
        let mut st = self.connection.prepare(
            "SELECT path,facts_blob FROM local_facts WHERE path IN(SELECT key FROM temp.delta_frontier_text)",
        )?;
        let rows = st
            .query_map([], |row| {
                Ok((row.get::<_, String>(0)?, row.get::<_, Vec<u8>>(1)?))
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows)
    }

    pub fn begin_staging(
        &mut self,
        payload_spool_path: &Path,
        ram_budget: u64,
    ) -> Result<PipelineStagingSession<'_>> {
        let payload_store = PayloadStore::new(
            OpenOptions::new().write(true).open(payload_spool_path)?,
            ram_budget,
        );
        let transaction = self.connection.transaction()?;
        Ok(PipelineStagingSession {
            transaction,
            payload_store,
        })
    }

    pub fn finalize_and_close(self) -> Result<()> {
        checkpoint(&self.connection, true)?;
        let candidate_mode: String =
            self.connection
                .query_row("PRAGMA journal_mode=DELETE;", [], |r| r.get(0))?;
        anyhow::ensure!(
            candidate_mode.eq_ignore_ascii_case("delete"),
            "candidate database failed to finalize in DELETE journal mode (got '{candidate_mode}')"
        );
        self.connection.close().map_err(|(_, e)| e)?;
        Ok(())
    }

    pub fn ensure_temp_frontier_tables(&self) -> Result<TempFrontierTables<'_>> {
        let _write = TempFrontierWriteGuard::enter(&self.connection)?;
        let temp_store: i64 = self
            .connection
            .query_row("PRAGMA temp_store", [], |r| r.get(0))?;
        if temp_store != 2 {
            #[expect(
                clippy::let_underscore_must_use,
                reason = "in-memory temp storage is a speed preference; file-backed temp tables stay correct"
            )]
            let _ = self.connection.execute_batch("PRAGMA temp_store = MEMORY;");
        }
        let mut tables = Vec::new();
        for (name, schema) in [
            ("delta_modified_paths", "(key TEXT PRIMARY KEY)"),
            ("delta_changed_resolution", "(key TEXT PRIMARY KEY)"),
            ("delta_frontier_text", "(key TEXT PRIMARY KEY)"),
            ("delta_frontier_text_2", "(key TEXT PRIMARY KEY)"),
            ("delta_frontier_int", "(key INTEGER PRIMARY KEY)"),
        ] {
            tables.push(TempTableGuard::new(&self.connection, name, schema)?);
        }
        Ok(TempFrontierTables {
            conn: &self.connection,
            tables: Some(tables),
        })
    }

    pub fn populate_temp_text_frontier<'a>(
        &self,
        table: &str,
        values: impl IntoIterator<Item = &'a str>,
    ) -> Result<()> {
        populate_temp_frontier(&self.connection, table, values)
    }

    pub fn populate_temp_int_frontier(
        &self,
        table: &str,
        values: impl IntoIterator<Item = i64>,
    ) -> Result<()> {
        populate_temp_frontier(&self.connection, table, values)
    }
}

/// Active SQLite staging transaction + payload spool for cold extraction.
pub struct PipelineStagingSession<'a> {
    transaction: rusqlite::Transaction<'a>,
    payload_store: PayloadStore,
}

impl<'a> PipelineStagingSession<'a> {
    pub fn consume_and_commit<F>(mut self, entries: &mut Vec<FileEntry>, mut drive: F) -> Result<()>
    where
        F: FnMut(
            &mut Vec<FileEntry>,
            &mut LocalFactsBatchWriter<'_>,
            &mut StatementSkeletonsBatchWriter<'_>,
            &mut PayloadStore,
        ) -> Result<bool>,
    {
        let mut local_facts_writer = LocalFactsBatchWriter::new(&self.transaction, false)?;
        let mut skeletons_writer = StatementSkeletonsBatchWriter {
            rows: MultiValueBatch::new(&self.transaction, STATEMENT_SKELETONS_INSERT)?,
        };
        let should_commit = drive(
            entries,
            &mut local_facts_writer,
            &mut skeletons_writer,
            &mut self.payload_store,
        )?;
        if !should_commit {
            drop(skeletons_writer);
            drop(local_facts_writer);
            self.transaction.rollback()?;
            return Ok(());
        }
        local_facts_writer.flush()?;
        drop(local_facts_writer);
        skeletons_writer.flush()?;
        drop(skeletons_writer);
        self.payload_store.flush()?;
        entries.sort_unstable_by(|a, b| a.path.cmp(&b.path));
        {
            let mut statement = self
                .transaction
                .prepare_cached("INSERT INTO source_inventory VALUES(?1,'indexed',?2,?3)")?;
            for file in entries.iter() {
                statement.execute(params![file.path, file.digest, i64::try_from(file.bytes)?])?;
            }
        }
        self.transaction.commit()?;
        Ok(())
    }
}

struct TempFrontierWriteGuard<'a> {
    conn: &'a Connection,
    restore_query_only: bool,
}

impl<'a> TempFrontierWriteGuard<'a> {
    fn enter(conn: &'a Connection) -> Result<Self> {
        let restore_query_only: bool = conn.query_row("PRAGMA query_only", [], |r| r.get(0))?;
        if restore_query_only {
            conn.execute_batch("PRAGMA query_only = OFF;")?;
        }
        Ok(Self {
            conn,
            restore_query_only,
        })
    }
}

impl Drop for TempFrontierWriteGuard<'_> {
    fn drop(&mut self) {
        if self.restore_query_only {
            #[expect(
                clippy::let_underscore_must_use,
                reason = "Drop cannot propagate; a failed restore only leaves this session connection writable"
            )]
            let _ = self.conn.execute_batch("PRAGMA query_only = ON;");
        }
    }
}

/// Guarded temporary frontier tables for delta invalidation queries.
pub struct TempFrontierTables<'a> {
    conn: &'a Connection,
    tables: Option<Vec<TempTableGuard<'a>>>,
}

impl Drop for TempFrontierTables<'_> {
    fn drop(&mut self) {
        if let Ok(_write) = TempFrontierWriteGuard::enter(self.conn) {
            drop(self.tables.take());
        }
    }
}

fn populate_temp_frontier<T: rusqlite::ToSql>(
    conn: &Connection,
    table: &str,
    values: impl IntoIterator<Item = T>,
) -> Result<()> {
    let _guard = TempFrontierWriteGuard::enter(conn)?;
    conn.execute_batch(&format!("DELETE FROM temp.{table};"))?;
    let mut stmt = conn.prepare_cached(&format!(
        "INSERT OR IGNORE INTO temp.{table}(key) VALUES(?1)"
    ))?;
    for value in values {
        stmt.execute([value])?;
    }
    Ok(())
}

pub fn verify_candidate_database(path: &Path) -> Result<()> {
    let candidate = Connection::open_with_flags(
        path,
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NOFOLLOW,
    )
    .context("candidate database failed integrity check")?;
    let integrity: String = candidate
        .query_row("PRAGMA integrity_check(sqlite_schema)", [], |r| r.get(0))
        .context("candidate database failed integrity check")?;
    let page_count: i64 = candidate
        .query_row("PRAGMA page_count", [], |r| r.get(0))
        .context("candidate database failed integrity check")?;
    if integrity != "ok" || page_count <= 0 {
        bail!("candidate database failed integrity check: {integrity}");
    }
    candidate.close().map_err(|(_, e)| e)?;
    Ok(())
}

pub fn checkpoint_existing_delete_mode(output: &Path) -> Result<()> {
    let open_path = acdd_core::fs::confined_database_open_path(output)?;
    let connection = Connection::open_with_flags(
        open_path,
        OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_NOFOLLOW,
    )?;
    checkpoint(&connection, true)?;
    #[expect(
        clippy::let_underscore_must_use,
        reason = "rollback-journal mode is a best-effort courtesy after the checkpoint already persisted all data"
    )]
    let _ = connection.query_row("PRAGMA journal_mode=DELETE;", [], |_| Ok(()));
    connection.close().map_err(|(_, err)| err)?;
    Ok(())
}

pub fn is_task_database(output_abs: &Path) -> Result<bool> {
    let conn = db_reader::open_raw_confined_readonly(output_abs)?;
    let is_task_db = conn.query_row(
        "SELECT EXISTS(
            SELECT 1 FROM sqlite_schema
            WHERE type='table' AND name IN (
                'tasks', 'task_gates', 'task_claims', 'task_subtasks',
                'task_blackboard', 'task_findings', 'task_submissions',
                'task_revisions', 'task_store_metadata',
                'runs', 'gate_nodes', 'task_dependencies', 'subtasks',
                'gate_claims', 'gate_traces', 'gate_artifacts',
                'blackboard', 'run_tombstones'
            )
        )",
        [],
        |r| r.get::<_, bool>(0),
    )?;
    Ok(is_task_db)
}

pub fn probe_schema_and_adapter(
    db: &Path,
    root: &Path,
    expected_schema_version: &str,
) -> Result<(bool, Option<std::path::PathBuf>)> {
    let probe = db_reader::open_raw_confined_readonly(db)?;
    let schema_compatible = probe
        .query_row(
            "SELECT value FROM metadata WHERE key='schema_version'",
            [],
            |row| row.get::<_, String>(0),
        )
        .optional()?
        .as_deref()
        == Some(expected_schema_version);
    let raw_policy: Option<String> = probe
        .query_row(
            "SELECT value FROM metadata WHERE key='adapter'",
            [],
            |row| row.get(0),
        )
        .optional()?;
    let adapter_path = raw_policy
        .map(|raw| {
            let value: Value = serde_json::from_str(&raw)?;
            config::persisted_adapter_path(root, &value)
        })
        .transpose()?
        .flatten();
    Ok((schema_compatible, adapter_path))
}

pub fn verify_rollback_receipt(db: &Path, expected: &str) -> Result<()> {
    let conn = db_reader::open_raw_confined_readonly(db)?;
    let seal: String = conn.query_row(
        "SELECT value FROM metadata WHERE key='output_root'",
        [],
        |row| row.get(0),
    )?;
    anyhow::ensure!(seal == expected, "rollback output root changed");
    db_commitments::verify(&conn)?;
    Ok(())
}
