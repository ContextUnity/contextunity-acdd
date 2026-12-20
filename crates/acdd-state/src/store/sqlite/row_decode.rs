//! Strict SQLite row decoders and column-conversion helpers for [`super::reader`].

use crate::types::{
    ArchiveCleanupEntry, BlackboardRecord, CheckResultRecord, GateArtifactRecord, GateClaimRecord,
    GateNodeRecord, GateTraceRecord, NodeKind, RunRecord, RunTombstoneRecord, SubtaskRecord,
    TaskDependencyRecord,
};
use acdd_core::contracts::ids::{
    ActionId, CommandId, CommitOid, NodeGateId, NodeId, ProfileId, RunId, RunName, SessionId,
    SpecId, SubtaskRef, TaskRef, ThreadId, TreeOid, WorkerId,
};
use acdd_core::errors::{AcddError, ErrorCode};
use acdd_core::platform::telemetry::{SpanId, TraceId};
use rusqlite::{Connection, OptionalExtension, Row};
use serde::de::DeserializeOwned;
use std::str::FromStr;

/// Strict decoding of one SQLite row into a domain record.
pub(super) trait FromRow: Sized {
    fn from_row(row: &Row<'_>) -> Result<Self, AcddError>;
}

pub(super) fn query_opt_decoded<T>(
    conn: &Connection,
    sql: &str,
    params: impl rusqlite::Params,
    decoder: fn(&Row<'_>) -> Result<T, AcddError>,
    context: &str,
) -> Result<Option<T>, AcddError> {
    conn.query_row(sql, params, |row| Ok(decoder(row)))
        .optional()
        .map_err(|err| map_sql_err(err, context))?
        .transpose()
}

pub(super) fn collect_rows<T>(
    stmt: &mut rusqlite::Statement<'_>,
    params: impl rusqlite::Params,
    decoder: fn(&Row<'_>) -> Result<T, AcddError>,
    context: &str,
) -> Result<Vec<T>, AcddError> {
    let mapped = stmt
        .query_map(params, |row| Ok(decoder(row)))
        .map_err(|err| map_sql_err(err, context))?;
    let mut items = Vec::new();
    for item in mapped {
        let decoded = item.map_err(|err| map_sql_err(err, context))??;
        items.push(decoded);
    }
    Ok(items)
}

pub(super) fn map_sql_err(err: rusqlite::Error, context: &str) -> AcddError {
    if let rusqlite::Error::SqliteFailure(sqlite_err, _) = &err {
        if matches!(
            sqlite_err.code,
            rusqlite::ErrorCode::DatabaseBusy | rusqlite::ErrorCode::DatabaseLocked
        ) {
            return AcddError::new(
                ErrorCode::BackendConflict,
                format!("{context}: SQLite busy/locked: {err}"),
            );
        }
    }
    AcddError::new(
        ErrorCode::WorkflowSchemaInvalid,
        format!("{context}: {err}"),
    )
}

pub(super) fn parse_enum<T: FromStr<Err = AcddError>>(
    raw: &str,
    field: &str,
) -> Result<T, AcddError> {
    raw.parse::<T>().map_err(|err| {
        AcddError::new(
            ErrorCode::WorkflowSchemaInvalid,
            format!("invalid {field} '{raw}': {}", err.message),
        )
    })
}

fn parse_id<T>(
    raw: String,
    ctor: impl FnOnce(String) -> Result<T, acdd_core::contracts::ids::IdError>,
    field: &str,
) -> Result<T, AcddError> {
    ctor(raw).map_err(|err| {
        AcddError::new(
            ErrorCode::WorkflowSchemaInvalid,
            format!("invalid {field} in storage: {err}"),
        )
    })
}

fn parse_opt_id<T>(
    raw: Option<String>,
    ctor: impl FnOnce(String) -> Result<T, acdd_core::contracts::ids::IdError>,
    field: &str,
) -> Result<Option<T>, AcddError> {
    raw.map(|v| parse_id(v, ctor, field)).transpose()
}

fn parse_json_col<T: DeserializeOwned>(raw: &str, field: &str) -> Result<T, AcddError> {
    serde_json::from_str(raw).map_err(|err| {
        AcddError::new(
            ErrorCode::WorkflowSchemaInvalid,
            format!("invalid JSON in {field}: {err}"),
        )
    })
}

fn to_u32(val: i64, field: &str) -> Result<u32, AcddError> {
    u32::try_from(val).map_err(|_| {
        AcddError::new(
            ErrorCode::WorkflowSchemaInvalid,
            format!("integer overflow/negative value for {field}: {val}"),
        )
    })
}

pub(super) fn to_u64(val: i64, field: &str) -> Result<u64, AcddError> {
    u64::try_from(val).map_err(|_| {
        AcddError::new(
            ErrorCode::WorkflowSchemaInvalid,
            format!("integer overflow/negative value for {field}: {val}"),
        )
    })
}

pub(super) fn to_usize(val: i64, field: &str) -> Result<usize, AcddError> {
    usize::try_from(val).map_err(|_| {
        AcddError::new(
            ErrorCode::WorkflowSchemaInvalid,
            format!("integer overflow/negative value for {field}: {val}"),
        )
    })
}

fn to_bool_flag(val: i64, field: &str) -> Result<bool, AcddError> {
    match val {
        0 => Ok(false),
        1 => Ok(true),
        other => Err(AcddError::new(
            ErrorCode::WorkflowSchemaInvalid,
            format!("invalid boolean integer for {field}: {other}"),
        )),
    }
}

pub(super) fn col<T: rusqlite::types::FromSql>(
    row: &Row<'_>,
    idx: usize,
    field: &str,
) -> Result<T, AcddError> {
    row.get(idx).map_err(|err| map_sql_err(err, field))
}

pub(super) fn col_enum<T: FromStr<Err = AcddError>>(
    row: &Row<'_>,
    idx: usize,
    field: &str,
) -> Result<T, AcddError> {
    parse_enum(&col::<String>(row, idx, field)?, field)
}

pub(super) fn col_id<T>(
    row: &Row<'_>,
    idx: usize,
    ctor: impl FnOnce(String) -> Result<T, acdd_core::contracts::ids::IdError>,
    field: &str,
) -> Result<T, AcddError> {
    parse_id(col(row, idx, field)?, ctor, field)
}

fn col_opt_id<T>(
    row: &Row<'_>,
    idx: usize,
    ctor: impl FnOnce(String) -> Result<T, acdd_core::contracts::ids::IdError>,
    field: &str,
) -> Result<Option<T>, AcddError> {
    parse_opt_id(col(row, idx, field)?, ctor, field)
}

fn col_u32(row: &Row<'_>, idx: usize, field: &str) -> Result<u32, AcddError> {
    to_u32(col(row, idx, field)?, field)
}

fn col_u64(row: &Row<'_>, idx: usize, field: &str) -> Result<u64, AcddError> {
    to_u64(col(row, idx, field)?, field)
}

fn col_bool(row: &Row<'_>, idx: usize, field: &str) -> Result<bool, AcddError> {
    to_bool_flag(col(row, idx, field)?, field)
}

fn col_json<T: DeserializeOwned>(row: &Row<'_>, idx: usize, field: &str) -> Result<T, AcddError> {
    parse_json_col(&col::<String>(row, idx, field)?, field)
}

struct RunCommonCols {
    run_id: RunId,
    run_name: RunName,
    collection: Option<String>,
    workspace: String,
    profile_id: ProfileId,
    spec_id: Option<SpecId>,
    is_ephemeral: bool,
    target_base: Option<String>,
    target_base_commit: Option<CommitOid>,
    generation: u64,
}

fn decode_run_common(
    row: &Row<'_>,
    table: &str,
    cols: [usize; 6],
) -> Result<RunCommonCols, AcddError> {
    let [profile_col, spec_col, ephemeral_col, target_base_col, target_base_commit_col, generation_col] =
        cols;
    let f = |name: &str| format!("{table}.{name}");
    Ok(RunCommonCols {
        run_id: col_id(row, 0, RunId::new, &f("run_id"))?,
        run_name: col_id(row, 1, RunName::new, &f("run_name"))?,
        collection: col(row, 2, &f("collection"))?,
        workspace: col(row, 3, &f("workspace"))?,
        profile_id: col_id(row, profile_col, ProfileId::new, &f("profile_id"))?,
        spec_id: col_opt_id(row, spec_col, SpecId::new, &f("spec_id"))?,
        is_ephemeral: col_bool(row, ephemeral_col, &f("is_ephemeral"))?,
        target_base: col(row, target_base_col, &f("target_base"))?,
        target_base_commit: col_opt_id(
            row,
            target_base_commit_col,
            CommitOid::new,
            &f("target_base_commit"),
        )?,
        generation: col_u64(row, generation_col, &f("generation"))?,
    })
}

impl FromRow for RunRecord {
    fn from_row(row: &Row<'_>) -> Result<Self, AcddError> {
        let c = decode_run_common(row, "runs", [4, 7, 9, 11, 12, 19])?;
        Ok(RunRecord {
            run_id: c.run_id,
            run_name: c.run_name,
            collection: c.collection,
            workspace: c.workspace,
            profile_id: c.profile_id,
            profile_json: col(row, 5, "runs.profile_json")?,
            spec_path: col(row, 6, "runs.spec_path")?,
            spec_id: c.spec_id,
            spec_digest: col(row, 8, "runs.spec_digest")?,
            attached_specs: col_json(row, 22, "runs.attached_specs_json")?,
            is_ephemeral: c.is_ephemeral,
            isolation: col_enum(row, 10, "runs.isolation")?,
            target_base: c.target_base,
            target_base_commit: c.target_base_commit,
            branch: col(row, 13, "runs.branch")?,
            worktree: col(row, 14, "runs.worktree")?,
            trace_id: col::<String>(row, 15, "runs.trace_id")?
                .parse::<TraceId>()
                .map_err(|e| {
                    AcddError::new(
                        ErrorCode::WorkflowSchemaInvalid,
                        format!("invalid runs.trace_id: {e}"),
                    )
                })?,
            status: col_enum(row, 16, "runs.status")?,
            cancellation_reason: col(row, 17, "runs.cancellation_reason")?,
            root_cycle_count: col_u32(row, 18, "runs.root_cycle_count")?,
            generation: c.generation,
            created_at: col(row, 20, "runs.created_at")?,
            completed_at: col(row, 21, "runs.completed_at")?,
        })
    }
}

fn parse_node_kind_compat(raw: &str) -> Result<NodeKind, AcddError> {
    match raw {
        "container" | "task" => Ok(NodeKind::Container),
        "gate" | "root_gate" | "task_gate" => Ok(NodeKind::Gate),
        other => Err(AcddError::new(
            ErrorCode::WorkflowSchemaInvalid,
            format!("invalid gate_nodes.kind '{other}'"),
        )),
    }
}

impl FromRow for GateNodeRecord {
    fn from_row(row: &Row<'_>) -> Result<Self, AcddError> {
        Ok(GateNodeRecord {
            run_id: col_id(row, 0, RunId::new, "gate_nodes.run_id")?,
            node_id: col_id(row, 1, NodeId::new, "gate_nodes.node_id")?,
            parent_id: col_opt_id(row, 2, NodeId::new, "gate_nodes.parent_id")?,
            kind: parse_node_kind_compat(&col::<String>(row, 3, "gate_nodes.kind")?)?,
            task_ref: col_opt_id(row, 4, TaskRef::new, "gate_nodes.task_ref")?,
            gate_id: col_id(row, 5, NodeGateId::new, "gate_nodes.gate_id")?,
            seq_order: col_u32(row, 6, "gate_nodes.seq_order")?,
            status: col_enum(row, 7, "gate_nodes.status")?,
            node_version: col_u64(row, 8, "gate_nodes.node_version")?,
            isolation: col_enum(row, 9, "gate_nodes.isolation")?,
            attempt: col_u32(row, 10, "gate_nodes.attempt")?,
            cycle_count: col_u32(row, 11, "gate_nodes.cycle_count")?,
            max_attempts: col_u32(row, 12, "gate_nodes.max_attempts")?,
            claim_revision: col_u32(row, 13, "gate_nodes.claim_revision")?,
            contract_revision: col_u32(row, 14, "gate_nodes.contract_revision")?,
            worker_id: col_opt_id(row, 15, WorkerId::new, "gate_nodes.worker_id")?,
            session_fingerprint: col(row, 16, "gate_nodes.session_fingerprint")?,
            branch: col(row, 17, "gate_nodes.branch")?,
            worktree: col(row, 18, "gate_nodes.worktree")?,
            baseline_commit: col_opt_id(row, 19, CommitOid::new, "gate_nodes.baseline_commit")?,
            claim_tree: col_opt_id(row, 20, TreeOid::new, "gate_nodes.claim_tree")?,
            accepted_tree: col_opt_id(row, 21, TreeOid::new, "gate_nodes.accepted_tree")?,
            accepted_definition_digest: col(row, 22, "gate_nodes.accepted_definition_digest")?,
            tags: col_json(row, 23, "gate_nodes.tags_json")?,
            invariants: col_json(row, 24, "gate_nodes.invariants_json")?,
            scope: col_json(row, 25, "gate_nodes.scope_json")?,
            extended_scope: col_json(row, 26, "gate_nodes.extended_scope_json")?,
            active_span_id: col::<Option<String>>(row, 27, "gate_nodes.active_span_id")?
                .map(|s| {
                    s.parse::<SpanId>().map_err(|e| {
                        AcddError::new(
                            ErrorCode::WorkflowSchemaInvalid,
                            format!("invalid gate_nodes.active_span_id: {e}"),
                        )
                    })
                })
                .transpose()?,
            last_session_id: col_opt_id(row, 28, SessionId::new, "gate_nodes.last_session_id")?,
            reuse_count: col_u32(row, 29, "gate_nodes.reuse_count")?,
            last_context_tokens: col::<Option<i64>>(row, 30, "gate_nodes.last_context_tokens")?
                .map(|v| {
                    u64::try_from(v).map_err(|_| {
                        AcddError::new(
                            ErrorCode::WorkflowSchemaInvalid,
                            format!("negative gate_nodes.last_context_tokens: {v}"),
                        )
                    })
                })
                .transpose()?,
        })
    }
}

impl FromRow for TaskDependencyRecord {
    fn from_row(row: &Row<'_>) -> Result<Self, AcddError> {
        let depends_on_ref_raw: String = col(row, 4, "task_dependencies.depends_on_ref")?;
        Ok(TaskDependencyRecord {
            run_id: col_id(row, 0, RunId::new, "task_dependencies.run_id")?,
            task_ref: col_id(row, 1, TaskRef::new, "task_dependencies.task_ref")?,
            depends_on_workspace: col(row, 2, "task_dependencies.depends_on_workspace")?,
            depends_on_run_id: col_id(row, 3, RunId::new, "task_dependencies.depends_on_run_id")?,
            depends_on_ref: if depends_on_ref_raw == TaskRef::whole_spec().as_str() {
                TaskRef::whole_spec()
            } else {
                parse_id(
                    depends_on_ref_raw,
                    TaskRef::new,
                    "task_dependencies.depends_on_ref",
                )?
            },
            satisfied: col_bool(row, 5, "task_dependencies.satisfied")?,
        })
    }
}

impl FromRow for SubtaskRecord {
    fn from_row(row: &Row<'_>) -> Result<Self, AcddError> {
        Ok(SubtaskRecord {
            run_id: col_id(row, 0, RunId::new, "subtasks.run_id")?,
            node_id: col_id(row, 1, NodeId::new, "subtasks.node_id")?,
            subtask_ref: col_id(row, 2, SubtaskRef::new, "subtasks.subtask_ref")?,
            seq_order: col_u32(row, 3, "subtasks.seq_order")?,
            title: col(row, 4, "subtasks.title")?,
            status: col_enum(row, 5, "subtasks.status")?,
            evidence: col(row, 6, "subtasks.evidence")?,
            updated_at: col(row, 7, "subtasks.updated_at")?,
        })
    }
}

impl FromRow for GateClaimRecord {
    fn from_row(row: &Row<'_>) -> Result<Self, AcddError> {
        Ok(GateClaimRecord {
            claim_id: Some(col(row, 0, "gate_claims.claim_id")?),
            run_id: col_id(row, 1, RunId::new, "gate_claims.run_id")?,
            node_id: col_id(row, 2, NodeId::new, "gate_claims.node_id")?,
            claim_revision: col_u32(row, 3, "gate_claims.claim_revision")?,
            worker_id: col_id(row, 4, WorkerId::new, "gate_claims.worker_id")?,
            session_fingerprint: col(row, 5, "gate_claims.session_fingerprint")?,
            worktree: col(row, 6, "gate_claims.worktree")?,
            span_id: col::<String>(row, 7, "gate_claims.span_id")?
                .parse::<SpanId>()
                .map_err(|e| {
                    AcddError::new(
                        ErrorCode::WorkflowSchemaInvalid,
                        format!("invalid gate_claims.span_id: {e}"),
                    )
                })?,
            claim_tree: col_id(row, 8, TreeOid::new, "gate_claims.claim_tree")?,
            claimed_at: col(row, 9, "gate_claims.claimed_at")?,
            ended_at: col(row, 10, "gate_claims.ended_at")?,
            outcome: col_enum(row, 11, "gate_claims.outcome")?,
        })
    }
}

impl FromRow for GateTraceRecord {
    fn from_row(row: &Row<'_>) -> Result<Self, AcddError> {
        Ok(GateTraceRecord {
            trace_row_id: Some(col(row, 0, "gate_traces.trace_row_id")?),
            run_id: col_id(row, 1, RunId::new, "gate_traces.run_id")?,
            node_id: col_id(row, 2, NodeId::new, "gate_traces.node_id")?,
            claim_revision: col_u32(row, 3, "gate_traces.claim_revision")?,
            contract_revision: col_u32(row, 4, "gate_traces.contract_revision")?,
            execution_digest: col(row, 5, "gate_traces.execution_digest")?,
            idempotency_key: col(row, 6, "gate_traces.idempotency_key")?,
            command_id: col_opt_id(row, 7, CommandId::from_persisted, "gate_traces.command_id")?,
            command_line: col(row, 8, "gate_traces.command_line")?,
            action_id: col_opt_id(row, 9, ActionId::new, "gate_traces.action_id")?,
            test_target: col(row, 10, "gate_traces.test_target")?,
            status: col_enum(row, 11, "gate_traces.status")?,
            exit_code: col(row, 12, "gate_traces.exit_code")?,
            passed_tests: col_json(row, 13, "gate_traces.passed_tests_json")?,
            failed_tests: col_json(row, 14, "gate_traces.failed_tests_json")?,
            check_results: col_json::<Vec<CheckResultRecord>>(
                row,
                15,
                "gate_traces.check_results_json",
            )?,
            candidate_tree_before: col_id(
                row,
                16,
                TreeOid::new,
                "gate_traces.candidate_tree_before",
            )?,
            candidate_tree_after: col_opt_id(
                row,
                17,
                TreeOid::new,
                "gate_traces.candidate_tree_after",
            )?,
            log_relpath: col(row, 18, "gate_traces.log_relpath")?,
            started_at: col(row, 19, "gate_traces.started_at")?,
            finished_at: col(row, 20, "gate_traces.finished_at")?,
        })
    }
}

impl FromRow for GateArtifactRecord {
    fn from_row(row: &Row<'_>) -> Result<Self, AcddError> {
        Ok(GateArtifactRecord {
            run_id: col_id(row, 0, RunId::new, "gate_artifacts.run_id")?,
            node_id: col_id(row, 1, NodeId::new, "gate_artifacts.node_id")?,
            claim_revision: col_u32(row, 2, "gate_artifacts.claim_revision")?,
            kind: col_enum(row, 3, "gate_artifacts.kind")?,
            payload_json: col(row, 4, "gate_artifacts.payload_json")?,
            snapshot_commit: col_opt_id(row, 5, CommitOid::new, "gate_artifacts.snapshot_commit")?,
            created_at: col(row, 6, "gate_artifacts.created_at")?,
        })
    }
}

impl FromRow for BlackboardRecord {
    fn from_row(row: &Row<'_>) -> Result<Self, AcddError> {
        let mentions_raw: String = col(row, 11, "blackboard.mentions_json")?;
        let mentions: Vec<String> = serde_json::from_str(&mentions_raw).map_err(|err| {
            AcddError::new(
                ErrorCode::WorkflowSchemaInvalid,
                format!("invalid blackboard.mentions_json: {err}"),
            )
        })?;
        Ok(BlackboardRecord {
            id: Some(col(row, 0, "blackboard.id")?),
            run_id: col_id(row, 1, RunId::new, "blackboard.run_id")?,
            node_id: col_opt_id(row, 2, NodeId::new, "blackboard.node_id")?,
            recipient_node_id: col_opt_id(row, 3, NodeId::new, "blackboard.recipient_node_id")?,
            subtask_ref: col_opt_id(row, 4, SubtaskRef::new, "blackboard.subtask_ref")?,
            gate: col(row, 5, "blackboard.gate")?,
            author: col(row, 6, "blackboard.author")?,
            topic: col_enum(row, 7, "blackboard.topic")?,
            status: col_enum(row, 8, "blackboard.status")?,
            payload: col(row, 9, "blackboard.payload")?,
            created_at: col(row, 10, "blackboard.created_at")?,
            mentions,
            thread_id: col_opt_id(row, 12, ThreadId::new, "blackboard.thread_id")?,
            seq: col(row, 13, "blackboard.seq")?,
        })
    }
}

impl FromRow for RunTombstoneRecord {
    fn from_row(row: &Row<'_>) -> Result<Self, AcddError> {
        let c = decode_run_common(row, "run_tombstones", [6, 4, 7, 10, 11, 8])?;
        Ok(RunTombstoneRecord {
            run_id: c.run_id,
            run_name: c.run_name,
            collection: c.collection,
            workspace: c.workspace,
            spec_id: c.spec_id,
            title: col(row, 5, "run_tombstones.title")?,
            profile_id: c.profile_id,
            is_ephemeral: c.is_ephemeral,
            generation: c.generation,
            terminal_status: col_enum(row, 9, "run_tombstones.terminal_status")?,
            target_base: c.target_base,
            target_base_commit: c.target_base_commit,
            archive_path: col(row, 12, "run_tombstones.archive_path")?,
            closed_commit: col_opt_id(row, 13, CommitOid::new, "run_tombstones.closed_commit")?,
            cleanup_pending: col_bool(row, 14, "run_tombstones.cleanup_pending")?,
            cleanup_manifest: col_json::<Vec<ArchiveCleanupEntry>>(
                row,
                15,
                "run_tombstones.cleanup_manifest_json",
            )?,
            summary_json: col(row, 16, "run_tombstones.summary_json")?,
            metrics_json: col(row, 17, "run_tombstones.metrics_json")?,
            closed_at: col(row, 18, "run_tombstones.closed_at")?,
        })
    }
}
