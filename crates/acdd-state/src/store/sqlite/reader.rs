//! Read-only SQLite queries and strict domain-newtype row decoders (`StateReader`).

use super::row_decode::{
    col, col_enum, col_id, collect_rows, map_sql_err, query_opt_decoded, to_u64, to_usize, FromRow,
};
use crate::types::{
    ActiveWorkerClaim, ArtifactKind, GateArtifactRecord, GateClaimRecord, GateNodeRecord,
    GateTraceRecord, ListRunsPage, ListRunsReq, NodeStatus, RunGraphSnapshot, RunRecord,
    RunTombstoneRecord, SubtaskRecord, TaskDependencyRecord,
};
use acdd_core::contracts::ids::{RunId, WorkerId};
use acdd_core::errors::{AcddError, ErrorCode};
use acdd_core::fs::path_identity::same_filesystem_path;
use rusqlite::{params, params_from_iter, types::Value as SqlValue, Connection, Row};
use std::collections::BTreeSet;
use std::path::Path;

mod read_tx;
pub(crate) mod reporting;
use read_tx::with_read_tx;
use reporting::TOMBSTONE_COLS;

const RUN_COLS_V1: &str = "run_id, run_name, collection, workspace, profile_id, profile_json, \
    spec_path, NULL AS spec_id, spec_digest, is_ephemeral, isolation, target_base, target_base_commit, \
    branch, worktree, trace_id, status, cancellation_reason, root_cycle_count, generation, \
    created_at, completed_at, '[]' AS attached_specs_json";

const RUN_COLS_V2: &str = "run_id, run_name, collection, workspace, profile_id, profile_json, \
    spec_path, spec_id, spec_digest, is_ephemeral, isolation, target_base, target_base_commit, \
    branch, worktree, trace_id, status, cancellation_reason, root_cycle_count, generation, \
    created_at, completed_at, '[]' AS attached_specs_json";

const RUN_COLS_V3: &str = "run_id, run_name, collection, workspace, profile_id, profile_json, \
    spec_path, spec_id, spec_digest, is_ephemeral, isolation, target_base, target_base_commit, \
    branch, worktree, trace_id, status, cancellation_reason, root_cycle_count, generation, \
    created_at, completed_at, attached_specs_json";

const RUN_COLS_JOIN_V1: &str = "r.run_id, r.run_name, r.collection, r.workspace, r.profile_id, \
    r.profile_json, r.spec_path, NULL AS spec_id, r.spec_digest, r.is_ephemeral, r.isolation, \
    r.target_base, r.target_base_commit, r.branch, r.worktree, r.trace_id, r.status, \
    r.cancellation_reason, r.root_cycle_count, r.generation, r.created_at, r.completed_at, \
    '[]' AS attached_specs_json";

const RUN_COLS_JOIN_V2: &str = "r.run_id, r.run_name, r.collection, r.workspace, r.profile_id, \
    r.profile_json, r.spec_path, r.spec_id, r.spec_digest, r.is_ephemeral, r.isolation, \
    r.target_base, r.target_base_commit, r.branch, r.worktree, r.trace_id, r.status, \
    r.cancellation_reason, r.root_cycle_count, r.generation, r.created_at, r.completed_at, \
    '[]' AS attached_specs_json";

const RUN_COLS_JOIN_V3: &str = "r.run_id, r.run_name, r.collection, r.workspace, r.profile_id, \
    r.profile_json, r.spec_path, r.spec_id, r.spec_digest, r.is_ephemeral, r.isolation, \
    r.target_base, r.target_base_commit, r.branch, r.worktree, r.trace_id, r.status, \
    r.cancellation_reason, r.root_cycle_count, r.generation, r.created_at, r.completed_at, \
    r.attached_specs_json";

fn run_cols(schema_version: u32) -> &'static str {
    match schema_version {
        0 | 1 => RUN_COLS_V1,
        2 => RUN_COLS_V2,
        _ => RUN_COLS_V3,
    }
}

fn run_cols_join(schema_version: u32) -> &'static str {
    match schema_version {
        0 | 1 => RUN_COLS_JOIN_V1,
        2 => RUN_COLS_JOIN_V2,
        _ => RUN_COLS_JOIN_V3,
    }
}

const NODE_COLS_V3: &str = "run_id, node_id, parent_id, kind, task_ref, gate_id, seq_order, \
    status, node_version, isolation, attempt, cycle_count, max_attempts, claim_revision, \
    contract_revision, worker_id, session_fingerprint, branch, worktree, baseline_commit, \
    claim_tree, accepted_tree, accepted_definition_digest, tags_json, invariants_json, \
    scope_json, extended_scope_json, active_span_id, \
    NULL AS last_session_id, 0 AS reuse_count, NULL AS last_context_tokens";

const NODE_COLS_V4: &str = "run_id, node_id, parent_id, kind, task_ref, gate_id, seq_order, \
    status, node_version, isolation, attempt, cycle_count, max_attempts, claim_revision, \
    contract_revision, worker_id, session_fingerprint, branch, worktree, baseline_commit, \
    claim_tree, accepted_tree, accepted_definition_digest, tags_json, invariants_json, \
    scope_json, extended_scope_json, active_span_id, \
    last_session_id, reuse_count, last_context_tokens";

fn node_cols(schema_version: u32) -> &'static str {
    if schema_version < 4 {
        NODE_COLS_V3
    } else {
        NODE_COLS_V4
    }
}

#[cfg(any(test, feature = "test-support"))]
pub(crate) fn load_run_graph(
    conn: &Connection,
    run_id: &RunId,
) -> Result<Option<RunGraphSnapshot>, AcddError> {
    load_run_graph_with_version(conn, run_id, super::schema::CURRENT_SCHEMA_VERSION)
}

pub(crate) fn load_run_graph_with_version(
    conn: &Connection,
    run_id: &RunId,
    schema_version: u32,
) -> Result<Option<RunGraphSnapshot>, AcddError> {
    with_read_tx(conn, "begin load_run_graph", || {
        load_run_graph_inner(conn, run_id, schema_version)
    })
}

#[cfg(any(test, feature = "test-support"))]
pub(crate) fn load_run_graph_with_seq(
    conn: &Connection,
    run_id: &RunId,
) -> Result<(Option<RunGraphSnapshot>, u64), AcddError> {
    load_run_graph_with_seq_with_version(conn, run_id, super::schema::CURRENT_SCHEMA_VERSION)
}

pub(crate) fn load_run_graph_with_seq_with_version(
    conn: &Connection,
    run_id: &RunId,
    schema_version: u32,
) -> Result<(Option<RunGraphSnapshot>, u64), AcddError> {
    with_read_tx(conn, "begin load_run_graph_with_seq", || {
        let write_seq = super::migrations::read_meta(conn)?.write_seq;
        let graph = load_run_graph_inner(conn, run_id, schema_version)?;
        Ok((graph, write_seq))
    })
}

fn load_run_graph_inner(
    conn: &Connection,
    run_id: &RunId,
    schema_version: u32,
) -> Result<Option<RunGraphSnapshot>, AcddError> {
    let run_cols_sql = run_cols(schema_version);
    let run_sql = format!("SELECT {run_cols_sql} FROM runs WHERE run_id = ?1");
    let run_opt = query_opt_decoded(
        conn,
        &run_sql,
        params![run_id.as_str()],
        RunRecord::from_row,
        "load_run_graph(runs)",
    )?;
    let Some(run) = run_opt else {
        return Ok(None);
    };

    let node_cols_sql = node_cols(schema_version);
    let nodes_sql = format!(
        "SELECT {node_cols_sql} FROM gate_nodes WHERE run_id = ?1 ORDER BY seq_order ASC, node_id ASC"
    );
    let mut nodes_stmt = conn
        .prepare(&nodes_sql)
        .map_err(|err| map_sql_err(err, "prepare load_run_graph(gate_nodes)"))?;
    let nodes = collect_rows(
        &mut nodes_stmt,
        params![run_id.as_str()],
        GateNodeRecord::from_row,
        "load_run_graph(gate_nodes)",
    )?;

    let mut deps_stmt = conn
        .prepare(
            "SELECT run_id, task_ref, depends_on_workspace, depends_on_run_id, depends_on_ref, satisfied
             FROM task_dependencies
             WHERE run_id = ?1
             ORDER BY task_ref ASC, depends_on_workspace ASC, depends_on_run_id ASC, depends_on_ref ASC",
        )
        .map_err(|err| map_sql_err(err, "prepare load_run_graph(task_dependencies)"))?;
    let dependencies = collect_rows(
        &mut deps_stmt,
        params![run_id.as_str()],
        TaskDependencyRecord::from_row,
        "load_run_graph(task_dependencies)",
    )?;

    let mut subtasks_stmt = conn
        .prepare(
            "SELECT run_id, node_id, subtask_ref, seq_order, title, status, evidence, updated_at
             FROM subtasks
             WHERE run_id = ?1
             ORDER BY node_id ASC, seq_order ASC, subtask_ref ASC",
        )
        .map_err(|err| map_sql_err(err, "prepare load_run_graph(subtasks)"))?;
    let subtasks = collect_rows(
        &mut subtasks_stmt,
        params![run_id.as_str()],
        SubtaskRecord::from_row,
        "load_run_graph(subtasks)",
    )?;

    let mut claims_stmt = conn
        .prepare(
            "SELECT claim_id, run_id, node_id, claim_revision, worker_id, session_fingerprint,
                    worktree, span_id, claim_tree, claimed_at, ended_at, outcome
             FROM gate_claims
             WHERE run_id = ?1
             ORDER BY node_id ASC, claim_revision ASC",
        )
        .map_err(|err| map_sql_err(err, "prepare load_run_graph(gate_claims)"))?;
    let claims = collect_rows(
        &mut claims_stmt,
        params![run_id.as_str()],
        GateClaimRecord::from_row,
        "load_run_graph(gate_claims)",
    )?;

    let mut traces_stmt = conn
        .prepare(
            "SELECT trace_row_id, run_id, node_id, claim_revision, contract_revision,
                    execution_digest, idempotency_key, command_id, command_line, action_id,
                    test_target, status, exit_code,
                    passed_tests_json, failed_tests_json, check_results_json,
                    candidate_tree_before, candidate_tree_after, log_relpath, started_at, finished_at
             FROM gate_traces
             WHERE run_id = ?1
             ORDER BY trace_row_id ASC",
        )
        .map_err(|err| map_sql_err(err, "prepare load_run_graph(gate_traces)"))?;
    let traces = collect_rows(
        &mut traces_stmt,
        params![run_id.as_str()],
        GateTraceRecord::from_row,
        "load_run_graph(gate_traces)",
    )?;

    let mut artifacts_stmt = conn
        .prepare(
            "SELECT run_id, node_id, claim_revision, kind, payload_json, snapshot_commit, created_at
             FROM gate_artifacts
             WHERE run_id = ?1
             ORDER BY node_id ASC, claim_revision ASC, kind ASC",
        )
        .map_err(|err| map_sql_err(err, "prepare load_run_graph(gate_artifacts)"))?;
    let artifacts = collect_rows(
        &mut artifacts_stmt,
        params![run_id.as_str()],
        GateArtifactRecord::from_row,
        "load_run_graph(gate_artifacts)",
    )?;

    Ok(Some(RunGraphSnapshot {
        run,
        nodes,
        dependencies,
        subtasks,
        claims,
        traces,
        artifacts,
    }))
}

#[cfg(any(test, feature = "test-support"))]
pub(crate) fn load_swarm_runtime_state(
    conn: &Connection,
    run_id: &RunId,
) -> Result<crate::store::traits::SwarmRuntimeState, AcddError> {
    load_swarm_runtime_state_with_version(conn, run_id, super::schema::CURRENT_SCHEMA_VERSION)
}

pub(crate) fn load_swarm_runtime_state_with_version(
    conn: &Connection,
    run_id: &RunId,
    schema_version: u32,
) -> Result<crate::store::traits::SwarmRuntimeState, AcddError> {
    if schema_version < 5 {
        return Ok(crate::store::traits::SwarmRuntimeState::default());
    }
    with_read_tx(conn, "begin load_swarm_runtime_state", || {
        let mut out = crate::store::traits::SwarmRuntimeState::default();
        let mut stmt = conn
            .prepare(
                "SELECT node_id, inputs_json, event_json, supervisor_interventions FROM swarm_inputs WHERE run_id = ?1",
            )
            .map_err(|err| map_sql_err(err, "prepare load_swarm_runtime_state(swarm_inputs)"))?;
        let rows = stmt
            .query_map(params![run_id.as_str()], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, Option<String>>(1)?,
                    r.get::<_, Option<String>>(2)?,
                    r.get::<_, i64>(3)?,
                ))
            })
            .map_err(|err| map_sql_err(err, "query load_swarm_runtime_state(swarm_inputs)"))?;
        for item in rows {
            let (node_id, inputs_raw, event_raw, sup_count) = item
                .map_err(|err| map_sql_err(err, "read load_swarm_runtime_state(swarm_inputs)"))?;
            apply_swarm_input_row(&mut out, node_id, inputs_raw, event_raw, sup_count);
        }
        Ok(out)
    })
}

fn apply_swarm_input_row(
    out: &mut crate::store::traits::SwarmRuntimeState,
    node_id: String,
    inputs_raw: Option<String>,
    event_raw: Option<String>,
    sup_count: i64,
) {
    if node_id.is_empty() {
        out.run_inputs = inputs_raw
            .as_deref()
            .and_then(|s| serde_json::from_str(s).ok());
        out.run_event = event_raw
            .as_deref()
            .and_then(|s| serde_json::from_str(s).ok());
        return;
    }
    if let Some(val) = inputs_raw
        .as_deref()
        .and_then(|s| serde_json::from_str(s).ok())
    {
        out.node_inputs.insert(node_id.clone(), val);
    }
    if let Some(c) = u32::try_from(sup_count).ok().filter(|&c| c > 0) {
        out.supervisor_interventions.insert(node_id, c);
    }
}

#[cfg(any(test, feature = "test-support"))]
pub(crate) fn list_runs(conn: &Connection, req: &ListRunsReq) -> Result<ListRunsPage, AcddError> {
    list_runs_with_version(conn, req, super::schema::CURRENT_SCHEMA_VERSION)
}

pub(crate) fn list_runs_with_version(
    conn: &Connection,
    req: &ListRunsReq,
    schema_version: u32,
) -> Result<ListRunsPage, AcddError> {
    with_read_tx(conn, "begin list_runs", || {
        list_runs_inner(conn, req, schema_version)
    })
}

fn query_paginated_table<T>(
    conn: &Connection,
    (table, cols_sql, order_by): (&str, &str, &str),
    where_sql: &str,
    bind_values: Vec<SqlValue>,
    (limit, offset): (usize, usize),
    decode: fn(&Row<'_>) -> Result<T, AcddError>,
) -> Result<(Vec<T>, usize), AcddError> {
    let count_sql = format!("SELECT COUNT(*) FROM {table}{where_sql}");
    let total_raw: i64 = conn
        .query_row(&count_sql, params_from_iter(bind_values.iter()), |row| {
            row.get(0)
        })
        .map_err(|err| map_sql_err(err, &format!("list_{table}(count)")))?;
    let total = to_usize(total_raw, &format!("{table}_total"))?;

    let mut page_params = bind_values;
    page_params.push(SqlValue::Integer(i64::try_from(limit).unwrap_or(100)));
    page_params.push(SqlValue::Integer(i64::try_from(offset).unwrap_or(i64::MAX)));

    let page_sql =
        format!("SELECT {cols_sql} FROM {table}{where_sql} ORDER BY {order_by} LIMIT ? OFFSET ?");
    let mut stmt = conn
        .prepare(&page_sql)
        .map_err(|err| map_sql_err(err, &format!("prepare list_{table}")))?;
    let rows = collect_rows(
        &mut stmt,
        params_from_iter(page_params.iter()),
        decode,
        &format!("list_{table}(rows)"),
    )?;
    Ok((rows, total))
}

fn list_runs_inner(
    conn: &Connection,
    req: &ListRunsReq,
    schema_version: u32,
) -> Result<ListRunsPage, AcddError> {
    let limit = req.limit.clamp(1, 100);
    let offset = req.offset;

    let mut clauses: Vec<&'static str> = Vec::new();
    let mut bind_values: Vec<SqlValue> = Vec::new();
    if let Some(ws) = &req.workspace {
        clauses.push("workspace = ?");
        bind_values.push(SqlValue::Text(ws.clone()));
    }
    if let Some(status) = req.status {
        clauses.push("status = ?");
        bind_values.push(SqlValue::Text(status.as_str().to_owned()));
    }
    let where_sql = if clauses.is_empty() {
        String::new()
    } else {
        format!(" WHERE {}", clauses.join(" AND "))
    };

    if let Some(expected_gen) = req.generation {
        let gen_sql = format!("SELECT COALESCE(MAX(generation), 0) FROM runs{where_sql}");
        let observed_raw: i64 = conn
            .query_row(&gen_sql, params_from_iter(bind_values.iter()), |row| {
                row.get(0)
            })
            .map_err(|err| map_sql_err(err, "list_runs(generation)"))?;
        let observed = to_u64(observed_raw, "runs.generation")?;
        if observed != expected_gen {
            return Err(AcddError::new(
                ErrorCode::BackendConflict,
                format!(
                    "runs generation drifted during pagination: expected {expected_gen}, observed {observed}"
                ),
            ));
        }
    }

    let run_cols_sql = run_cols(schema_version);
    let (runs, total_runs) = query_paginated_table(
        conn,
        ("runs", run_cols_sql, "created_at DESC, run_id ASC"),
        &where_sql,
        bind_values,
        (limit, offset),
        RunRecord::from_row,
    )?;

    let (tombstones, total_tombstones) = if req.include_tombstones {
        let (tomb_where, tomb_values) = if let Some(ws) = &req.workspace {
            (" WHERE workspace = ?", vec![SqlValue::Text(ws.clone())])
        } else {
            ("", Vec::new())
        };
        query_paginated_table(
            conn,
            (
                "run_tombstones",
                TOMBSTONE_COLS,
                "closed_at DESC, run_id ASC",
            ),
            tomb_where,
            tomb_values,
            (limit, offset),
            RunTombstoneRecord::from_row,
        )?
    } else {
        (Vec::new(), 0)
    };

    Ok(ListRunsPage {
        runs,
        tombstones,
        total_runs,
        total_tombstones,
        limit,
        offset,
    })
}

#[cfg(any(test, feature = "test-support"))]
pub(crate) fn resolve_active_run_by_worktree(
    conn: &Connection,
    worktree: &str,
) -> Result<Option<RunRecord>, AcddError> {
    resolve_active_run_by_worktree_with_version(
        conn,
        worktree,
        super::schema::CURRENT_SCHEMA_VERSION,
    )
}

pub(crate) fn resolve_active_run_by_worktree_with_version(
    conn: &Connection,
    worktree: &str,
    schema_version: u32,
) -> Result<Option<RunRecord>, AcddError> {
    with_read_tx(conn, "begin resolve_active_run_by_worktree", || {
        resolve_active_run_by_worktree_inner(conn, worktree, schema_version)
    })
}

fn resolve_active_run_by_worktree_inner(
    conn: &Connection,
    worktree: &str,
    schema_version: u32,
) -> Result<Option<RunRecord>, AcddError> {
    let run_cols_sql = run_cols(schema_version);
    // 1. Direct exact match on runs.worktree (enforced unique for active runs by uq_runs_active_worktree).
    let exact_run_sql =
        format!("SELECT {run_cols_sql} FROM runs WHERE status = 'active' AND worktree = ?1");
    if let Some(run) = query_opt_decoded(
        conn,
        &exact_run_sql,
        params![worktree],
        RunRecord::from_row,
        "resolve_active_run_by_worktree(runs)",
    )? {
        return Ok(Some(run));
    }

    // 2. Exact match on an active run's task/node worktree.
    let run_cols_join_sql = run_cols_join(schema_version);
    let node_sql = format!(
        "SELECT DISTINCT {run_cols_join_sql}
         FROM runs r
         JOIN gate_nodes gn ON gn.run_id = r.run_id
         WHERE r.status = 'active' AND gn.worktree = ?1"
    );
    let mut node_stmt = conn
        .prepare(&node_sql)
        .map_err(|err| map_sql_err(err, "prepare resolve_active_run_by_worktree(nodes)"))?;
    let node_matches = collect_rows(
        &mut node_stmt,
        params![worktree],
        RunRecord::from_row,
        "resolve_active_run_by_worktree(nodes)",
    )?;
    if node_matches.len() > 1 {
        return Err(AcddError::new(
            ErrorCode::RunSelectorAmbiguous,
            format!("multiple active runs reference worktree '{worktree}'"),
        ));
    }
    if let Some(run) = node_matches.into_iter().next() {
        return Ok(Some(run));
    }

    // 3. Filesystem-equivalent path fallback (e.g. macOS /var -> /private/var or uncanonicalized alias).
    let target_path = Path::new(worktree);
    let all_active_sql = format!("SELECT {run_cols_sql} FROM runs WHERE status = 'active'");
    let mut active_stmt = conn
        .prepare(&all_active_sql)
        .map_err(|err| map_sql_err(err, "prepare resolve_active_run_by_worktree(all_active)"))?;
    let active_runs = collect_rows(
        &mut active_stmt,
        [],
        RunRecord::from_row,
        "resolve_active_run_by_worktree(all_active)",
    )?;

    let mut matched_ids = BTreeSet::new();
    let mut matched_run: Option<RunRecord> = None;

    for run in &active_runs {
        if let Some(ref wt) = run.worktree {
            if same_filesystem_path(Path::new(wt), target_path)
                && matched_ids.insert(run.run_id.clone())
                && matched_run.is_none()
            {
                matched_run = Some(run.clone());
            }
        }
    }

    let mut wt_stmt = conn
        .prepare(
            "SELECT DISTINCT gn.run_id, gn.worktree
             FROM gate_nodes gn
             JOIN runs r ON r.run_id = gn.run_id
             WHERE r.status = 'active' AND gn.worktree IS NOT NULL",
        )
        .map_err(|err| map_sql_err(err, "prepare resolve_active_run_by_worktree(node_wt)"))?;
    let wt_rows = collect_rows(
        &mut wt_stmt,
        [],
        |row| {
            Ok((
                col_id(row, 0, RunId::new, "gate_nodes.run_id")?,
                col::<String>(row, 1, "gate_nodes.worktree")?,
            ))
        },
        "resolve_active_run_by_worktree(node_wt)",
    )?;

    for (rid, wt) in wt_rows {
        if same_filesystem_path(Path::new(&wt), target_path) && matched_ids.insert(rid.clone()) {
            matched_run = active_runs.iter().find(|r| r.run_id == rid).cloned();
        }
    }

    if matched_ids.len() > 1 {
        return Err(AcddError::new(
            ErrorCode::RunSelectorAmbiguous,
            format!("multiple active runs match worktree '{worktree}'"),
        ));
    }
    Ok(matched_run)
}

pub(crate) fn load_task_statuses(
    conn: &Connection,
) -> Result<Vec<(RunId, String, NodeStatus)>, AcddError> {
    let mut stmt = conn
        .prepare(
            "SELECT run_id, node_id, status FROM gate_nodes
             WHERE kind IN ('container', 'task') AND task_ref IS NOT NULL AND gate_id = '__task__'",
        )
        .map_err(|err| map_sql_err(err, "prepare task statuses"))?;
    collect_rows(
        &mut stmt,
        [],
        |row| {
            Ok((
                col_id(row, 0, RunId::new, "gate_nodes.run_id")?,
                col(row, 1, "gate_nodes.node_id")?,
                col_enum(row, 2, "gate_nodes.status")?,
            ))
        },
        "load task statuses",
    )
}

pub(crate) fn active_worker_claims(
    conn: &Connection,
    worker_id: &WorkerId,
) -> Result<Vec<ActiveWorkerClaim>, AcddError> {
    let mut stmt = conn
        .prepare(
            "SELECT r.run_id, gn.node_id, COALESCE(gn.worktree, parent.worktree, r.worktree)
             FROM gate_nodes gn
             JOIN runs r ON r.run_id = gn.run_id
             LEFT JOIN gate_nodes parent
               ON parent.run_id = gn.run_id AND parent.node_id = gn.parent_id
             WHERE r.status = 'active'
               AND gn.status = 'in_progress'
               AND gn.kind IN ('gate', 'root_gate', 'task_gate')
               AND gn.worker_id = ?1
             ORDER BY r.run_id ASC, gn.seq_order ASC, gn.node_id ASC",
        )
        .map_err(|err| map_sql_err(err, "prepare active_worker_claims"))?;
    collect_rows(
        &mut stmt,
        params![worker_id.as_str()],
        |row| {
            Ok(ActiveWorkerClaim {
                run_id: col_id(row, 0, RunId::new, "runs.run_id")?,
                node_id: col_id(
                    row,
                    1,
                    acdd_core::contracts::ids::NodeId::new,
                    "gate_nodes.node_id",
                )?,
                worktree: col(row, 2, "gate_nodes.worktree")?,
            })
        },
        "active_worker_claims",
    )
}

pub(crate) fn load_node_with_version(
    conn: &Connection,
    run_id: &RunId,
    node_id: &str,
    schema_version: u32,
) -> Result<Option<GateNodeRecord>, AcddError> {
    let node_cols_sql = node_cols(schema_version);
    let sql = format!("SELECT {node_cols_sql} FROM gate_nodes WHERE run_id = ?1 AND node_id = ?2");
    query_opt_decoded(
        conn,
        &sql,
        params![run_id.as_str(), node_id],
        GateNodeRecord::from_row,
        "load_node",
    )
}

#[cfg(any(test, feature = "test-support"))]
pub(crate) fn load_node(
    conn: &Connection,
    run_id: &RunId,
    node_id: &str,
) -> Result<Option<GateNodeRecord>, AcddError> {
    load_node_with_version(conn, run_id, node_id, super::schema::CURRENT_SCHEMA_VERSION)
}

pub(crate) fn latest_claim(
    conn: &Connection,
    run_id: &RunId,
    node_id: &str,
) -> Result<Option<GateClaimRecord>, AcddError> {
    query_opt_decoded(
        conn,
        "SELECT claim_id, run_id, node_id, claim_revision, worker_id, session_fingerprint,
                worktree, span_id, claim_tree, claimed_at, ended_at, outcome
         FROM gate_claims
         WHERE run_id = ?1 AND node_id = ?2
         ORDER BY claim_revision DESC
         LIMIT 1",
        params![run_id.as_str(), node_id],
        GateClaimRecord::from_row,
        "latest_claim",
    )
}

pub(crate) fn latest_trace(
    conn: &Connection,
    run_id: &RunId,
    node_id: &str,
    claim_revision: u32,
) -> Result<Option<GateTraceRecord>, AcddError> {
    query_opt_decoded(
        conn,
        "SELECT trace_row_id, run_id, node_id, claim_revision, contract_revision,
                execution_digest, idempotency_key, command_id, command_line, action_id,
                test_target, status, exit_code,
                passed_tests_json, failed_tests_json, check_results_json,
                candidate_tree_before, candidate_tree_after, log_relpath, started_at, finished_at
         FROM gate_traces
         WHERE run_id = ?1 AND node_id = ?2 AND claim_revision = ?3
         ORDER BY trace_row_id DESC
         LIMIT 1",
        params![run_id.as_str(), node_id, i64::from(claim_revision)],
        GateTraceRecord::from_row,
        "latest_trace",
    )
}

pub(crate) fn load_artifact(
    conn: &Connection,
    run_id: &RunId,
    node_id: &str,
    claim_revision: u32,
    kind: ArtifactKind,
) -> Result<Option<GateArtifactRecord>, AcddError> {
    query_opt_decoded(
        conn,
        "SELECT run_id, node_id, claim_revision, kind, payload_json, snapshot_commit, created_at
         FROM gate_artifacts
         WHERE run_id = ?1 AND node_id = ?2 AND claim_revision = ?3 AND kind = ?4",
        params![
            run_id.as_str(),
            node_id,
            i64::from(claim_revision),
            kind.as_str()
        ],
        GateArtifactRecord::from_row,
        "load_artifact",
    )
}
