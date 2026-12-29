//! SQLite write-transaction helpers for CAS preconditions, node patches, and row inserts.

use crate::types::{
    BlackboardRecord, GateArtifactRecord, GateNodeRecord, NodeStatusPatch, PatchField,
    StoragePreconditions, SubtaskRecord,
};
use acdd_core::contracts::ids::RunId;
use acdd_core::errors::{AcddError, ErrorCode};
use rusqlite::{params, OptionalExtension, Transaction};
use std::collections::HashSet;

/// Active SQLite write transaction implementing `StateTx`.
pub(crate) struct SqliteTx<'conn> {
    pub(super) conn: &'conn Transaction<'conn>,
    pub(super) significant_dirty: bool,
    pub(super) committed_blackboard: Vec<BlackboardRecord>,
}

impl<'conn> SqliteTx<'conn> {
    pub(crate) fn new(conn: &'conn Transaction<'conn>) -> Self {
        Self {
            conn,
            significant_dirty: false,
            committed_blackboard: Vec::new(),
        }
    }

    pub(crate) fn is_significant_dirty(&self) -> bool {
        self.significant_dirty
    }

    pub(crate) fn take_commit_summary(&mut self) -> super::notify::CommitSummary {
        super::notify::CommitSummary {
            blackboard: std::mem::take(&mut self.committed_blackboard),
        }
    }
}

pub(super) fn map_write_err(err: rusqlite::Error, context: &str) -> AcddError {
    if let rusqlite::Error::SqliteFailure(sqlite_err, _) = &err {
        match sqlite_err.code {
            rusqlite::ErrorCode::DatabaseBusy | rusqlite::ErrorCode::DatabaseLocked => {
                return AcddError::new(
                    ErrorCode::BackendConflict,
                    format!("{context}: SQLite busy/locked: {err}"),
                );
            }
            rusqlite::ErrorCode::ConstraintViolation => {
                if matches!(
                    sqlite_err.extended_code,
                    rusqlite::ffi::SQLITE_CONSTRAINT_UNIQUE
                        | rusqlite::ffi::SQLITE_CONSTRAINT_PRIMARYKEY
                ) {
                    return AcddError::new(
                        ErrorCode::BackendConflict,
                        format!("{context}: uniqueness conflict: {err}"),
                    );
                }
                return AcddError::new(
                    ErrorCode::StorageError,
                    format!("{context}: constraint violation: {err}"),
                );
            }
            _ => {}
        }
    }
    AcddError::new(ErrorCode::StorageError, format!("{context}: {err}"))
}

pub(super) fn serialize_json<T: serde::Serialize + ?Sized>(
    val: &T,
    field: &str,
) -> Result<String, AcddError> {
    serde_json::to_string(val).map_err(|err| {
        AcddError::new(
            ErrorCode::StorageError,
            format!("failed to serialize {field}: {err}"),
        )
    })
}

fn check_expected_node_versions(
    conn: &Transaction<'_>,
    run_id: &RunId,
    preconditions: &StoragePreconditions,
    skip_version_check_for: &HashSet<&str>,
) -> Result<(), AcddError> {
    for exp in &preconditions.expected_node_versions {
        if skip_version_check_for.contains(exp.node_id.as_str()) {
            continue;
        }
        let expected_ver = i64::try_from(exp.expected_version).map_err(|_| {
            AcddError::new(
                ErrorCode::BackendConflict,
                format!("expected_version overflow for node '{}'", exp.node_id),
            )
        })?;
        let observed: Option<i64> = conn
            .query_row(
                "SELECT node_version FROM gate_nodes WHERE run_id = ?1 AND node_id = ?2",
                params![run_id.as_str(), exp.node_id.as_str()],
                |row| row.get(0),
            )
            .optional()
            .map_err(|err| map_write_err(err, "check node_version"))?;
        match observed {
            Some(actual) if actual == expected_ver => {}
            Some(actual) => {
                return Err(AcddError::new(
                    ErrorCode::BackendConflict,
                    format!(
                        "node '{}/{}' version conflict: expected {}, observed {}",
                        run_id, exp.node_id, expected_ver, actual
                    ),
                ));
            }
            None => {
                return Err(AcddError::new(
                    ErrorCode::BackendConflict,
                    format!("node '{}/{}' does not exist", run_id, exp.node_id),
                ));
            }
        }
    }
    Ok(())
}

fn check_claim_contract_worker_preconditions(
    conn: &Transaction<'_>,
    run_id: &RunId,
    preconditions: &StoragePreconditions,
    primary_node_id: Option<&str>,
) -> Result<(), AcddError> {
    if preconditions.expected_claim_revision.is_none()
        && preconditions.expected_contract_revision.is_none()
        && preconditions.expected_worker_id.is_none()
    {
        return Ok(());
    }
    let target_node = primary_node_id
        .or_else(|| {
            preconditions
                .expected_node_versions
                .first()
                .map(|e| e.node_id.as_str())
        })
        .ok_or_else(|| {
            AcddError::new(
                ErrorCode::BackendConflict,
                "StoragePreconditions specifies claim/contract/worker check without a target node",
            )
        })?;

    let row: Option<(i64, i64, Option<String>)> = conn
        .query_row(
            "SELECT claim_revision, contract_revision, worker_id
             FROM gate_nodes
             WHERE run_id = ?1 AND node_id = ?2",
            params![run_id.as_str(), target_node],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .optional()
        .map_err(|err| map_write_err(err, "check claim/contract/worker preconditions"))?;

    let Some((actual_claim_rev, actual_contract_rev, actual_worker_id)) = row else {
        return Err(AcddError::new(
            ErrorCode::BackendConflict,
            format!("node '{run_id}/{target_node}' does not exist"),
        ));
    };

    if let Some(expected_claim_rev) = preconditions.expected_claim_revision {
        if actual_claim_rev != i64::from(expected_claim_rev) {
            return Err(AcddError::new(
                ErrorCode::BackendConflict,
                format!(
                    "node '{run_id}/{target_node}' claim_revision mismatch: expected {expected_claim_rev}, observed {actual_claim_rev}"
                ),
            ));
        }
    }
    if let Some(expected_contract_rev) = preconditions.expected_contract_revision {
        if actual_contract_rev != i64::from(expected_contract_rev) {
            return Err(AcddError::new(
                ErrorCode::BackendConflict,
                format!(
                    "node '{run_id}/{target_node}' contract_revision mismatch: expected {expected_contract_rev}, observed {actual_contract_rev}"
                ),
            ));
        }
    }
    if let Some(ref expected_worker) = preconditions.expected_worker_id {
        if actual_worker_id.as_deref() != Some(expected_worker.as_str()) {
            return Err(AcddError::new(
                ErrorCode::BackendConflict,
                format!(
                    "node '{run_id}/{target_node}' worker_id mismatch: expected '{}', observed {:?}",
                    expected_worker, actual_worker_id
                ),
            ));
        }
    }
    Ok(())
}

pub(super) fn order_nodes_parent_first(
    nodes: &[GateNodeRecord],
) -> Result<Vec<&GateNodeRecord>, AcddError> {
    let empty = HashSet::new();
    order_nodes_parent_first_with_existing(nodes, &empty)
}

pub(super) fn order_nodes_parent_first_with_existing<'a>(
    nodes: &'a [GateNodeRecord],
    existing_parents: &HashSet<String>,
) -> Result<Vec<&'a GateNodeRecord>, AcddError> {
    let mut inserted: HashSet<&str> = existing_parents.iter().map(String::as_str).collect();
    inserted.reserve(nodes.len());
    let mut remaining: Vec<&GateNodeRecord> = nodes.iter().collect();
    let mut ordered = Vec::with_capacity(nodes.len());

    while !remaining.is_empty() {
        let mut next_remaining = Vec::new();
        let mut progressed = false;
        for node in remaining {
            let ready = match node.parent_id.as_ref().map(|p| p.as_str()) {
                None => true,
                Some(pid) => inserted.contains(pid),
            };
            if ready {
                inserted.insert(node.node_id.as_str());
                ordered.push(node);
                progressed = true;
            } else {
                next_remaining.push(node);
            }
        }
        if !progressed {
            return Err(AcddError::new(
                ErrorCode::StorageError,
                "gate_nodes parent_id graph contains a cycle or missing parent",
            ));
        }
        remaining = next_remaining;
    }

    Ok(ordered)
}

struct SqlSetBuilder {
    sets: Vec<&'static str>,
    values: Vec<rusqlite::types::Value>,
}

impl SqlSetBuilder {
    fn set<V: Into<rusqlite::types::Value>>(&mut self, col: &'static str, val: Option<V>) {
        if let Some(v) = val {
            self.sets.push(col);
            self.values.push(v.into());
        }
    }

    fn set_json<T: serde::Serialize>(
        &mut self,
        col: &'static str,
        val: Option<&T>,
        field: &str,
    ) -> Result<(), AcddError> {
        if let Some(v) = val {
            self.sets.push(col);
            self.values.push(serialize_json(v, field)?.into());
        }
        Ok(())
    }
}

fn patch_str<T>(val: &PatchField<T>, f: impl Fn(&T) -> &str) -> Option<Option<String>> {
    val.to_sql_option().map(|o| o.map(|v| f(v).to_owned()))
}
impl SqliteTx<'_> {
    pub(super) fn bump_write_seq(&self) -> Result<(), AcddError> {
        let changed = self
            .conn
            .execute(
                "UPDATE _sqlite_meta SET write_seq = write_seq + 1 WHERE id = 1",
                [],
            )
            .map_err(|err| map_write_err(err, "bump write_seq"))?;
        if changed != 1 {
            return Err(AcddError::new(
                ErrorCode::StorageError,
                "_sqlite_meta metadata row missing during write_seq bump",
            ));
        }
        Ok(())
    }

    /// Runs a single-row `run_tombstones` write keyed by `run_id`; zero or several changed rows is a
    /// backend conflict carrying `(operation label, missing-row message)`.
    pub(super) fn write_one_tombstone(
        &self,
        sql: &str,
        run_id: &RunId,
        (label, missing): (&str, String),
    ) -> Result<(), AcddError> {
        let changed = self
            .conn
            .execute(sql, params![run_id.as_str()])
            .map_err(|err| map_write_err(err, label))?;
        if changed != 1 {
            return Err(AcddError::new(ErrorCode::BackendConflict, missing));
        }
        self.bump_write_seq()
    }

    pub(super) fn check_run_generation(
        &self,
        run_id: &RunId,
        expected_generation: u64,
    ) -> Result<(), AcddError> {
        let expected_i64 = i64::try_from(expected_generation).map_err(|_| {
            AcddError::new(
                ErrorCode::BackendConflict,
                format!("expected_run_generation exceeds i64::MAX: {expected_generation}"),
            )
        })?;
        let observed: Option<i64> = self
            .conn
            .query_row(
                "SELECT generation FROM runs WHERE run_id = ?1",
                params![run_id.as_str()],
                |row| row.get(0),
            )
            .optional()
            .map_err(|err| map_write_err(err, "check runs.generation"))?;
        match observed {
            Some(actual) if actual == expected_i64 => Ok(()),
            Some(actual) => Err(AcddError::new(
                ErrorCode::BackendConflict,
                format!(
                    "run '{}' generation mismatch: expected {}, observed {}",
                    run_id, expected_generation, actual
                ),
            )),
            None => Err(AcddError::new(
                ErrorCode::BackendConflict,
                format!("run '{}' does not exist", run_id),
            )),
        }
    }

    pub(super) fn check_node_preconditions(
        &self,
        run_id: &RunId,
        preconditions: &StoragePreconditions,
        primary_node_id: Option<&str>,
        skip_version_check_for: &HashSet<&str>,
    ) -> Result<(), AcddError> {
        check_expected_node_versions(self.conn, run_id, preconditions, skip_version_check_for)?;
        check_claim_contract_worker_preconditions(
            self.conn,
            run_id,
            preconditions,
            primary_node_id,
        )?;

        for pred in &preconditions.required_predecessor_trees {
            let accepted_tree: Option<Option<String>> = self
                .conn
                .query_row(
                    "SELECT accepted_tree FROM gate_nodes WHERE run_id = ?1 AND node_id = ?2",
                    params![run_id.as_str(), pred.node_id.as_str()],
                    |r| r.get(0),
                )
                .optional()
                .map_err(|err| map_write_err(err, "check required_predecessor_trees"))?;
            match accepted_tree {
                Some(Some(actual)) if actual == pred.expected_accepted_tree.as_str() => {}
                _ => {
                    return Err(AcddError::new(
                        ErrorCode::BackendConflict,
                        format!(
                            "predecessor '{}/{}' accepted_tree drifted from expected '{}'",
                            run_id, pred.node_id, pred.expected_accepted_tree
                        ),
                    ));
                }
            }
        }

        Ok(())
    }

    pub(super) fn insert_gate_node(&self, node: &GateNodeRecord) -> Result<(), AcddError> {
        let tags_json = serialize_json(&node.tags, "gate_nodes.tags_json")?;
        let invariants_json = serialize_json(&node.invariants, "gate_nodes.invariants_json")?;
        let scope_json = serialize_json(&node.scope, "gate_nodes.scope_json")?;
        let extended_scope_json =
            serialize_json(&node.extended_scope, "gate_nodes.extended_scope_json")?;
        let node_version_i64 = i64::try_from(node.node_version).map_err(|_| {
            AcddError::new(
                ErrorCode::StorageError,
                format!("node_version exceeds i64::MAX: {}", node.node_version),
            )
        })?;
        let last_context_tokens_i64 = node
            .last_context_tokens
            .map(|v| {
                i64::try_from(v).map_err(|_| {
                    AcddError::new(
                        ErrorCode::StorageError,
                        format!("last_context_tokens exceeds i64::MAX: {v}"),
                    )
                })
            })
            .transpose()?;

        self.conn
            .execute(
                "INSERT INTO gate_nodes (
            run_id, node_id, parent_id, kind, task_ref, gate_id, seq_order, status,
            node_version, isolation, attempt, cycle_count, max_attempts, claim_revision,
            contract_revision, worker_id, session_fingerprint, branch, worktree,
            baseline_commit, claim_tree, accepted_tree, accepted_definition_digest,
            tags_json, invariants_json, scope_json, extended_scope_json, active_span_id,
            last_session_id, reuse_count, last_context_tokens
        ) VALUES (
            ?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8,
            ?9, ?10, ?11, ?12, ?13, ?14,
            ?15, ?16, ?17, ?18, ?19,
            ?20, ?21, ?22, ?23,
            ?24, ?25, ?26, ?27, ?28,
            ?29, ?30, ?31
        )",
                params![
                    node.run_id.as_str(),
                    node.node_id.as_str(),
                    node.parent_id.as_ref().map(|p| p.as_str()),
                    node.kind.as_str(),
                    node.task_ref.as_ref().map(|t| t.as_str()),
                    node.gate_id.as_str(),
                    i64::from(node.seq_order),
                    node.status.as_str(),
                    node_version_i64,
                    node.isolation.as_str(),
                    i64::from(node.attempt),
                    i64::from(node.cycle_count),
                    i64::from(node.max_attempts),
                    i64::from(node.claim_revision),
                    i64::from(node.contract_revision),
                    node.worker_id.as_ref().map(|w| w.as_str()),
                    node.session_fingerprint,
                    node.branch,
                    node.worktree,
                    node.baseline_commit.as_ref().map(|c| c.as_str()),
                    node.claim_tree.as_ref().map(|t| t.as_str()),
                    node.accepted_tree.as_ref().map(|t| t.as_str()),
                    node.accepted_definition_digest,
                    tags_json,
                    invariants_json,
                    scope_json,
                    extended_scope_json,
                    node.active_span_id.map(|s| s.to_string()),
                    node.last_session_id.as_ref().map(|s| s.as_str()),
                    i64::from(node.reuse_count),
                    last_context_tokens_i64,
                ],
            )
            .map_err(|err| map_write_err(err, "insert gate_nodes"))?;
        Ok(())
    }

    pub(super) fn insert_artifact(&self, art: &GateArtifactRecord) -> Result<(), AcddError> {
        self.conn
            .execute(
                "INSERT INTO gate_artifacts (
            run_id, node_id, claim_revision, kind, payload_json, snapshot_commit, created_at
        ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)
        ON CONFLICT(run_id, node_id, claim_revision, kind) DO UPDATE SET
            payload_json = excluded.payload_json,
            snapshot_commit = excluded.snapshot_commit,
            created_at = excluded.created_at",
                params![
                    art.run_id.as_str(),
                    art.node_id.as_str(),
                    i64::from(art.claim_revision),
                    art.kind.as_str(),
                    art.payload_json,
                    art.snapshot_commit.as_ref().map(|c| c.as_str()),
                    art.created_at,
                ],
            )
            .map_err(|err| map_write_err(err, "insert gate_artifacts"))?;
        Ok(())
    }

    pub(super) fn upsert_subtask_row(&self, subtask: &SubtaskRecord) -> Result<(), AcddError> {
        self.conn
            .execute(
                "INSERT INTO subtasks (
            run_id, node_id, subtask_ref, seq_order, title, status, evidence, updated_at
        ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)
        ON CONFLICT(run_id, node_id, subtask_ref) DO UPDATE SET
            seq_order = excluded.seq_order,
            title = excluded.title,
            status = excluded.status,
            evidence = excluded.evidence,
            updated_at = excluded.updated_at",
                params![
                    subtask.run_id.as_str(),
                    subtask.node_id.as_str(),
                    subtask.subtask_ref.as_str(),
                    i64::from(subtask.seq_order),
                    subtask.title,
                    subtask.status.as_str(),
                    subtask.evidence,
                    subtask.updated_at,
                ],
            )
            .map_err(|err| map_write_err(err, "upsert subtasks"))?;
        Ok(())
    }

    pub(super) fn insert_blackboard_row(
        &self,
        item: &BlackboardRecord,
    ) -> Result<BlackboardRecord, AcddError> {
        let locked_runs = self
            .conn
            .execute(
                "UPDATE runs SET generation = generation WHERE run_id = ?1",
                params![item.run_id.as_str()],
            )
            .map_err(|err| map_write_err(err, "lock run for blackboard seq"))?;
        if locked_runs != 1 {
            return Err(AcddError::new(
                ErrorCode::BackendConflict,
                format!("blackboard insert run missing: '{}'", item.run_id),
            ));
        }
        let mentions_json = serde_json::to_string(&item.mentions).map_err(|err| {
            AcddError::new(
                ErrorCode::StorageError,
                format!("failed to serialize blackboard mentions: {err}"),
            )
        })?;
        let (id, next_seq): (i64, i64) = self
            .conn
            .query_row(
                "INSERT INTO blackboard (
                    run_id, node_id, recipient_node_id, subtask_ref, gate, author, topic, status,
                    payload, created_at, mentions_json, thread_id, seq
                )
                SELECT
                    ?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8,
                    ?9, ?10, ?11, ?12,
                    COALESCE((SELECT MAX(seq) FROM blackboard WHERE run_id = ?1), 0) + 1
                FROM runs WHERE run_id = ?1
                RETURNING id, seq",
                params![
                    item.run_id.as_str(),
                    item.node_id.as_ref().map(|n| n.as_str()),
                    item.recipient_node_id.as_ref().map(|n| n.as_str()),
                    item.subtask_ref.as_ref().map(|s| s.as_str()),
                    item.gate,
                    item.author,
                    item.topic.as_str(),
                    item.status.as_str(),
                    item.payload,
                    item.created_at,
                    mentions_json,
                    item.thread_id.as_ref().map(|t| t.as_str()),
                ],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .map_err(|err| map_write_err(err, "insert blackboard"))?;
        let mut stored = item.clone();
        stored.id = Some(id);
        stored.seq = next_seq;
        Ok(stored)
    }

    pub(super) fn apply_node_patch(
        &self,
        run_id: &RunId,
        patch: &NodeStatusPatch,
        expected_version: Option<u64>,
    ) -> Result<(), AcddError> {
        let mut b = SqlSetBuilder {
            sets: vec!["status = ?", "node_version = node_version + 1"],
            values: vec![patch.new_status.as_str().to_owned().into()],
        };
        b.set("attempt = ?", patch.attempt.map(i64::from));
        b.set("cycle_count = ?", patch.cycle_count.map(i64::from));
        b.set("claim_revision = ?", patch.claim_revision.map(i64::from));
        b.set(
            "contract_revision = ?",
            patch.contract_revision.map(i64::from),
        );
        b.set("worker_id = ?", patch_str(&patch.worker_id, |w| w.as_str()));
        b.set(
            "session_fingerprint = ?",
            patch
                .session_fingerprint
                .to_sql_option()
                .map(|o| o.cloned()),
        );
        b.set(
            "branch = ?",
            patch.branch.to_sql_option().map(|o| o.cloned()),
        );
        b.set(
            "worktree = ?",
            patch.worktree.to_sql_option().map(|o| o.cloned()),
        );
        b.set(
            "baseline_commit = ?",
            patch_str(&patch.baseline_commit, |c| c.as_str()),
        );
        b.set(
            "claim_tree = ?",
            patch_str(&patch.claim_tree, |t| t.as_str()),
        );
        b.set(
            "accepted_tree = ?",
            patch_str(&patch.accepted_tree, |t| t.as_str()),
        );
        b.set(
            "accepted_definition_digest = ?",
            patch
                .accepted_definition_digest
                .to_sql_option()
                .map(|o| o.cloned()),
        );
        b.set_json("tags_json = ?", patch.tags.as_ref(), "gate_nodes.tags_json")?;
        b.set_json(
            "invariants_json = ?",
            patch.invariants.as_ref(),
            "gate_nodes.invariants_json",
        )?;
        b.set_json(
            "scope_json = ?",
            patch.scope.as_ref(),
            "gate_nodes.scope_json",
        )?;
        b.set_json(
            "extended_scope_json = ?",
            patch.extended_scope.as_ref(),
            "gate_nodes.extended_scope_json",
        )?;
        b.set(
            "active_span_id = ?",
            patch
                .active_span_id
                .to_sql_option()
                .map(|opt| opt.map(ToString::to_string)),
        );
        b.set(
            "last_session_id = ?",
            patch_str(&patch.last_session_id, |s| s.as_str()),
        );
        b.set("reuse_count = ?", patch.reuse_count.map(i64::from));
        if let Some(opt_tokens) = patch.last_context_tokens.to_sql_option() {
            let tok_i64 = opt_tokens
                .copied()
                .map(|v| {
                    i64::try_from(v).map_err(|_| {
                        AcddError::new(
                            ErrorCode::StorageError,
                            format!("last_context_tokens exceeds i64::MAX: {v}"),
                        )
                    })
                })
                .transpose()?;
            b.set("last_context_tokens = ?", Some(tok_i64));
        }
        let (sets, mut values) = (b.sets, b.values);

        let mut sql = format!(
            "UPDATE gate_nodes SET {} WHERE run_id = ? AND node_id = ?",
            sets.join(", ")
        );
        values.push(run_id.as_str().to_owned().into());
        values.push(patch.node_id.as_str().to_owned().into());

        if let Some(ver) = expected_version {
            let ver_i64 = i64::try_from(ver).map_err(|_| {
                AcddError::new(
                    ErrorCode::BackendConflict,
                    format!("expected_version overflow for node '{}'", patch.node_id),
                )
            })?;
            sql.push_str(" AND node_version = ?");
            values.push(ver_i64.into());
        }

        let changed = self
            .conn
            .execute(&sql, rusqlite::params_from_iter(values.iter()))
            .map_err(|err| map_write_err(err, "apply_node_patch"))?;
        if changed != 1 {
            return Err(AcddError::new(
                ErrorCode::BackendConflict,
                format!(
                    "CAS conflict updating gate_nodes '{}/{}'",
                    run_id, patch.node_id
                ),
            ));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn constraint_kind_is_classified_by_extended_code_not_message() {
        let conn = rusqlite::Connection::open_in_memory().unwrap();
        conn.execute_batch(
            "CREATE TABLE t(a INTEGER PRIMARY KEY, b TEXT UNIQUE, c INTEGER CHECK (c > 0));
             INSERT INTO t VALUES (1, 'x', 1);",
        )
        .unwrap();
        for (sql, expected) in [
            (
                "INSERT INTO t VALUES (2, 'x', 1)",
                ErrorCode::BackendConflict,
            ),
            (
                "INSERT INTO t VALUES (1, 'y', 1)",
                ErrorCode::BackendConflict,
            ),
            ("INSERT INTO t VALUES (3, 'z', 0)", ErrorCode::StorageError),
        ] {
            let err = conn.execute(sql, []).unwrap_err();
            assert_eq!(map_write_err(err, "insert").code, expected, "{sql}");
        }
    }
}
