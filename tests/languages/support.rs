use crate::common::Workspace;
use acdd_index::db::{commitments, reader};
use acdd_index::pipeline;
use rusqlite::Connection;
use std::{
    path::PathBuf,
    sync::{
        atomic::{AtomicU64, Ordering},
        Mutex,
    },
};

static DISK_BUILD_GATE: crate::common::workspace::ConcurrencyGate =
    crate::common::workspace::ConcurrencyGate::new(4);

/// Bounds concurrent cold/delta pipeline builds inside the `languages` test binary so
/// multi-threaded `cargo test` does not spawn hundreds of OS threads against 8 cores.
pub(crate) fn with_build_permit<T>(run: impl FnOnce() -> T) -> T {
    DISK_BUILD_GATE.run(run)
}

pub(crate) fn fresh_cold(workspace: &Workspace) -> Connection {
    let database = fresh_cold_database(workspace);
    let conn = reader::open(&database, workspace.root()).unwrap();
    crate::common::sqlite::end_read_snapshot(&conn);
    remove_database_files(&database);
    conn
}

/// Removes a cold SQLite database and its optional sidecar files.
pub(crate) fn remove_database_files(database: &std::path::Path) {
    for suffix in ["", "-wal", "-shm", ".lock", ".verified.json"] {
        #[expect(
            clippy::let_underscore_must_use,
            reason = "best-effort test cleanup; sidecar files exist only for some journal modes"
        )]
        let _ = std::fs::remove_file(format!("{}{suffix}", database.display()));
    }
}

pub(crate) fn fresh_cold_database(workspace: &Workspace) -> PathBuf {
    static NEXT_COLD: AtomicU64 = AtomicU64::new(0);
    let sequence = NEXT_COLD.fetch_add(1, Ordering::Relaxed);
    let database = workspace.path(format!(".acdd/cold-{sequence}.sqlite"));
    let cache = workspace.path(".acdd/cold-cache");
    assert!(!database.exists(), "cold database must be new");
    with_build_permit(|| {
        pipeline::build_with_cache_dir(workspace.root(), &database, None, &cache).unwrap();
    });
    database
}

pub(crate) struct ColdObservations<T> {
    pub incremental: T,
    pub cold: T,
    pub incremental_verification: Result<(), String>,
    pub cold_verification: Result<(), String>,
    pub incremental_connection: Connection,
    pub cold_connection: Connection,
}

impl<T> ColdObservations<T> {
    pub(crate) fn from_connections(
        incremental: Connection,
        cold: Connection,
        observe: impl Fn(&Connection) -> T,
    ) -> Self {
        Self::from_connections_with_cached_cold_verification(incremental, cold, observe, None)
    }

    pub(crate) fn from_connections_with_cold_verification(
        incremental: Connection,
        cold: Connection,
        observe: impl Fn(&Connection) -> T,
        cold_verification: Result<(), String>,
    ) -> Self {
        Self::from_connections_with_cached_cold_verification(
            incremental,
            cold,
            observe,
            Some(cold_verification),
        )
    }

    fn from_connections_with_cached_cold_verification(
        incremental: Connection,
        cold: Connection,
        observe: impl Fn(&Connection) -> T,
        cold_verification: Option<Result<(), String>>,
    ) -> Self {
        let incremental_observation = observe(&incremental);
        let cold_observation = observe(&cold);
        let incremental_verification = commitments::verify(&incremental)
            .map(|_| ())
            .map_err(|error| error.to_string());
        let cold_verification = cold_verification.unwrap_or_else(|| {
            commitments::verify(&cold)
                .map(|_| ())
                .map_err(|error| error.to_string())
        });
        crate::common::sqlite::end_read_snapshot(&incremental);
        crate::common::sqlite::end_read_snapshot(&cold);
        Self {
            incremental: incremental_observation,
            cold: cold_observation,
            incremental_verification,
            cold_verification,
            incremental_connection: incremental,
            cold_connection: cold,
        }
    }
}

#[derive(Default)]
pub(crate) struct ColdFilesystemReferenceCache {
    references: Mutex<Vec<CachedColdReference>>,
}

impl Drop for ColdFilesystemReferenceCache {
    fn drop(&mut self) {
        let references = self
            .references
            .get_mut()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        for reference in references {
            remove_database_files(&reference.database);
        }
    }
}

struct CachedColdReference {
    inputs: crate::common::workspace::WorkspaceInputSnapshot,
    database: PathBuf,
    verification: Result<(), String>,
}

impl ColdFilesystemReferenceCache {
    pub(crate) fn observe<T>(
        &self,
        workspace: &Workspace,
        incremental: Connection,
        observe: impl Fn(&Connection) -> T,
    ) -> ColdObservations<T> {
        let inputs = workspace.input_snapshot("filesystem-production-v1");
        let cached = self
            .references
            .lock()
            .unwrap()
            .iter()
            .find(|reference| reference.inputs == inputs)
            .map(|reference| (reference.database.clone(), reference.verification.clone()));
        let (cold_verification, cold) = if let Some((database, verification)) = cached {
            let cold = reader::open(&database, workspace.root()).unwrap();
            (verification, cold)
        } else {
            let database = fresh_cold_database(workspace);
            let cold = reader::open(&database, workspace.root()).unwrap();
            let verification = commitments::verify(&cold)
                .map(|_| ())
                .map_err(|error| error.to_string());
            self.references.lock().unwrap().push(CachedColdReference {
                inputs,
                database: database.clone(),
                verification: verification.clone(),
            });
            (verification, cold)
        };
        ColdObservations::from_connections_with_cold_verification(
            incremental,
            cold,
            observe,
            cold_verification,
        )
    }
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) struct RelationRows {
    pub edge_rows: Vec<String>,
    pub coverage_rows: Vec<String>,
}

pub(crate) fn relation_rows(connection: &Connection) -> RelationRows {
    RelationRows {
        edge_rows: rows(
            connection,
            "SELECT (SELECT id FROM nodes WHERE node_hash=src_hash)||'|'||(SELECT id FROM nodes WHERE node_hash=dst_hash)||'|'||kind||'|'||(SELECT path FROM path_dictionary WHERE path_id=edges.path_id)||'|'||line FROM edges ORDER BY (SELECT id FROM nodes WHERE node_hash=src_hash),(SELECT id FROM nodes WHERE node_hash=dst_hash),kind,(SELECT path FROM path_dictionary WHERE path_id=edges.path_id),line",
        ),
        coverage_rows: rows(
            connection,
            "SELECT (SELECT path FROM path_dictionary WHERE path_id=resolution_coverage.path_id)||'|'||line||'|'||(SELECT expression FROM coverage_expressions WHERE expression_id=resolution_coverage.expression_id)||'|'||status||'|'||(SELECT evidence FROM coverage_evidence WHERE evidence_id=resolution_coverage.evidence_id) FROM resolution_coverage ORDER BY (SELECT path FROM path_dictionary WHERE path_id=resolution_coverage.path_id),line,(SELECT expression FROM coverage_expressions WHERE expression_id=resolution_coverage.expression_id),status,(SELECT evidence FROM coverage_evidence WHERE evidence_id=resolution_coverage.evidence_id)",
        ),
    }
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) struct DeltaRows {
    pub node_rows: Vec<String>,
    pub edge_rows: Vec<String>,
    pub error_rows: Vec<String>,
}

pub(crate) fn delta_rows(connection: &Connection) -> DeltaRows {
    DeltaRows {
        node_rows: rows(
            connection,
            "SELECT id||'|'||kind||'|'||qualname||'|'||line||'|'||end_line||'|'||details FROM nodes ORDER BY id",
        ),
        edge_rows: rows(
            connection,
            "SELECT (SELECT id FROM nodes WHERE node_hash=src_hash)||'|'||(SELECT id FROM nodes WHERE node_hash=dst_hash)||'|'||kind||'|'||(SELECT path FROM path_dictionary WHERE path_id=edges.path_id)||'|'||line FROM edges ORDER BY (SELECT id FROM nodes WHERE node_hash=src_hash),(SELECT id FROM nodes WHERE node_hash=dst_hash),kind",
        ),
        error_rows: rows(
            connection,
            "SELECT path||'|'||line||'|'||message FROM errors ORDER BY path,line,message",
        ),
    }
}

pub(crate) fn delta_cold(workspace: &Workspace, path: &str) -> ColdObservations<DeltaRows> {
    with_build_permit(|| workspace.delta(&[path]));
    ColdObservations::from_connections(workspace.open(), fresh_cold(workspace), delta_rows)
}

fn rows(conn: &Connection, sql: &str) -> Vec<String> {
    crate::common::sqlite::query_strings(conn, sql, [])
}

impl ColdObservations<DeltaRows> {
    /// Asserts both commitment verifications pass and every persisted row family matches cold.
    pub(crate) fn assert_delta_parity(&self) {
        assert!(
            self.incremental_verification.is_ok(),
            "incremental commitment: {:?}",
            self.incremental_verification
        );
        assert!(
            self.cold_verification.is_ok(),
            "cold commitment: {:?}",
            self.cold_verification
        );
        assert_eq!(
            self.incremental.node_rows, self.cold.node_rows,
            "complete persisted nodes cold/delta parity"
        );
        assert_eq!(
            self.incremental.edge_rows, self.cold.edge_rows,
            "complete persisted edges cold/delta parity"
        );
        assert_eq!(
            self.incremental.error_rows, self.cold.error_rows,
            "complete persisted errors cold/delta parity"
        );
    }
}

/// Authority outcome of a coverage row from its `status` and compact `evidence` subject.
///
/// A workspace-absent method is `external` with an empty subject (reason `NoWorkspaceMethod`);
/// it claims no provider, so it reads as `unresolved`. Provider-backed externals keep a subject.
pub(crate) fn outcome<'a>(status: &'a str, evidence: &str) -> &'a str {
    if status == "external" && evidence.is_empty() {
        "unresolved"
    } else {
        status
    }
}

/// Whether a row (`status`, compact `evidence` subject) has the authority outcome `expected`.
pub(crate) fn has_outcome(status: &str, evidence: &str, expected: &str) -> bool {
    outcome(status, evidence) == expected
}

/// SQL expression reading the authority outcome of a persisted coverage row aliased `alias`.
///
/// Rows typed `UnresolvedReason::NoWorkspaceMethod` are stored `external` without a provider claim
/// and read as `unresolved`.
pub(crate) fn outcome_sql(alias: &str) -> String {
    let reason = acdd_core::contracts::facts::UnresolvedReason::NoWorkspaceMethod.id();
    format!("CASE WHEN {alias}.reason_id={reason} THEN 'unresolved' ELSE {alias}.status END")
}

/// Typed unresolved reason persisted for the coverage row at `path` (`line` when given) of `expression`.
pub(crate) fn persisted_reason(
    conn: &Connection,
    path: &str,
    line: Option<i64>,
    expression: &str,
) -> acdd_core::contracts::facts::UnresolvedReason {
    let id = conn
        .query_row(
            "SELECT c.reason_id FROM resolution_coverage c JOIN path_dictionary p ON p.path_id=c.path_id JOIN coverage_expressions x ON x.expression_id=c.expression_id WHERE p.path=?1 AND (?2 IS NULL OR c.line=?2) AND x.expression=?3",
            rusqlite::params![path, line, expression],
            |row| row.get(0),
        )
        .unwrap_or_else(|_| panic!("missing coverage {path}:{line:?} {expression}"));
    acdd_core::contracts::facts::UnresolvedReason::from_id(id)
}
