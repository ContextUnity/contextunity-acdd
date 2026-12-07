//! Sequential SQLite schema migration runner seeded at `schema_version = 1`.

use super::schema::{CURRENT_SCHEMA_VERSION, DOMAIN_TABLES, SCHEMA_V1_SQL};
use acdd_core::errors::{AcddError, ErrorCode};
use rusqlite::{params, Connection, OptionalExtension};

/// Metadata snapshot read from SQLite-private `_sqlite_meta`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SqliteMeta {
    /// Current persisted schema version.
    pub schema_version: u32,
    /// Monotonic write sequence incremented on every `StateTx` mutation.
    pub write_seq: u64,
    /// Last `write_seq` captured into `state.bak.sqlite`.
    pub last_backup_seq: u64,
}

#[derive(Debug, Clone, Copy)]
struct MigrationStep {
    target_version: u32,
    apply: fn(&Connection) -> Result<(), AcddError>,
}

const MIGRATIONS: &[MigrationStep] = &[
    MigrationStep {
        target_version: 1,
        apply: apply_v1,
    },
    MigrationStep {
        target_version: 2,
        apply: apply_v2,
    },
    MigrationStep {
        target_version: 3,
        apply: apply_v3,
    },
    MigrationStep {
        target_version: 4,
        apply: apply_v4,
    },
    MigrationStep {
        target_version: 5,
        apply: apply_v5,
    },
    MigrationStep {
        target_version: 6,
        apply: apply_v6,
    },
];

fn apply_v1(conn: &Connection) -> Result<(), AcddError> {
    conn.execute_batch(SCHEMA_V1_SQL).map_err(|err| {
        AcddError::new(
            ErrorCode::WorkflowSchemaInvalid,
            format!("failed to initialize v1 state schema: {err}"),
        )
    })?;
    conn.execute(
        "INSERT OR IGNORE INTO _sqlite_meta (id, schema_version, write_seq, last_backup_seq)
         VALUES (1, 1, 0, 0)",
        [],
    )
    .map_err(|err| {
        AcddError::new(
            ErrorCode::WorkflowSchemaInvalid,
            format!("failed to seed _sqlite_meta: {err}"),
        )
    })?;
    Ok(())
}

fn table_has_column(
    conn: &Connection,
    table: &str,
    col_name: &str,
    step_label: &str,
) -> Result<bool, AcddError> {
    let pragma = match table {
        "runs" => "PRAGMA table_info(runs)",
        "blackboard" => "PRAGMA table_info(blackboard)",
        "gate_nodes" => "PRAGMA table_info(gate_nodes)",
        other => {
            return Err(AcddError::new(
                ErrorCode::WorkflowSchemaInvalid,
                format!("unsupported table '{other}' in {step_label}"),
            ))
        }
    };
    let map_err = |e: rusqlite::Error| {
        AcddError::new(
            ErrorCode::WorkflowSchemaInvalid,
            format!("inspect {table} ({step_label}): {e}"),
        )
    };
    let mut stmt = conn.prepare(pragma).map_err(map_err)?;
    let rows = stmt
        .query_map([], |row| row.get::<_, String>(1))
        .map_err(map_err)?;
    for col in rows {
        if col.map_err(map_err)? == col_name {
            return Ok(true);
        }
    }
    Ok(false)
}

fn runs_has_column(conn: &Connection, col_name: &str, step_label: &str) -> Result<bool, AcddError> {
    table_has_column(conn, "runs", col_name, step_label)
}

fn apply_v2(conn: &Connection) -> Result<(), AcddError> {
    if !runs_has_column(conn, "spec_id", "v2")? {
        conn.execute("ALTER TABLE runs ADD COLUMN spec_id TEXT", [])
            .map_err(|err| {
                AcddError::new(
                    ErrorCode::WorkflowSchemaInvalid,
                    format!("failed to apply v2 migration (runs.spec_id): {err}"),
                )
            })?;
    }
    Ok(())
}

fn apply_v3(conn: &Connection) -> Result<(), AcddError> {
    if !runs_has_column(conn, "attached_specs_json", "v3")? {
        conn.execute(
            "ALTER TABLE runs ADD COLUMN attached_specs_json TEXT NOT NULL DEFAULT '[]' CHECK (json_valid(attached_specs_json))",
            [],
        )
        .map_err(|err| {
            AcddError::new(
                ErrorCode::WorkflowSchemaInvalid,
                format!("failed to apply v3 migration (runs.attached_specs_json): {err}"),
            )
        })?;
    }
    Ok(())
}

fn apply_v4(conn: &Connection) -> Result<(), AcddError> {
    const V4_COLUMNS: &[(&str, &str, &str)] = &[
        ("blackboard", "mentions_json", "ALTER TABLE blackboard ADD COLUMN mentions_json TEXT NOT NULL DEFAULT '[]' CHECK (json_valid(mentions_json))"),
        ("blackboard", "thread_id", "ALTER TABLE blackboard ADD COLUMN thread_id TEXT"),
        ("blackboard", "seq", "ALTER TABLE blackboard ADD COLUMN seq BIGINT NOT NULL DEFAULT 0 CHECK (seq >= 0)"),
        ("gate_nodes", "last_session_id", "ALTER TABLE gate_nodes ADD COLUMN last_session_id TEXT"),
        ("gate_nodes", "reuse_count", "ALTER TABLE gate_nodes ADD COLUMN reuse_count INTEGER NOT NULL DEFAULT 0 CHECK (reuse_count >= 0)"),
        ("gate_nodes", "last_context_tokens", "ALTER TABLE gate_nodes ADD COLUMN last_context_tokens BIGINT CHECK (last_context_tokens IS NULL OR last_context_tokens >= 0)"),
    ];
    for (table, col, ddl) in V4_COLUMNS {
        if !table_has_column(conn, table, col, "v4")? {
            conn.execute(ddl, []).map_err(|e| {
                AcddError::new(
                    ErrorCode::WorkflowSchemaInvalid,
                    format!("v4 {table}.{col}: {e}"),
                )
            })?;
        }
    }
    conn.execute_batch(
        "UPDATE blackboard SET seq = id WHERE seq = 0;
         CREATE INDEX IF NOT EXISTS idx_blackboard_run_seq ON blackboard(run_id, seq);
         CREATE INDEX IF NOT EXISTS idx_blackboard_run_thread_seq ON blackboard(run_id, thread_id, seq);",
    )
    .map_err(|e| AcddError::new(ErrorCode::WorkflowSchemaInvalid, format!("v4 blackboard indexes: {e}")))?;
    Ok(())
}

fn apply_v5(conn: &Connection) -> Result<(), AcddError> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS swarm_inputs (
            run_id TEXT NOT NULL REFERENCES runs(run_id) ON DELETE CASCADE,
            node_id TEXT NOT NULL DEFAULT '',
            inputs_json TEXT CHECK (inputs_json IS NULL OR json_valid(inputs_json)),
            event_json TEXT CHECK (event_json IS NULL OR json_valid(event_json)),
            supervisor_interventions INTEGER NOT NULL DEFAULT 0 CHECK (supervisor_interventions >= 0),
            PRIMARY KEY (run_id, node_id)
        );",
    )
    .map_err(|e| AcddError::new(ErrorCode::WorkflowSchemaInvalid, format!("v5 swarm_inputs: {e}")))?;
    Ok(())
}

fn apply_v6(conn: &Connection) -> Result<(), AcddError> {
    conn.execute_batch(
        "CREATE TABLE gate_nodes_v6 (
            run_id TEXT NOT NULL REFERENCES runs(run_id) ON DELETE CASCADE,
            node_id TEXT NOT NULL,
            parent_id TEXT,
            kind TEXT NOT NULL CHECK (kind IN ('container', 'gate')),
            task_ref TEXT,
            gate_id TEXT NOT NULL,
            seq_order INTEGER NOT NULL CHECK (seq_order >= 0),
            status TEXT NOT NULL CHECK (status IN ('pending', 'ready', 'in_progress', 'completed', 'stale', 'escalated', 'cancelled')),
            node_version BIGINT NOT NULL DEFAULT 1 CHECK (node_version >= 1),
            isolation TEXT NOT NULL CHECK (isolation IN ('in_place', 'worktree')),
            attempt INTEGER NOT NULL DEFAULT 0 CHECK (attempt >= 0),
            cycle_count INTEGER NOT NULL DEFAULT 0 CHECK (cycle_count >= 0),
            max_attempts INTEGER NOT NULL DEFAULT 3 CHECK (max_attempts >= 1),
            claim_revision INTEGER NOT NULL DEFAULT 0 CHECK (claim_revision >= 0),
            contract_revision INTEGER NOT NULL DEFAULT 1 CHECK (contract_revision >= 1),
            worker_id TEXT,
            session_fingerprint TEXT,
            branch TEXT,
            worktree TEXT,
            baseline_commit TEXT,
            claim_tree TEXT,
            accepted_tree TEXT,
            accepted_definition_digest TEXT,
            tags_json TEXT NOT NULL DEFAULT '[\"default\"]' CHECK (json_valid(tags_json)),
            invariants_json TEXT NOT NULL DEFAULT '{\"applicable\":[],\"verified\":[]}' CHECK (json_valid(invariants_json)),
            scope_json TEXT NOT NULL DEFAULT '[]' CHECK (json_valid(scope_json)),
            extended_scope_json TEXT NOT NULL DEFAULT '[]' CHECK (json_valid(extended_scope_json)),
            active_span_id TEXT,
            last_session_id TEXT,
            reuse_count INTEGER NOT NULL DEFAULT 0 CHECK (reuse_count >= 0),
            last_context_tokens BIGINT CHECK (last_context_tokens IS NULL OR last_context_tokens >= 0),
            PRIMARY KEY (run_id, node_id),
            FOREIGN KEY (run_id, parent_id) REFERENCES gate_nodes(run_id, node_id) ON DELETE CASCADE,
            CHECK (gate_id != '__task__' OR (kind = 'container' AND task_ref IS NOT NULL))
        );
        INSERT INTO gate_nodes_v6 (
            run_id, node_id, parent_id, kind, task_ref, gate_id, seq_order, status,
            node_version, isolation, attempt, cycle_count, max_attempts,
            claim_revision, contract_revision, worker_id, session_fingerprint,
            branch, worktree, baseline_commit, claim_tree, accepted_tree,
            accepted_definition_digest, tags_json, invariants_json, scope_json,
            extended_scope_json, active_span_id, last_session_id, reuse_count,
            last_context_tokens
        )
        SELECT
            run_id, node_id, parent_id,
            CASE kind
                WHEN 'task' THEN 'container'
                WHEN 'root_gate' THEN 'gate'
                WHEN 'task_gate' THEN 'gate'
                ELSE kind
            END,
            task_ref, gate_id, seq_order, status,
            node_version, isolation, attempt, cycle_count, max_attempts,
            claim_revision, contract_revision, worker_id, session_fingerprint,
            branch, worktree, baseline_commit, claim_tree, accepted_tree,
            accepted_definition_digest, tags_json, invariants_json, scope_json,
            extended_scope_json, active_span_id, last_session_id, reuse_count,
            last_context_tokens
        FROM gate_nodes;
        DROP TABLE gate_nodes;
        ALTER TABLE gate_nodes_v6 RENAME TO gate_nodes;
        CREATE UNIQUE INDEX IF NOT EXISTS uq_gate_nodes_task
            ON gate_nodes(run_id, task_ref)
            WHERE kind = 'container' AND task_ref IS NOT NULL AND gate_id = '__task__';
        CREATE INDEX IF NOT EXISTS idx_gate_nodes_parent
            ON gate_nodes(run_id, parent_id);
        CREATE INDEX IF NOT EXISTS idx_gate_nodes_status_seq
            ON gate_nodes(run_id, status, seq_order);
        CREATE INDEX IF NOT EXISTS idx_gate_nodes_worktree_status
            ON gate_nodes(worktree, status) WHERE worktree IS NOT NULL;",
    )
    .map_err(|e| AcddError::new(ErrorCode::WorkflowSchemaInvalid, format!("v6 gate_nodes: {e}")))?;

    let fk_violation: Option<(String, i64, String, i64)> = conn
        .query_row("PRAGMA foreign_key_check", [], |row| {
            Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?))
        })
        .optional()
        .map_err(|e| {
            AcddError::new(
                ErrorCode::WorkflowSchemaInvalid,
                format!("v6 PRAGMA foreign_key_check: {e}"),
            )
        })?;
    if let Some((table, rowid, parent, fkid)) = fk_violation {
        return Err(AcddError::new(
            ErrorCode::WorkflowSchemaInvalid,
            format!(
                "v6 foreign_key_check failed on table '{table}' rowid={rowid} parent='{parent}' fkid={fkid}"
            ),
        ));
    }
    Ok(())
}

/// Validate SQLite `PRAGMA user_version` against `CURRENT_SCHEMA_VERSION` without mutating the DB.
pub(crate) fn validate_user_version(conn: &Connection) -> Result<(), AcddError> {
    let raw: i64 = conn
        .query_row("PRAGMA user_version", [], |row| row.get(0))
        .map_err(|err| {
            AcddError::new(
                ErrorCode::BackendConflict,
                format!("failed to read SQLite PRAGMA user_version: {err}"),
            )
        })?;
    let uv = u32::try_from(raw).map_err(|_| {
        AcddError::new(
            ErrorCode::BackendConflict,
            format!("invalid negative SQLite PRAGMA user_version: {raw}"),
        )
    })?;
    if uv > CURRENT_SCHEMA_VERSION {
        return Err(AcddError::new(
            ErrorCode::BackendConflict,
            format!(
                "state database user_version {uv} is newer than supported version {CURRENT_SCHEMA_VERSION}"
            ),
        ));
    }
    Ok(())
}

/// Ensure the SQLite database has been migrated to `CURRENT_SCHEMA_VERSION`.
pub fn ensure_schema(conn: &mut Connection) -> Result<(), AcddError> {
    validate_user_version(conn)?;
    let pre_version = read_schema_version_in_conn(conn)?;
    if pre_version > CURRENT_SCHEMA_VERSION {
        return Err(AcddError::new(
            ErrorCode::BackendConflict,
            format!(
                "state database schema_version {pre_version} is newer than supported version {CURRENT_SCHEMA_VERSION}"
            ),
        ));
    }

    // `PRAGMA foreign_keys` is a silent no-op inside an active SQLite transaction.
    // Disable it in autocommit mode before `apply_v6` table rebuild and always restore it afterward.
    let fk_was_on = if pre_version < 6 {
        let enabled: i64 = conn
            .query_row("PRAGMA foreign_keys", [], |row| row.get(0))
            .map_err(|err| {
                AcddError::new(
                    ErrorCode::WorkflowSchemaInvalid,
                    format!("failed to inspect PRAGMA foreign_keys before migration: {err}"),
                )
            })?;
        if enabled != 0 {
            conn.execute_batch("PRAGMA foreign_keys = OFF;")
                .map_err(|err| {
                    AcddError::new(
                        ErrorCode::WorkflowSchemaInvalid,
                        format!("failed to disable PRAGMA foreign_keys before v6 migration: {err}"),
                    )
                })?;
            true
        } else {
            false
        }
    } else {
        false
    };

    let res = ensure_schema_in_tx(conn);
    if fk_was_on {
        let restore_res = conn.execute_batch("PRAGMA foreign_keys = ON;");
        if res.is_ok() {
            restore_res.map_err(|err| {
                AcddError::new(
                    ErrorCode::WorkflowSchemaInvalid,
                    format!("failed to restore PRAGMA foreign_keys = ON after v6 migration: {err}"),
                )
            })?;
        }
    }
    res
}

fn ensure_schema_in_tx(conn: &mut Connection) -> Result<(), AcddError> {
    let tx = conn
        .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
        .map_err(|err| {
            AcddError::new(
                ErrorCode::BackendConflict,
                format!("failed to begin schema migration transaction: {err}"),
            )
        })?;

    let mut current_version = read_schema_version_in_conn(&tx)?;
    if current_version == 0 {
        // Guard against opening an unrelated or legacy 0.5 database without migration.
        let foreign_tables: i64 = tx
            .query_row(
                "SELECT COUNT(*) FROM sqlite_schema
                 WHERE type = 'table' AND name NOT LIKE 'sqlite_%' AND name != '_sqlite_meta'",
                [],
                |row| row.get(0),
            )
            .map_err(|err| {
                AcddError::new(
                    ErrorCode::WorkflowSchemaInvalid,
                    format!("failed to inspect sqlite_schema before initialization: {err}"),
                )
            })?;
        if foreign_tables > 0 {
            return Err(AcddError::new(
                ErrorCode::ConfigMigrationRequired,
                "state database contains existing tables without _sqlite_meta; migrate or recreate state.sqlite",
            ));
        }
    }

    if current_version > CURRENT_SCHEMA_VERSION {
        return Err(AcddError::new(
            ErrorCode::WorkflowSchemaInvalid,
            format!(
                "state database schema_version {current_version} is newer than supported version {CURRENT_SCHEMA_VERSION}"
            ),
        ));
    }

    for step in MIGRATIONS {
        if current_version < step.target_version {
            (step.apply)(&tx)?;
            tx.execute(
                "UPDATE _sqlite_meta SET schema_version = ?1 WHERE id = 1",
                params![i64::from(step.target_version)],
            )
            .map_err(|err| {
                AcddError::new(
                    ErrorCode::WorkflowSchemaInvalid,
                    format!(
                        "failed to update _sqlite_meta to schema_version {}: {err}",
                        step.target_version
                    ),
                )
            })?;
            current_version = step.target_version;
        }
    }

    verify_required_tables(&tx)?;
    tx.commit().map_err(|err| {
        AcddError::new(
            ErrorCode::BackendConflict,
            format!("failed to commit schema migration transaction: {err}"),
        )
    })?;
    Ok(())
}

/// Read `_sqlite_meta` from an initialized connection.
pub fn read_meta(conn: &Connection) -> Result<SqliteMeta, AcddError> {
    conn.query_row(
        "SELECT schema_version, write_seq, last_backup_seq FROM _sqlite_meta WHERE id = 1",
        [],
        |row| {
            let schema_version: i64 = row.get(0)?;
            let write_seq: i64 = row.get(1)?;
            let last_backup_seq: i64 = row.get(2)?;
            Ok((schema_version, write_seq, last_backup_seq))
        },
    )
    .map_err(|err| {
        AcddError::new(
            ErrorCode::WorkflowSchemaInvalid,
            format!("failed to read _sqlite_meta: {err}"),
        )
    })
    .and_then(|(schema_version, write_seq, last_backup_seq)| {
        let schema_version = u32::try_from(schema_version).map_err(|_| {
            AcddError::new(
                ErrorCode::WorkflowSchemaInvalid,
                format!("invalid negative schema_version in _sqlite_meta: {schema_version}"),
            )
        })?;
        let write_seq = u64::try_from(write_seq).map_err(|_| {
            AcddError::new(
                ErrorCode::WorkflowSchemaInvalid,
                format!("invalid negative write_seq in _sqlite_meta: {write_seq}"),
            )
        })?;
        let last_backup_seq = u64::try_from(last_backup_seq).map_err(|_| {
            AcddError::new(
                ErrorCode::WorkflowSchemaInvalid,
                format!("invalid negative last_backup_seq in _sqlite_meta: {last_backup_seq}"),
            )
        })?;
        Ok(SqliteMeta {
            schema_version,
            write_seq,
            last_backup_seq,
        })
    })
}

/// Validate `_sqlite_meta.schema_version` on a read-only connection, returning the observed
/// version (`1..=CURRENT_SCHEMA_VERSION`) or failing closed on uninitialized / newer schemas.
pub(crate) fn validate_read_schema_version(conn: &Connection) -> Result<u32, AcddError> {
    validate_user_version(conn)?;
    let version = read_schema_version_in_conn(conn)?;
    if version == 0 {
        let foreign_tables: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM sqlite_schema
                 WHERE type = 'table' AND name NOT LIKE 'sqlite_%' AND name != '_sqlite_meta'",
                [],
                |row| row.get(0),
            )
            .map_err(|err| {
                AcddError::new(
                    ErrorCode::WorkflowSchemaInvalid,
                    format!("failed to inspect sqlite_schema during read-only open: {err}"),
                )
            })?;
        if foreign_tables > 0 {
            return Err(AcddError::new(
                ErrorCode::ConfigMigrationRequired,
                "state database contains existing tables without _sqlite_meta; migrate or recreate state.sqlite",
            ));
        }
        return Err(AcddError::new(
            ErrorCode::ConfigMigrationRequired,
            "state database is uninitialized (missing _sqlite_meta)",
        ));
    }
    if version > CURRENT_SCHEMA_VERSION {
        return Err(AcddError::new(
            ErrorCode::WorkflowSchemaInvalid,
            format!(
                "state database schema_version {version} is newer than supported version {CURRENT_SCHEMA_VERSION}"
            ),
        ));
    }
    Ok(version)
}

fn read_schema_version_in_conn(conn: &Connection) -> Result<u32, AcddError> {
    let has_meta: bool = conn
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM sqlite_schema WHERE type = 'table' AND name = '_sqlite_meta')",
            [],
            |row| row.get(0),
        )
        .map_err(|err| {
            AcddError::new(
                ErrorCode::WorkflowSchemaInvalid,
                format!("failed to check _sqlite_meta existence: {err}"),
            )
        })?;
    if !has_meta {
        return Ok(0);
    }
    let version: Option<i64> = conn
        .query_row(
            "SELECT schema_version FROM _sqlite_meta WHERE id = 1",
            [],
            |row| row.get(0),
        )
        .optional()
        .map_err(|err| {
            AcddError::new(
                ErrorCode::WorkflowSchemaInvalid,
                format!("failed to read schema_version from _sqlite_meta: {err}"),
            )
        })?;
    let Some(raw) = version else {
        return Err(AcddError::new(
            ErrorCode::WorkflowSchemaInvalid,
            "_sqlite_meta exists without id = 1 metadata row",
        ));
    };
    u32::try_from(raw).map_err(|_| {
        AcddError::new(
            ErrorCode::WorkflowSchemaInvalid,
            format!("invalid negative schema_version in _sqlite_meta: {raw}"),
        )
    })
}

fn verify_required_tables(conn: &Connection) -> Result<(), AcddError> {
    for table in DOMAIN_TABLES {
        let exists: bool = conn
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM sqlite_schema WHERE type = 'table' AND name = ?1)",
                params![table],
                |row| row.get(0),
            )
            .map_err(|err| {
                AcddError::new(
                    ErrorCode::WorkflowSchemaInvalid,
                    format!("failed to verify table '{table}': {err}"),
                )
            })?;
        if !exists {
            return Err(AcddError::new(
                ErrorCode::WorkflowSchemaInvalid,
                format!("state database is missing required domain table '{table}'"),
            ));
        }
    }
    Ok(())
}

/// Apply migrations up to `max_version` (inclusive) on an uninitialized database (test helper).
#[cfg(any(test, feature = "test-support"))]
pub fn migrate_up_to(conn: &mut Connection, max_version: u32) -> Result<(), AcddError> {
    let tx = conn
        .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
        .map_err(|err| AcddError::new(ErrorCode::BackendConflict, format!("tx begin: {err}")))?;
    for step in MIGRATIONS
        .iter()
        .take_while(|m| m.target_version <= max_version)
    {
        (step.apply)(&tx)?;
    }
    tx.execute(
        "UPDATE _sqlite_meta SET schema_version = ?1 WHERE id = 1",
        params![i64::from(max_version)],
    )
    .map_err(|err| {
        AcddError::new(
            ErrorCode::WorkflowSchemaInvalid,
            format!("meta update: {err}"),
        )
    })?;
    tx.commit()
        .map_err(|err| AcddError::new(ErrorCode::BackendConflict, format!("tx commit: {err}")))
}
