//! Atomic SQLite backup (`state.bak.sqlite`) under `backup.lock` and pure SQLite
//! restore persistence.

use super::migrations::{ensure_schema, read_meta};
use crate::types::RunTombstoneRecord;
use acdd_core::errors::{AcddError, ErrorCode};
use acdd_core::fs::confined_dir::ConfinedDir;
use acdd_core::fs::confined_dirs::ensure_confined_dir_all;
use acdd_core::fs::database_path::{confined_database_create_path, confined_database_open_path};
use acdd_core::platform::lock::{acquire_ranked, LockRank};
use rusqlite::{params, Connection, OpenFlags};
use std::collections::BTreeMap;
use std::fs;
use std::io::ErrorKind;
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

static BACKUP_NONCE: AtomicU64 = AtomicU64::new(0);

fn ensure_confined_dir(dir: &Path) -> Result<ConfinedDir, AcddError> {
    let absolute = if dir.is_absolute() {
        dir.to_path_buf()
    } else {
        std::env::current_dir()
            .map_err(|err| AcddError::new(ErrorCode::StorageError, err.to_string()))?
            .join(dir)
    };
    ensure_confined_dir_all(&absolute, &absolute).map_err(|err| {
        AcddError::new(
            ErrorCode::StorageError,
            format!(
                "failed to prepare confined database directory '{}': {err}",
                dir.display()
            ),
        )
    })?;
    ConfinedDir::open(&absolute).map_err(|err| {
        AcddError::new(
            ErrorCode::StorageError,
            format!(
                "failed to open confined database directory '{}': {err}",
                dir.display()
            ),
        )
    })
}

fn acquire_backup_lock(
    dir: &ConfinedDir,
) -> Result<acdd_core::platform::lock::FileLockGuard, AcddError> {
    let lock_path = dir.lock_file("backup.lock").map_err(|err| {
        AcddError::new(
            ErrorCode::BackendConflict,
            format!("invalid backup.lock path: {err}"),
        )
    })?;
    acquire_ranked(
        LockRank::Backup,
        &lock_path,
        Duration::from_millis(acdd_core::contracts::limits::sqlite::STATE_BUSY_TIMEOUT_MS),
        Duration::from_millis(25),
    )
    .map_err(|err| {
        AcddError::new(
            ErrorCode::BackendConflict,
            format!(
                "failed to acquire backup.lock '{}': {err}",
                lock_path.display()
            ),
        )
    })
}

/// Perform an atomic `rusqlite::backup` to `<backup_dir>/state.bak.sqlite` under `backup.lock`
/// when `significant_dirty` is set and `write_seq > last_backup_seq`.
///
/// MUST be invoked after releasing `<git_common_dir>/acdd/repo.lock`.
pub(crate) fn perform_backup_if_needed(
    conn: &mut Connection,
    backup_dir: &Path,
    significant_dirty: bool,
) -> Result<bool, AcddError> {
    if !significant_dirty {
        return Ok(false);
    }

    let meta = read_meta(conn)?;
    if meta.write_seq <= meta.last_backup_seq {
        return Ok(false);
    }

    let backup_confined = ensure_confined_dir(backup_dir)?;
    let _lock = acquire_backup_lock(&backup_confined)?;

    // Re-read metadata under backup.lock before writing backup.
    let meta = read_meta(conn)?;
    if meta.write_seq <= meta.last_backup_seq {
        return Ok(false);
    }

    let backup_path = backup_dir.join("state.bak.sqlite");
    let confined_dst = confined_database_create_path(&backup_path).map_err(|err| {
        AcddError::new(
            ErrorCode::StorageError,
            format!("invalid backup path '{}': {err}", backup_path.display()),
        )
    })?;

    let nonce = BACKUP_NONCE.fetch_add(1, Ordering::Relaxed);
    let tmp_path = backup_dir.join(format!(
        "state.bak.sqlite.{}.{}.tmp",
        std::process::id(),
        nonce
    ));
    let confined_tmp = confined_database_create_path(&tmp_path).map_err(|err| {
        AcddError::new(
            ErrorCode::StorageError,
            format!(
                "invalid temporary backup path '{}': {err}",
                tmp_path.display()
            ),
        )
    })?;

    let backup_res = (|| -> Result<(), AcddError> {
        {
            let mut dst_conn = Connection::open_with_flags(
                &confined_tmp,
                OpenFlags::SQLITE_OPEN_READ_WRITE
                    | OpenFlags::SQLITE_OPEN_CREATE
                    | OpenFlags::SQLITE_OPEN_NOFOLLOW,
            )
            .map_err(|err| {
                AcddError::new(
                    ErrorCode::BackendConflict,
                    format!(
                        "failed to open backup target '{}': {err}",
                        confined_tmp.display()
                    ),
                )
            })?;
            super::enforce_private_permissions(&confined_tmp)?;
            {
                let backup = rusqlite::backup::Backup::new(conn, &mut dst_conn).map_err(|err| {
                    AcddError::new(
                        ErrorCode::BackendConflict,
                        format!("failed to initialize SQLite backup: {err}"),
                    )
                })?;
                backup
                    .run_to_completion(256, Duration::from_millis(5), None)
                    .map_err(|err| {
                        AcddError::new(
                            ErrorCode::BackendConflict,
                            format!("failed to run SQLite backup to completion: {err}"),
                        )
                    })?;
            }
            dst_conn
                .execute_batch("PRAGMA trusted_schema = OFF; PRAGMA journal_mode = DELETE;")
                .map_err(|err| {
                    AcddError::new(
                        ErrorCode::BackendConflict,
                        format!("failed to finalize backup journal mode: {err}"),
                    )
                })?;
        }

        fs::rename(&confined_tmp, &confined_dst).map_err(|err| {
            AcddError::new(
                ErrorCode::BackendConflict,
                format!(
                    "failed to atomically rename backup '{}' -> '{}': {err}",
                    confined_tmp.display(),
                    confined_dst.display()
                ),
            )
        })?;
        Ok(())
    })();

    if backup_res.is_err() {
        #[expect(clippy::let_underscore_must_use, reason = "error-path cleanup")]
        let _ = fs::remove_file(&confined_tmp);
    }
    backup_res?;

    let write_seq_i64 = i64::try_from(meta.write_seq).map_err(|_| {
        AcddError::new(
            ErrorCode::StorageError,
            format!("write_seq exceeds i64::MAX: {}", meta.write_seq),
        )
    })?;
    conn.execute(
        "UPDATE _sqlite_meta SET last_backup_seq = ?1 WHERE id = 1",
        params![write_seq_i64],
    )
    .map_err(|err| {
        AcddError::new(
            ErrorCode::BackendConflict,
            format!("failed to update last_backup_seq: {err}"),
        )
    })?;

    Ok(true)
}

/// Restore `db_path` from `<backup_dir>/state.bak.sqlite` when `db_path` is missing and
/// reconcile any restored active runs through the caller-supplied `reconciler`.
pub(crate) fn restore_from_backup_if_missing<F>(
    db_path: &Path,
    backup_dir: &Path,
    reconciler: F,
) -> Result<bool, AcddError>
where
    F: FnOnce(&[RestoredActiveRun]) -> Result<Vec<RunTombstoneRecord>, AcddError>,
{
    match fs::symlink_metadata(db_path) {
        Ok(meta) if meta.file_type().is_symlink() => {
            return Err(AcddError::new(
                ErrorCode::StorageError,
                format!("database must not be a symlink: {}", db_path.display()),
            ));
        }
        Ok(_) => return Ok(false),
        Err(err) if err.kind() == ErrorKind::NotFound => {}
        Err(err) => {
            return Err(AcddError::new(
                ErrorCode::StorageError,
                format!("failed to inspect database '{}': {err}", db_path.display()),
            ));
        }
    }

    let backup_path = backup_dir.join("state.bak.sqlite");
    match fs::symlink_metadata(&backup_path) {
        Ok(meta) if meta.file_type().is_symlink() => {
            return Err(AcddError::new(
                ErrorCode::StorageError,
                format!(
                    "backup database must not be a symlink: {}",
                    backup_path.display()
                ),
            ));
        }
        Ok(_) => {}
        Err(err) if err.kind() == ErrorKind::NotFound => return Ok(false),
        Err(err) => {
            return Err(AcddError::new(
                ErrorCode::StorageError,
                format!(
                    "failed to inspect backup database '{}': {err}",
                    backup_path.display()
                ),
            ));
        }
    }

    let backup_confined = ensure_confined_dir(backup_dir)?;
    let _lock = acquire_backup_lock(&backup_confined)?;

    // Re-check after acquiring backup.lock.
    if db_path.exists() {
        return Ok(false);
    }

    let confined_backup = confined_database_open_path(&backup_path).map_err(|err| {
        AcddError::new(
            ErrorCode::StorageError,
            format!("invalid backup path '{}': {err}", backup_path.display()),
        )
    })?;

    let bak_conn = Connection::open_with_flags(
        &confined_backup,
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NOFOLLOW,
    )
    .map_err(|err| {
        AcddError::new(
            ErrorCode::StorageError,
            format!(
                "failed to open backup database '{}': {err}",
                confined_backup.display()
            ),
        )
    })?;
    bak_conn
        .busy_timeout(std::time::Duration::from_millis(
            acdd_core::contracts::limits::sqlite::STATE_BUSY_TIMEOUT_MS,
        ))
        .and_then(|()| {
            bak_conn.execute_batch(
                "PRAGMA trusted_schema = OFF; PRAGMA foreign_keys = ON; PRAGMA query_only = ON;",
            )
        })
        .map_err(|err| {
            AcddError::new(
                ErrorCode::StorageError,
                format!("failed to configure backup read connection: {err}"),
            )
        })?;

    let integrity: String = bak_conn
        .query_row("PRAGMA quick_check(1)", [], |row| row.get(0))
        .map_err(|err| {
            AcddError::new(
                ErrorCode::StorageError,
                format!("backup quick_check failed: {err}"),
            )
        })?;
    if !integrity.eq_ignore_ascii_case("ok") {
        return Err(AcddError::new(
            ErrorCode::StorageError,
            format!("backup database failed integrity check: {integrity}"),
        ));
    }
    read_meta(&bak_conn)?;

    let parent = db_path.parent().ok_or_else(|| {
        AcddError::new(
            ErrorCode::StorageError,
            format!(
                "database path '{}' has no parent directory",
                db_path.display()
            ),
        )
    })?;
    ensure_confined_dir(parent)?;
    let confined_dst = confined_database_create_path(db_path).map_err(|err| {
        AcddError::new(
            ErrorCode::StorageError,
            format!("invalid database path '{}': {err}", db_path.display()),
        )
    })?;

    let nonce = BACKUP_NONCE.fetch_add(1, Ordering::Relaxed);
    let tmp_restore = parent.join(format!(
        ".state.restore.{}.{}.sqlite.tmp",
        std::process::id(),
        nonce
    ));
    let confined_tmp = confined_database_create_path(&tmp_restore).map_err(|err| {
        AcddError::new(
            ErrorCode::StorageError,
            format!(
                "invalid temporary restore path '{}': {err}",
                tmp_restore.display()
            ),
        )
    })?;

    let restore_res = (|| -> Result<(), AcddError> {
        {
            let mut dst_conn = Connection::open_with_flags(
                &confined_tmp,
                OpenFlags::SQLITE_OPEN_READ_WRITE
                    | OpenFlags::SQLITE_OPEN_CREATE
                    | OpenFlags::SQLITE_OPEN_NOFOLLOW,
            )
            .map_err(|err| {
                AcddError::new(
                    ErrorCode::BackendConflict,
                    format!(
                        "failed to open temporary restore DB '{}': {err}",
                        confined_tmp.display()
                    ),
                )
            })?;
            super::enforce_private_permissions(&confined_tmp)?;
            {
                let backup =
                    rusqlite::backup::Backup::new(&bak_conn, &mut dst_conn).map_err(|err| {
                        AcddError::new(
                            ErrorCode::BackendConflict,
                            format!("failed to initialize restore backup copy: {err}"),
                        )
                    })?;
                backup
                    .run_to_completion(256, Duration::from_millis(5), None)
                    .map_err(|err| {
                        AcddError::new(
                            ErrorCode::BackendConflict,
                            format!("failed to copy backup database: {err}"),
                        )
                    })?;
            }

            dst_conn
                .busy_timeout(std::time::Duration::from_millis(
                    acdd_core::contracts::limits::sqlite::STATE_BUSY_TIMEOUT_MS,
                ))
                .and_then(|()| {
                    dst_conn.execute_batch("PRAGMA trusted_schema = OFF; PRAGMA foreign_keys = ON;")
                })
                .map_err(|err| {
                    AcddError::new(
                        ErrorCode::StorageError,
                        format!("failed to configure restored database: {err}"),
                    )
                })?;
            ensure_schema(&mut dst_conn)?;
            reconcile_restored_runs(&mut dst_conn, reconciler)?;
            // Ensure restored file uses rollback journal mode before atomic rename so no
            // temporary -wal/-shm sidecars remain tied to the tmp filename.
            let _: String = dst_conn
                .query_row("PRAGMA journal_mode = DELETE", [], |row| row.get(0))
                .map_err(|err| {
                    AcddError::new(
                        ErrorCode::BackendConflict,
                        format!("failed to finalize restored journal mode: {err}"),
                    )
                })?;
        }

        fs::rename(&confined_tmp, &confined_dst).map_err(|err| {
            AcddError::new(
                ErrorCode::BackendConflict,
                format!(
                    "failed to atomically rename restored DB '{}' -> '{}': {err}",
                    confined_tmp.display(),
                    confined_dst.display()
                ),
            )
        })?;
        Ok(())
    })();

    if restore_res.is_err() {
        #[expect(clippy::let_underscore_must_use, reason = "error-path cleanup")]
        let _ = fs::remove_file(&confined_tmp);
    }
    restore_res?;

    Ok(true)
}

type TaskLocation = (Option<String>, Option<String>);

/// Restored active run metadata handed off from SQLite backup restore to lifecycle reconciliation.
#[derive(Debug, Clone)]
pub(crate) struct RestoredActiveRun {
    pub run_id: acdd_core::contracts::ids::RunId,
    pub run_name: String,
    pub collection: Option<String>,
    pub workspace: String,
    pub profile_id: acdd_core::contracts::ids::ProfileId,
    pub spec_path: Option<String>,
    pub spec_id: Option<acdd_core::contracts::ids::SpecId>,
    pub is_ephemeral: bool,
    pub generation: i64,
    pub target_base: Option<String>,
    pub target_base_commit: Option<String>,
    pub branch: Option<String>,
    pub worktree: Option<String>,
    pub task_worktrees_and_branches: Vec<TaskLocation>,
}

/// Reconcile restored active runs via an injected callback and persist any returned
/// `run_tombstones` while pruning those active rows from `runs` atomically.
pub(crate) fn reconcile_restored_runs<F>(
    conn: &mut Connection,
    reconciler: F,
) -> Result<usize, AcddError>
where
    F: FnOnce(&[RestoredActiveRun]) -> Result<Vec<RunTombstoneRecord>, AcddError>,
{
    let mut task_rows_by_run: BTreeMap<String, Vec<TaskLocation>> = BTreeMap::new();
    {
        let mut stmt = conn
            .prepare(
                "SELECT run_id, worktree, branch FROM gate_nodes
                 WHERE kind IN ('container', 'task') AND task_ref IS NOT NULL AND gate_id = '__task__'",
            )
            .map_err(|err| {
                AcddError::new(
                    ErrorCode::StorageError,
                    format!("failed to query task worktrees during restore reconciliation: {err}"),
                )
            })?;
        let rows = stmt
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
            .map_err(|err| {
                AcddError::new(
                    ErrorCode::StorageError,
                    format!("failed to read task worktrees during restore reconciliation: {err}"),
                )
            })?;
        for item in rows {
            let (run_id, worktree, branch): (String, Option<String>, Option<String>) = item
                .map_err(|err| {
                    AcddError::new(
                        ErrorCode::StorageError,
                        format!(
                            "failed to decode task worktree during restore reconciliation: {err}"
                        ),
                    )
                })?;
            task_rows_by_run
                .entry(run_id)
                .or_default()
                .push((worktree, branch));
        }
    }

    let active_runs: Vec<RestoredActiveRun> = {
        let mut stmt = conn
            .prepare(
                "SELECT run_id, run_name, collection, workspace, profile_id, spec_path, spec_id,
                        is_ephemeral, generation, target_base, target_base_commit, branch, worktree
                 FROM runs",
            )
            .map_err(|err| {
                AcddError::new(
                    ErrorCode::StorageError,
                    format!("failed to query runs during restore reconciliation: {err}"),
                )
            })?;
        let rows = stmt
            .query_map([], |row| {
                let raw_run_id: String = row.get(0)?;
                let run_id = acdd_core::contracts::ids::RunId::new(&raw_run_id).map_err(|e| {
                    rusqlite::Error::FromSqlConversionFailure(
                        0,
                        rusqlite::types::Type::Text,
                        Box::new(e),
                    )
                })?;
                Ok(RestoredActiveRun {
                    task_worktrees_and_branches: task_rows_by_run
                        .remove(&raw_run_id)
                        .unwrap_or_default(),
                    run_id,
                    run_name: row.get(1)?,
                    collection: row.get(2)?,
                    workspace: row.get(3)?,
                    profile_id: row.get::<_, String>(4).and_then(|s| {
                        acdd_core::contracts::ids::ProfileId::new(s).map_err(|err| {
                            rusqlite::Error::FromSqlConversionFailure(
                                4,
                                rusqlite::types::Type::Text,
                                Box::new(err),
                            )
                        })
                    })?,
                    spec_path: row.get(5)?,
                    spec_id: row
                        .get::<_, Option<String>>(6)?
                        .map(acdd_core::contracts::ids::SpecId::new)
                        .transpose()
                        .map_err(|err| {
                            rusqlite::Error::FromSqlConversionFailure(
                                6,
                                rusqlite::types::Type::Text,
                                Box::new(err),
                            )
                        })?,
                    is_ephemeral: row.get::<_, i64>(7)? != 0,
                    generation: row.get(8)?,
                    target_base: row.get(9)?,
                    target_base_commit: row.get(10)?,
                    branch: row.get(11)?,
                    worktree: row.get(12)?,
                })
            })
            .map_err(|err| {
                AcddError::new(
                    ErrorCode::StorageError,
                    format!("failed to read runs during restore reconciliation: {err}"),
                )
            })?;
        let mut items = Vec::new();
        for row in rows {
            items.push(row.map_err(|err| {
                AcddError::new(
                    ErrorCode::StorageError,
                    format!("failed to decode run row during restore reconciliation: {err}"),
                )
            })?);
        }
        items
    };

    let tombstones = reconciler(&active_runs)?;
    if tombstones.is_empty() {
        return Ok(0);
    }

    let tx = conn
        .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
        .map_err(|err| {
            AcddError::new(
                ErrorCode::BackendConflict,
                format!("failed to start restore reconciliation transaction: {err}"),
            )
        })?;

    for tombstone in &tombstones {
        let cleanup_manifest_json =
            serde_json::to_string(&tombstone.cleanup_manifest).map_err(|err| {
                AcddError::new(
                    ErrorCode::StorageError,
                    format!("failed to serialize cleanup_manifest: {err}"),
                )
            })?;

        tx.execute(
            "INSERT OR REPLACE INTO run_tombstones (
                run_id, run_name, collection, workspace, spec_id, title, profile_id,
                is_ephemeral, generation, terminal_status, target_base, target_base_commit,
                archive_path, closed_commit, cleanup_pending, cleanup_manifest_json,
                summary_json, metrics_json, closed_at
            ) VALUES (
                ?1, ?2, ?3, ?4, ?5, ?6, ?7,
                ?8, ?9, ?10, ?11, ?12,
                ?13, ?14, ?15, ?16,
                ?17, ?18, ?19
            )",
            params![
                tombstone.run_id.as_str(),
                tombstone.run_name.as_str(),
                tombstone.collection,
                tombstone.workspace,
                tombstone.spec_id.as_ref().map(|s| s.as_str()),
                tombstone.title,
                tombstone.profile_id.as_str(),
                i64::from(tombstone.is_ephemeral),
                i64::try_from(tombstone.generation).unwrap_or(i64::MAX),
                tombstone.terminal_status.as_str(),
                tombstone.target_base,
                tombstone.target_base_commit.as_ref().map(|c| c.as_str()),
                tombstone.archive_path,
                tombstone.closed_commit.as_ref().map(|c| c.as_str()),
                i64::from(tombstone.cleanup_pending),
                cleanup_manifest_json,
                tombstone.summary_json,
                tombstone.metrics_json,
                tombstone.closed_at,
            ],
        )
        .map_err(|err| {
            AcddError::new(
                ErrorCode::BackendConflict,
                format!("failed to insert reconciled tombstone: {err}"),
            )
        })?;

        tx.execute(
            "DELETE FROM runs WHERE run_id = ?1",
            params![tombstone.run_id.as_str()],
        )
        .map_err(|err| {
            AcddError::new(
                ErrorCode::BackendConflict,
                format!(
                    "failed to prune reconciled run '{}': {err}",
                    tombstone.run_id
                ),
            )
        })?;

        tx.execute(
            "UPDATE _sqlite_meta SET write_seq = write_seq + 1 WHERE id = 1",
            [],
        )
        .map_err(|err| {
            AcddError::new(
                ErrorCode::BackendConflict,
                format!("failed to advance write_seq during reconciliation: {err}"),
            )
        })?;
    }

    tx.commit().map_err(|err| {
        AcddError::new(
            ErrorCode::BackendConflict,
            format!("failed to commit restore reconciliation transaction: {err}"),
        )
    })?;

    Ok(tombstones.len())
}
