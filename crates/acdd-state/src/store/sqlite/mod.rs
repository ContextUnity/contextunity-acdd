//! Disk-backed SQLite state engine (`rusqlite` isolated strictly inside `store/sqlite/`).
//!
//! Enforces `ADR-0002` symlink confinement and `SQLITE_OPEN_NOFOLLOW` on every connection open,
//! configures `PRAGMA foreign_keys = ON;` and `STATE_BUSY_TIMEOUT_MS` prior to the first query,
//! keeps `StateReader` strictly read-only (`SQLITE_OPEN_READ_ONLY` + `PRAGMA query_only = ON`)
//! without creating missing files, and manages WAL writes + atomic `state.bak.sqlite` backups.

pub mod backup;
pub mod migrations;
mod notify;
pub mod reader;
mod row_decode;
pub mod schema;
pub mod tx;
mod tx_ops;
mod tx_run_rows;

use crate::store::traits::{StateBackend, StateReader, StateTx, WaitHandle, WaitTarget};
use crate::types::{
    ArtifactKind, BlackboardListReq, BlackboardPage, GateArtifactRecord, GateClaimRecord,
    GateNodeRecord, GateTraceRecord, ListRunsPage, ListRunsReq, ObservabilitySnapshot,
    RunGraphSnapshot, RunRecord, RunTombstoneRecord,
};
use acdd_core::config::SpecConfig;
use acdd_core::contracts::ids::RunId;
use acdd_core::errors::{AcddError, ErrorCode};
use acdd_core::fs::confined_dirs::ensure_confined_dir_all;
use acdd_core::fs::database_path::{confined_database_create_path, confined_database_open_path};
use rusqlite::{Connection, OpenFlags};
use std::collections::BTreeMap;
use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
#[cfg(any(test, feature = "test-support"))]
use std::sync::Arc;
use std::sync::Mutex;
use std::time::Duration;

/// Configuration options for opening [`SqliteStateBackend`].
#[derive(Debug, Clone)]
pub struct SqliteBackendOptions {
    /// Filesystem path to `state.sqlite`.
    pub db_path: PathBuf,
    /// Optional backup/lock directory (`<git_common_dir>/acdd`).
    pub backup_dir: Option<PathBuf>,
    /// Optional primary workspace root for restore reconciliation against `<collection>/archive/*.md`.
    pub workspace_root: Option<PathBuf>,
    /// Configured `specs.*.path` relative paths used during archive restore reconciliation.
    pub spec_collection_paths: Vec<String>,
    /// Configured `specs:` registry used to parse custom Specs during archive restore reconciliation.
    pub spec_collections: BTreeMap<String, SpecConfig>,
    /// Marks custom test / `--state-db` paths so automatic `state.bak.sqlite` backup is skipped.
    pub is_custom_db: bool,
}

impl SqliteBackendOptions {
    /// Construct options for a custom/standalone database path with automatic backup disabled.
    #[cfg(any(test, feature = "test-support"))]
    pub fn custom(db_path: impl Into<PathBuf>) -> Self {
        Self {
            db_path: db_path.into(),
            backup_dir: None,
            workspace_root: None,
            spec_collection_paths: Vec::new(),
            spec_collections: BTreeMap::new(),
            is_custom_db: true,
        }
    }
}

fn encode_sqlite_uri_path(path: &Path) -> String {
    let raw = path.to_string_lossy();
    let mut encoded = String::with_capacity(raw.len());
    for ch in raw.chars() {
        match ch {
            '%' => encoded.push_str("%25"),
            '?' => encoded.push_str("%3F"),
            '#' => encoded.push_str("%23"),
            other => encoded.push(other),
        }
    }
    encoded
}

pub(super) fn enforce_private_permissions(path: &Path) -> Result<(), AcddError> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let perms = fs::Permissions::from_mode(0o600);
        fs::set_permissions(path, perms).map_err(|err| {
            AcddError::new(
                ErrorCode::StorageError,
                format!(
                    "failed to set 0o600 permissions on '{}': {err}",
                    path.display()
                ),
            )
        })?;
    }
    #[cfg(not(unix))]
    let _ = path;
    Ok(())
}

fn is_sqlite_busy(err: &rusqlite::Error) -> bool {
    matches!(
        err,
        rusqlite::Error::SqliteFailure(se, _)
            if matches!(
                se.code,
                rusqlite::ErrorCode::DatabaseBusy | rusqlite::ErrorCode::DatabaseLocked
            )
    )
}

fn with_immediate_tx<T>(
    conn: &mut Connection,
    context: &str,
    mut f: impl FnMut(&rusqlite::Transaction<'_>) -> Result<T, AcddError>,
) -> Result<T, AcddError> {
    const MAX_RETRIES: u32 = 4;
    let mut attempt: u32 = 0;
    loop {
        match conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate) {
            Ok(sql_tx) => {
                let out = f(&sql_tx)?;
                sql_tx.commit().map_err(|err| {
                    AcddError::new(
                        ErrorCode::BackendConflict,
                        format!("{context} commit: {err}"),
                    )
                })?;
                return Ok(out);
            }
            Err(err) if is_sqlite_busy(&err) && attempt < MAX_RETRIES => {
                attempt += 1;
                let jitter = (u64::from(std::process::id()) + u64::from(attempt)) % 17;
                let backoff_ms = (10_u64.saturating_mul(1_u64 << attempt.min(4)) + jitter).min(200);
                std::thread::sleep(Duration::from_millis(backoff_ms));
            }
            Err(err) => {
                return Err(AcddError::new(
                    ErrorCode::BackendConflict,
                    format!("{context}: {err}"),
                ));
            }
        }
    }
}

fn configure_read_only_conn(conn: &Connection) -> Result<(), rusqlite::Error> {
    conn.busy_timeout(std::time::Duration::from_millis(
        acdd_core::contracts::limits::sqlite::STATE_BUSY_TIMEOUT_MS,
    ))?;
    conn.execute_batch(
        "PRAGMA trusted_schema = OFF; PRAGMA foreign_keys = ON; PRAGMA query_only = ON;",
    )?;
    // Probe page 1 / WAL state now so missing `-shm` on a WAL DB is surfaced immediately.
    let _: i64 = conn
        .query_row("SELECT 1 FROM sqlite_schema LIMIT 1", [], |row| row.get(0))
        .or_else(|err| {
            if matches!(err, rusqlite::Error::QueryReturnedNoRows) {
                Ok(1)
            } else {
                Err(err)
            }
        })?;
    Ok(())
}

fn path_or_parent_is_read_only(db_path: &Path) -> bool {
    let db_ro = fs::metadata(db_path).is_ok_and(|m| m.permissions().readonly());
    let dir_ro = db_path
        .parent()
        .and_then(|p| fs::metadata(p).ok())
        .is_some_and(|m| m.permissions().readonly());
    db_ro || dir_ro
}

fn non_empty_wal_exists(db_path: &Path) -> bool {
    let wal_path = PathBuf::from(format!("{}-wal", db_path.display()));
    fs::metadata(wal_path).is_ok_and(|m| m.is_file() && m.len() > 0)
}

fn open_immutable_read_only(confined: &Path) -> Result<Connection, AcddError> {
    let uri = format!("file:{}?immutable=1", encode_sqlite_uri_path(confined));
    let uri_conn = Connection::open_with_flags(
        uri,
        OpenFlags::SQLITE_OPEN_READ_ONLY
            | OpenFlags::SQLITE_OPEN_URI
            | OpenFlags::SQLITE_OPEN_NOFOLLOW,
    )
    .map_err(|uri_err| {
        AcddError::new(
            ErrorCode::StorageError,
            format!(
                "failed to open read-only SQLite database '{}': {uri_err}",
                confined.display()
            ),
        )
    })?;
    configure_read_only_conn(&uri_conn).map_err(|pragma_err| {
        AcddError::new(
            ErrorCode::StorageError,
            format!("failed to configure read-only SQLite pragmas: {pragma_err}"),
        )
    })?;
    Ok(uri_conn)
}

/// Open an existing SQLite database strictly read-only (`SQLITE_OPEN_READ_ONLY | SQLITE_OPEN_NOFOLLOW`
/// + `PRAGMA query_only = ON`) without ever creating missing files or parent directories.
///
/// Returns `(Connection, schema_version)` when the database exists.
fn open_read_only_if_exists(db_path: &Path) -> Result<Option<(Connection, u32)>, AcddError> {
    let confined = confined_database_create_path(db_path).map_err(|err| {
        AcddError::new(
            ErrorCode::StorageError,
            format!(
                "database confinement check failed for '{}': {err}",
                db_path.display()
            ),
        )
    })?;
    match fs::symlink_metadata(&confined) {
        Ok(meta) if meta.file_type().is_symlink() => {
            return Err(AcddError::new(
                ErrorCode::StorageError,
                format!("database must not be a symlink: {}", db_path.display()),
            ));
        }
        Ok(meta) if !meta.file_type().is_file() => {
            return Err(AcddError::new(
                ErrorCode::StorageError,
                format!("database must be a regular file: {}", db_path.display()),
            ));
        }
        Ok(_) => {}
        Err(err) if err.kind() == ErrorKind::NotFound => return Ok(None),
        Err(err) => {
            return Err(AcddError::new(
                ErrorCode::StorageError,
                format!("failed to inspect database '{}': {err}", db_path.display()),
            ));
        }
    }

    let confined = confined_database_open_path(db_path).map_err(|err| {
        AcddError::new(
            ErrorCode::StorageError,
            format!("database path confinement check failed: {err}"),
        )
    })?;

    // Strictly attempt read-only first so writable directories/files are never opened read-write
    // unnecessarily.
    let ro_attempt = Connection::open_with_flags(
        &confined,
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NOFOLLOW,
    )
    .and_then(|conn| {
        configure_read_only_conn(&conn)?;
        Ok(conn)
    });

    let conn = match ro_attempt {
        Ok(conn) => conn,
        Err(rusqlite::Error::SqliteFailure(err, _))
            if matches!(
                err.code,
                rusqlite::ErrorCode::CannotOpen
                    | rusqlite::ErrorCode::ReadOnly
                    | rusqlite::ErrorCode::PermissionDenied
            ) =>
        {
            // A WAL database whose `-shm` sidecar was cleaned up or resides on a read-only
            // filesystem returns `CannotOpen` when opened `READ_ONLY`.
            // - Never mutate DB/sidecar files when the path or parent directory is read-only, or
            //   when there is no uncheckpointed `-wal` to replay: open with `?immutable=1` ONLY
            //   if no non-empty `-wal` exists (otherwise fail closed rather than returning stale data).
            // - Only when the directory/DB are writable AND a non-empty `-wal` exists, recover
            //   via `READ_WRITE` + immediate `PRAGMA query_only = ON`.
            let has_wal = non_empty_wal_exists(&confined);
            if path_or_parent_is_read_only(&confined) {
                if has_wal {
                    return Err(AcddError::new(
                        ErrorCode::BackendConflict,
                        format!(
                            "cannot open read-only SQLite database '{}' with immutable=1 while a non-empty WAL sidecar exists",
                            confined.display()
                        ),
                    )
                    .with_hint("Checkpoint the WAL or ensure the database directory is writable before reading."));
                }
                open_immutable_read_only(&confined)?
            } else if !has_wal {
                open_immutable_read_only(&confined)?
            } else {
                let rw_conn = Connection::open_with_flags(
                    &confined,
                    OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_NOFOLLOW,
                )
                .map_err(|rw_err| {
                    AcddError::new(
                        ErrorCode::BackendConflict,
                        format!(
                            "failed to open SQLite database '{}' to replay non-empty WAL: {rw_err}",
                            confined.display()
                        ),
                    )
                })?;
                rw_conn
                    .set_db_config(
                        rusqlite::config::DbConfig::SQLITE_DBCONFIG_NO_CKPT_ON_CLOSE,
                        true,
                    )
                    .map_err(|cfg_err| {
                        AcddError::new(
                            ErrorCode::StorageError,
                            format!("failed to disable SQLite checkpoint-on-close: {cfg_err}"),
                        )
                    })?;
                configure_read_only_conn(&rw_conn).map_err(|pragma_err| {
                    AcddError::new(
                        ErrorCode::StorageError,
                        format!("failed to configure read-only SQLite pragmas: {pragma_err}"),
                    )
                })?;
                rw_conn
            }
        }
        Err(err) => {
            return Err(AcddError::new(
                ErrorCode::StorageError,
                format!(
                    "failed to open read-only SQLite database '{}': {err}",
                    confined.display()
                ),
            ));
        }
    };

    let schema_version = migrations::validate_read_schema_version(&conn)?;
    Ok(Some((conn, schema_version)))
}

/// Strictly read-only `StateReader` over a SQLite file path.
///
/// Never creates missing database files or directories (safe for `modules.state: false` and
/// read-only inspection commands).
#[derive(Debug, Clone)]
pub struct SqliteStateReader {
    db_path: PathBuf,
}

impl SqliteStateReader {
    /// Create a read-only reader bound to `db_path` without opening or creating files eagerly.
    pub fn new(db_path: impl Into<PathBuf>) -> Self {
        Self {
            db_path: db_path.into(),
        }
    }

    fn with_conn_or_default<T>(
        &self,
        default: T,
        f: impl FnOnce(&Connection) -> Result<T, AcddError>,
    ) -> Result<T, AcddError> {
        let Some((conn, _)) = open_read_only_if_exists(&self.db_path)? else {
            return Ok(default);
        };
        f(&conn)
    }

    fn with_versioned_conn_or_default<T>(
        &self,
        default: T,
        f: impl FnOnce(&Connection, u32) -> Result<T, AcddError>,
    ) -> Result<T, AcddError> {
        let Some((conn, schema_version)) = open_read_only_if_exists(&self.db_path)? else {
            return Ok(default);
        };
        f(&conn, schema_version)
    }

    pub(crate) fn max_spec_numbers(
        &self,
        keys: &[(String, String)],
    ) -> Result<std::collections::BTreeMap<(String, String), u32>, AcddError> {
        self.with_conn_or_default(std::collections::BTreeMap::new(), |conn| {
            reader::reporting::max_spec_numbers(conn, keys)
        })
    }
}

impl StateReader for SqliteStateReader {
    fn load_task_statuses(
        &self,
    ) -> Result<Vec<(RunId, String, crate::types::NodeStatus)>, AcddError> {
        let Some((conn, _)) = open_read_only_if_exists(&self.db_path)? else {
            return Ok(Vec::new());
        };
        reader::load_task_statuses(&conn)
    }

    fn load_run_graph(&self, run_id: &RunId) -> Result<Option<RunGraphSnapshot>, AcddError> {
        self.with_versioned_conn_or_default(None, |conn, schema_version| {
            reader::load_run_graph_with_version(conn, run_id, schema_version)
        })
    }

    fn load_swarm_runtime_state(
        &self,
        run_id: &RunId,
    ) -> Result<crate::store::traits::SwarmRuntimeState, AcddError> {
        self.with_versioned_conn_or_default(
            crate::store::traits::SwarmRuntimeState::default(),
            |conn, schema_version| {
                reader::load_swarm_runtime_state_with_version(conn, run_id, schema_version)
            },
        )
    }

    fn list_runs(&self, req: &ListRunsReq) -> Result<ListRunsPage, AcddError> {
        let limit = req.limit.clamp(1, 100);
        let default = ListRunsPage {
            runs: Vec::new(),
            tombstones: Vec::new(),
            total_runs: 0,
            total_tombstones: 0,
            limit,
            offset: req.offset,
        };
        if let Some((conn, schema_version)) = open_read_only_if_exists(&self.db_path)? {
            reader::list_runs_with_version(&conn, req, schema_version)
        } else if let Some(expected_gen) = req.generation {
            if expected_gen != 0 {
                return Err(AcddError::new(
                    ErrorCode::BackendConflict,
                    format!(
                        "runs generation mismatch on missing database: expected {expected_gen}, observed 0"
                    ),
                ));
            }
            Ok(default)
        } else {
            Ok(default)
        }
    }

    fn resolve_active_run_by_worktree(
        &self,
        worktree: &str,
    ) -> Result<Option<RunRecord>, AcddError> {
        self.with_versioned_conn_or_default(None, |conn, schema_version| {
            reader::resolve_active_run_by_worktree_with_version(conn, worktree, schema_version)
        })
    }

    fn active_worker_claims(
        &self,
        worker_id: &acdd_core::contracts::ids::WorkerId,
    ) -> Result<Vec<crate::types::ActiveWorkerClaim>, AcddError> {
        self.with_conn_or_default(Vec::new(), |conn| {
            reader::active_worker_claims(conn, worker_id)
        })
    }

    fn load_node(
        &self,
        run_id: &RunId,
        node_id: &str,
    ) -> Result<Option<GateNodeRecord>, AcddError> {
        self.with_versioned_conn_or_default(None, |conn, schema_version| {
            reader::load_node_with_version(conn, run_id, node_id, schema_version)
        })
    }

    fn latest_claim(
        &self,
        run_id: &RunId,
        node_id: &str,
    ) -> Result<Option<GateClaimRecord>, AcddError> {
        self.with_conn_or_default(None, |conn| reader::latest_claim(conn, run_id, node_id))
    }

    fn latest_trace(
        &self,
        run_id: &RunId,
        node_id: &str,
        claim_revision: u32,
    ) -> Result<Option<GateTraceRecord>, AcddError> {
        self.with_conn_or_default(None, |conn| {
            reader::latest_trace(conn, run_id, node_id, claim_revision)
        })
    }

    fn load_artifact(
        &self,
        run_id: &RunId,
        node_id: &str,
        claim_revision: u32,
        kind: ArtifactKind,
    ) -> Result<Option<GateArtifactRecord>, AcddError> {
        self.with_conn_or_default(None, |conn| {
            reader::load_artifact(conn, run_id, node_id, claim_revision, kind)
        })
    }

    fn list_blackboard(
        &self,
        run_id: &RunId,
        req: &BlackboardListReq,
    ) -> Result<BlackboardPage, AcddError> {
        let limit = req.limit.clamp(1, 100);
        if let Some((conn, _)) = open_read_only_if_exists(&self.db_path)? {
            reader::reporting::list_blackboard(&conn, run_id, req)
        } else if let Some(expected_gen) = req.generation {
            Err(AcddError::new(
                ErrorCode::BackendConflict,
                format!(
                    "blackboard run generation mismatch on missing database: expected {expected_gen}"
                ),
            ))
        } else {
            Ok(BlackboardPage {
                items: Vec::new(),
                total: 0,
                generation: 0,
                limit,
                offset: req.offset,
            })
        }
    }

    fn load_tombstone(&self, run_id: &RunId) -> Result<Option<RunTombstoneRecord>, AcddError> {
        self.with_conn_or_default(None, |conn| reader::reporting::load_tombstone(conn, run_id))
    }

    fn max_spec_number(&self, collection: &str, prefix: &str) -> Result<Option<u32>, AcddError> {
        self.with_conn_or_default(None, |conn| {
            reader::reporting::max_spec_number(conn, collection, prefix)
        })
    }

    fn observability_snapshot(&self) -> Result<ObservabilitySnapshot, AcddError> {
        self.with_conn_or_default(ObservabilitySnapshot::default(), |conn| {
            reader::reporting::observability_snapshot(conn)
        })
    }

    fn subscribe_wait(&self, target: WaitTarget) -> Box<dyn WaitHandle + Send> {
        notify::subscribe_disk_waiter(&self.db_path, target)
    }

    fn wait_for_change(&self, timeout: Duration) -> bool {
        self.subscribe_wait(WaitTarget::AnyStateChange)
            .wait(timeout)
    }
}

/// Disk-backed WAL SQLite [`StateBackend`] with symlink confinement, CAS preconditions,
/// and post-commit atomic `state.bak.sqlite` maintenance.
pub struct SqliteStateBackend {
    options: SqliteBackendOptions,
    write_conn: Mutex<Connection>,
    reader: SqliteStateReader,
    significant_dirty: AtomicBool,
}

impl SqliteStateBackend {
    /// Open (or initialize) a custom/standalone SQLite database at `db_path` without backups.
    #[cfg(any(test, feature = "test-support"))]
    pub fn open(db_path: impl AsRef<Path>) -> Result<Self, AcddError> {
        Self::open_inner(db_path.as_ref())
    }

    #[cfg(any(test, feature = "test-support"))]
    fn open_inner(db_path: &Path) -> Result<Self, AcddError> {
        Self::open_with_options(SqliteBackendOptions::custom(db_path))
    }

    /// Open (or initialize/restore) a SQLite state backend with full backup and reconciliation options
    /// (gated on `test` / `test-support` so production callers use `StateEngine`-wired reconciliation).
    #[cfg(any(test, feature = "test-support"))]
    pub fn open_with_options(options: SqliteBackendOptions) -> Result<Self, AcddError> {
        Self::open_with_reconciler(options, |_| Ok(Vec::new()))
    }

    /// Open (or initialize/restore) a SQLite state backend, invoking `reconciler` if backup
    /// restoration occurs so higher-level lifecycle logic stays outside `store/sqlite`.
    pub(crate) fn open_with_reconciler<F>(
        options: SqliteBackendOptions,
        reconciler: F,
    ) -> Result<Self, AcddError>
    where
        F: FnOnce(&[backup::RestoredActiveRun]) -> Result<Vec<RunTombstoneRecord>, AcddError>,
    {
        let confined_path = confined_database_create_path(&options.db_path).map_err(|err| {
            AcddError::new(
                ErrorCode::StorageError,
                format!(
                    "database confinement check failed for '{}': {err}",
                    options.db_path.display()
                ),
            )
        })?;

        if !options.is_custom_db {
            if let Some(ref backup_dir) = options.backup_dir {
                backup::restore_from_backup_if_missing(&confined_path, backup_dir, reconciler)?;
            }
        }

        let parent = confined_path.parent().ok_or_else(|| {
            AcddError::new(
                ErrorCode::StorageError,
                format!(
                    "database path '{}' has no parent directory",
                    options.db_path.display()
                ),
            )
        })?;
        ensure_confined_dir_all(parent, parent).map_err(|err| {
            AcddError::new(
                ErrorCode::StorageError,
                format!(
                    "failed to prepare confined database directory '{}': {err}",
                    parent.display()
                ),
            )
        })?;

        let mut conn = Connection::open_with_flags(
            &confined_path,
            OpenFlags::SQLITE_OPEN_READ_WRITE
                | OpenFlags::SQLITE_OPEN_CREATE
                | OpenFlags::SQLITE_OPEN_NOFOLLOW,
        )
        .map_err(|err| {
            AcddError::new(
                ErrorCode::StorageError,
                format!(
                    "failed to open SQLite state database '{}': {err}",
                    confined_path.display()
                ),
            )
        })?;

        conn.busy_timeout(std::time::Duration::from_millis(
            acdd_core::contracts::limits::sqlite::STATE_BUSY_TIMEOUT_MS,
        ))
        .and_then(|()| conn.execute_batch("PRAGMA trusted_schema = OFF; PRAGMA foreign_keys = ON;"))
        .map_err(|err| {
            AcddError::new(
                ErrorCode::StorageError,
                format!("failed to configure writer SQLite connection pragmas: {err}"),
            )
        })?;
        enforce_private_permissions(&confined_path)?;

        migrations::ensure_schema(&mut conn)?;

        conn.execute_batch(
            "PRAGMA journal_mode = WAL;
             PRAGMA synchronous = NORMAL;",
        )
        .map_err(|err| {
            AcddError::new(
                ErrorCode::StorageError,
                format!("failed to configure writer SQLite WAL pragmas: {err}"),
            )
        })?;

        let reader = SqliteStateReader::new(confined_path.clone());
        let mut opts = options;
        opts.db_path = confined_path;

        Ok(Self {
            options: opts,
            write_conn: Mutex::new(conn),
            reader,
            significant_dirty: AtomicBool::new(false),
        })
    }

    /// Return the canonical confined path of `state.sqlite`.
    #[cfg(any(test, feature = "test-support"))]
    pub fn db_path(&self) -> &Path {
        &self.options.db_path
    }

    /// Return current `_sqlite_meta` counters (`schema_version`, `write_seq`, `last_backup_seq`).
    #[cfg(any(test, feature = "test-support"))]
    pub fn read_meta(&self) -> Result<migrations::SqliteMeta, AcddError> {
        let guard = self.write_conn.lock().map_err(|_| {
            AcddError::new(
                ErrorCode::BackendConflict,
                "SQLite write connection mutex poisoned",
            )
        })?;
        migrations::read_meta(&guard)
    }

    /// Execute a read-only SQLite closure against a fresh `SQLITE_OPEN_READ_ONLY` reader connection.
    #[cfg(any(test, feature = "test-support"))]
    pub fn inspect_read_only<T>(
        &self,
        f: impl FnOnce(&Connection) -> Result<T, AcddError>,
    ) -> Result<T, AcddError> {
        let Some((conn, _)) = open_read_only_if_exists(&self.options.db_path)? else {
            return Err(AcddError::new(
                ErrorCode::BackendConflict,
                format!(
                    "state database '{}' does not exist",
                    self.options.db_path.display()
                ),
            ));
        };
        f(&conn)
    }

    /// Execute a read-only closure against the writer connection (e.g., to inspect WAL pragmas).
    #[cfg(any(test, feature = "test-support"))]
    pub fn inspect_writer<T>(
        &self,
        f: impl FnOnce(&Connection) -> Result<T, AcddError>,
    ) -> Result<T, AcddError> {
        let guard = self.write_conn.lock().map_err(|_| {
            AcddError::new(
                ErrorCode::BackendConflict,
                "SQLite write connection mutex poisoned",
            )
        })?;
        f(&guard)
    }
}

/// Open an existing `state.sqlite` strictly read-only for `test-support` integration tests.
#[cfg(any(test, feature = "test-support"))]
pub fn open_read_only_with_version(db_path: &Path) -> Result<Option<(Connection, u32)>, AcddError> {
    open_read_only_if_exists(db_path)
}

/// Probes the exclusive waiter-registration writer for `test-support` integration tests.
#[cfg(all(unix, any(test, feature = "test-support")))]
pub fn write_exclusive_registration(dir: &Path, final_name: &str, bytes: &[u8]) -> Option<PathBuf> {
    notify::write_exclusive_registration(dir, final_name, bytes)
}

/// Load a run graph snapshot from a read-only SQLite connection at an explicit `schema_version`.
#[cfg(any(test, feature = "test-support"))]
pub fn load_run_graph_with_version(
    conn: &Connection,
    run_id: &RunId,
    schema_version: u32,
) -> Result<Option<RunGraphSnapshot>, AcddError> {
    reader::load_run_graph_with_version(conn, run_id, schema_version)
}

crate::store::impl_state_reader_delegate!(SqliteStateBackend, |s| s.reader);

impl StateBackend for SqliteStateBackend {
    fn write_seq(&self) -> Result<u64, AcddError> {
        let guard = self.write_conn.lock().map_err(|_| {
            AcddError::new(
                ErrorCode::BackendConflict,
                "SQLite write connection mutex poisoned",
            )
        })?;
        migrations::read_meta(&guard).map(|m| m.write_seq)
    }

    fn exec_tx_dyn(
        &self,
        f: &mut dyn FnMut(&mut dyn StateTx) -> Result<(), AcddError>,
    ) -> Result<(), AcddError> {
        let mut guard = self.write_conn.lock().map_err(|_| {
            AcddError::new(
                ErrorCode::BackendConflict,
                "SQLite write connection mutex poisoned",
            )
        })?;
        let (significant, summary) = with_immediate_tx(
            &mut guard,
            "failed to execute SQLite IMMEDIATE transaction",
            |sql_tx| {
                let mut wrapper = tx_ops::SqliteTx::new(sql_tx);
                f(&mut wrapper)?;
                Ok((
                    wrapper.is_significant_dirty(),
                    wrapper.take_commit_summary(),
                ))
            },
        )?;

        if significant {
            self.significant_dirty.store(true, Ordering::Release);
        }
        notify::notify_disk_waiters(&self.reader.db_path, &summary);

        Ok(())
    }

    fn after_commit_maintenance(&self) -> Result<(), AcddError> {
        if self.options.is_custom_db {
            return Ok(());
        }
        let Some(ref backup_dir) = self.options.backup_dir else {
            return Ok(());
        };
        if !self.significant_dirty.load(Ordering::Acquire) {
            return Ok(());
        }

        let mut guard = self.write_conn.lock().map_err(|_| {
            AcddError::new(
                ErrorCode::BackendConflict,
                "SQLite write connection mutex poisoned",
            )
        })?;
        backup::perform_backup_if_needed(&mut guard, backup_dir, true)?;
        self.significant_dirty.store(false, Ordering::Release);
        Ok(())
    }
}

#[cfg(any(test, feature = "test-support"))]
struct QueryOnlyGuard<'a>(&'a Connection);

#[cfg(any(test, feature = "test-support"))]
impl Drop for QueryOnlyGuard<'_> {
    fn drop(&mut self) {
        #[expect(clippy::let_underscore_must_use, reason = "Drop cannot propagate")]
        let _ = self.0.execute_batch("PRAGMA query_only = OFF;");
    }
}

/// Shared `:memory:` SQLite connection wrapper keeping all `rusqlite` imports confined to `store/sqlite/`.
#[cfg(any(test, feature = "test-support"))]
pub(crate) struct InMemorySqliteStore {
    conn: Mutex<Connection>,
    notifier: Arc<notify::InProcessNotifier>,
}

#[cfg(any(test, feature = "test-support"))]
impl InMemorySqliteStore {
    pub(crate) fn new() -> Result<Self, AcddError> {
        let mut conn = Connection::open_in_memory().map_err(|err| {
            AcddError::new(
                ErrorCode::StorageError,
                format!("failed to open in-memory SQLite database: {err}"),
            )
        })?;
        conn.busy_timeout(std::time::Duration::from_millis(
            acdd_core::contracts::limits::sqlite::STATE_BUSY_TIMEOUT_MS,
        ))
        .and_then(|()| conn.execute_batch("PRAGMA trusted_schema = OFF; PRAGMA foreign_keys = ON;"))
        .map_err(|err| {
            AcddError::new(
                ErrorCode::StorageError,
                format!("failed to configure in-memory SQLite pragmas: {err}"),
            )
        })?;
        migrations::ensure_schema(&mut conn)?;
        Ok(Self {
            conn: Mutex::new(conn),
            notifier: Arc::new(notify::InProcessNotifier::default()),
        })
    }

    pub(crate) fn subscribe_wait(&self, target: WaitTarget) -> Box<dyn WaitHandle + Send> {
        self.notifier.subscribe(target)
    }

    pub(crate) fn wait_for_change(&self, timeout: Duration) -> bool {
        self.subscribe_wait(WaitTarget::AnyStateChange)
            .wait(timeout)
    }

    pub(crate) fn with_reader<T>(
        &self,
        f: impl FnOnce(&Connection) -> Result<T, AcddError>,
    ) -> Result<T, AcddError> {
        let guard = self.conn.lock().map_err(|_| {
            AcddError::new(
                ErrorCode::BackendConflict,
                "in-memory SQLite mutex poisoned",
            )
        })?;
        guard
            .execute_batch("PRAGMA query_only = ON;")
            .map_err(|err| {
                AcddError::new(
                    ErrorCode::StorageError,
                    format!("failed to set PRAGMA query_only = ON: {err}"),
                )
            })?;
        let _reset = QueryOnlyGuard(&guard);
        f(&guard)
    }

    pub(crate) fn exec_tx_dyn(
        &self,
        f: &mut dyn FnMut(&mut dyn StateTx) -> Result<(), AcddError>,
    ) -> Result<(), AcddError> {
        let mut guard = self.conn.lock().map_err(|_| {
            AcddError::new(
                ErrorCode::BackendConflict,
                "in-memory SQLite mutex poisoned",
            )
        })?;
        let summary = with_immediate_tx(
            &mut guard,
            "failed to execute in-memory SQLite transaction",
            |sql_tx| {
                let mut wrapper = tx_ops::SqliteTx::new(sql_tx);
                f(&mut wrapper)?;
                Ok(wrapper.take_commit_summary())
            },
        )?;
        self.notifier.notify(&summary);
        Ok(())
    }

    pub(crate) fn read_meta(&self) -> Result<migrations::SqliteMeta, AcddError> {
        let guard = self.conn.lock().map_err(|_| {
            AcddError::new(
                ErrorCode::BackendConflict,
                "in-memory SQLite mutex poisoned",
            )
        })?;
        migrations::read_meta(&guard)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sqlite_hardening_sets_trusted_schema_off_and_storage_error() {
        let store = InMemorySqliteStore::new().expect("open InMemorySqliteStore");
        let trusted: i64 = store
            .with_reader(|c| {
                c.query_row("PRAGMA trusted_schema", [], |r| r.get(0))
                    .map_err(|e| AcddError::new(ErrorCode::StorageError, e.to_string()))
            })
            .expect("trusted_schema pragma");
        assert_eq!(trusted, 0);

        let err = store
            .with_reader(|c| {
                c.query_row("SELECT * FROM nonexistent_table", [], |r| {
                    r.get::<_, i64>(0)
                })
                .map_err(|e| row_decode::map_sql_err(e, "corrupt probe"))
            })
            .expect_err("missing table must return StorageError");
        assert_eq!(err.code, ErrorCode::StorageError);
    }
}
