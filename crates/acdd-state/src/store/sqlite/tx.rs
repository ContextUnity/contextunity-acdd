//! Transactional `StateTx` implementation with strict CAS `StoragePreconditions` enforcement.

use super::tx_ops::{
    apply_node_patch, bump_write_seq, check_node_preconditions, check_run_generation,
    insert_artifact, insert_blackboard_row, insert_gate_node, map_write_err,
    order_nodes_parent_first, order_nodes_parent_first_with_existing, serialize_json,
    upsert_subtask_row, write_one_tombstone,
};
use crate::machine::SyncPlan;
use crate::store::traits::StateTx;
use crate::types::{
    BlackboardRecord, BlackboardStatusPatch, ClaimInsertInput, ClaimOutcome, GateClaimRecord,
    GateTraceRecord, NodeStatus, NodeStatusPatch, RunGraphSnapshot, RunTombstoneRecord,
    StoragePreconditions, SubtaskRecord, TraceFinishInput, TraceStartInput, TraceStatus,
    TransitionPlan,
};
use acdd_core::contracts::ids::RunId;
use acdd_core::errors::{AcddError, ErrorCode};
use rusqlite::{params, Transaction};
use std::collections::{HashMap, HashSet};

/// Active SQLite write transaction implementing `StateTx`.
pub(crate) struct SqliteTx<'conn> {
    conn: &'conn Transaction<'conn>,
    significant_dirty: bool,
    committed_blackboard: Vec<BlackboardRecord>,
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

impl StateTx for SqliteTx<'_> {
    fn insert_run_graph(&mut self, graph: &RunGraphSnapshot) -> Result<(), AcddError> {
        let run = &graph.run;
        let run_gen = i64::try_from(run.generation).map_err(|_| {
            AcddError::new(
                ErrorCode::WorkflowSchemaInvalid,
                format!("run.generation exceeds i64::MAX: {}", run.generation),
            )
        })?;

        let attached_specs_json = serialize_json(&run.attached_specs, "runs.attached_specs_json")?;
        self.conn
            .execute(
                "INSERT INTO runs (
                    run_id, run_name, collection, workspace, profile_id, profile_json,
                    spec_path, spec_id, spec_digest, is_ephemeral, isolation, target_base,
                    target_base_commit, branch, worktree, trace_id, status,
                    cancellation_reason, root_cycle_count, generation, created_at, completed_at,
                    attached_specs_json
                ) VALUES (
                    ?1, ?2, ?3, ?4, ?5, ?6,
                    ?7, ?8, ?9, ?10, ?11, ?12,
                    ?13, ?14, ?15, ?16, ?17,
                    ?18, ?19, ?20, ?21, ?22,
                    ?23
                )",
                params![
                    run.run_id.as_str(),
                    run.run_name.as_str(),
                    run.collection,
                    run.workspace,
                    run.profile_id,
                    run.profile_json,
                    run.spec_path,
                    run.spec_id,
                    run.spec_digest,
                    i64::from(run.is_ephemeral),
                    run.isolation.as_str(),
                    run.target_base,
                    run.target_base_commit.as_ref().map(|c| c.as_str()),
                    run.branch,
                    run.worktree,
                    run.trace_id,
                    run.status.as_str(),
                    run.cancellation_reason,
                    i64::from(run.root_cycle_count),
                    run_gen,
                    run.created_at,
                    run.completed_at,
                    attached_specs_json,
                ],
            )
            .map_err(|err| map_write_err(err, "insert runs"))?;

        for node in order_nodes_parent_first(&graph.nodes)? {
            insert_gate_node(self.conn, node)?;
        }

        for dep in &graph.dependencies {
            self.conn
                .execute(
                    "INSERT INTO task_dependencies (
                        run_id, task_ref, depends_on_workspace, depends_on_run_id, depends_on_ref, satisfied
                    ) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                    params![
                        dep.run_id.as_str(),
                        dep.task_ref.as_str(),
                        dep.depends_on_workspace,
                        dep.depends_on_run_id.as_str(),
                        dep.depends_on_ref.as_str(),
                        i64::from(dep.satisfied),
                    ],
                )
                .map_err(|err| map_write_err(err, "insert task_dependencies"))?;
        }

        for subtask in &graph.subtasks {
            upsert_subtask_row(self.conn, subtask)?;
        }

        for claim in &graph.claims {
            self.conn
                .execute(
                    "INSERT INTO gate_claims (
                        run_id, node_id, claim_revision, worker_id, session_fingerprint,
                        worktree, span_id, claim_tree, claimed_at, ended_at, outcome
                    ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)",
                    params![
                        claim.run_id.as_str(),
                        claim.node_id,
                        i64::from(claim.claim_revision),
                        claim.worker_id.as_str(),
                        claim.session_fingerprint,
                        claim.worktree,
                        claim.span_id,
                        claim.claim_tree.as_str(),
                        claim.claimed_at,
                        claim.ended_at,
                        claim.outcome.as_str(),
                    ],
                )
                .map_err(|err| map_write_err(err, "insert gate_claims"))?;
        }

        for trace in &graph.traces {
            let passed_tests_json = serialize_json(&trace.passed_tests, "passed_tests_json")?;
            let failed_tests_json = serialize_json(&trace.failed_tests, "failed_tests_json")?;
            let check_results_json = serialize_json(&trace.check_results, "check_results_json")?;
            self.conn
                .execute(
                    "INSERT INTO gate_traces (
                        run_id, node_id, claim_revision, contract_revision, execution_digest,
                        idempotency_key, command_id, command_line, action_id, test_target,
                        status, exit_code,
                        passed_tests_json, failed_tests_json, check_results_json,
                        candidate_tree_before, candidate_tree_after, log_relpath, started_at, finished_at
                    ) VALUES (
                        ?1, ?2, ?3, ?4, ?5,
                        ?6, ?7, ?8, ?9, ?10,
                        ?11, ?12,
                        ?13, ?14, ?15,
                        ?16, ?17, ?18, ?19, ?20
                    )",
                    params![
                        trace.run_id.as_str(),
                        trace.node_id,
                        i64::from(trace.claim_revision),
                        i64::from(trace.contract_revision),
                        trace.execution_digest,
                        trace.idempotency_key,
                        trace.command_id,
                        trace.command_line,
                        trace.action_id,
                        trace.test_target,
                        trace.status.as_str(),
                        trace.exit_code,
                        passed_tests_json,
                        failed_tests_json,
                        check_results_json,
                        trace.candidate_tree_before.as_str(),
                        trace.candidate_tree_after.as_ref().map(|t| t.as_str()),
                        trace.log_relpath,
                        trace.started_at,
                        trace.finished_at,
                    ],
                )
                .map_err(|err| map_write_err(err, "insert gate_traces"))?;
        }

        for artifact in &graph.artifacts {
            insert_artifact(self.conn, artifact)?;
        }

        self.significant_dirty = true;
        bump_write_seq(self.conn)?;
        Ok(())
    }

    fn admit_claim(
        &mut self,
        run_id: &RunId,
        preconditions: &StoragePreconditions,
        claim: &ClaimInsertInput,
    ) -> Result<GateClaimRecord, AcddError> {
        let expected_gen = i64::try_from(preconditions.expected_run_generation).map_err(|_| {
            AcddError::new(
                ErrorCode::BackendConflict,
                format!(
                    "expected_run_generation overflow: {}",
                    preconditions.expected_run_generation
                ),
            )
        })?;
        let empty_skip = HashSet::new();
        check_node_preconditions(
            self.conn,
            run_id,
            preconditions,
            Some(claim.node_id.as_str()),
            &empty_skip,
        )?;

        let run_changed = self
            .conn
            .execute(
                "UPDATE runs SET generation = generation + 1 WHERE run_id = ?1 AND generation = ?2",
                params![run_id.as_str(), expected_gen],
            )
            .map_err(|err| map_write_err(err, "admit_claim bump runs.generation"))?;
        if run_changed != 1 {
            return Err(AcddError::new(
                ErrorCode::BackendConflict,
                format!("admit_claim CAS conflict on runs.generation for '{run_id}'"),
            ));
        }

        // If force-claiming over an existing active claim, expected_claim_revision must be provided
        // by the pure state machine so an ordinary race cannot silently supersede an active lease.
        if preconditions.expected_claim_revision.is_some() {
            self.conn
                .execute(
                    "UPDATE gate_claims
                     SET outcome = 'superseded', ended_at = ?3
                     WHERE run_id = ?1 AND node_id = ?2 AND outcome = 'active'",
                    params![run_id.as_str(), claim.node_id, claim.claimed_at],
                )
                .map_err(|err| map_write_err(err, "admit_claim supersede active claim"))?;
        }

        let expected_node_version = preconditions
            .expected_node_versions
            .iter()
            .find(|e| e.node_id == claim.node_id)
            .map(|e| {
                i64::try_from(e.expected_version).map_err(|_| {
                    AcddError::new(
                        ErrorCode::BackendConflict,
                        format!("expected_version overflow for '{}'", claim.node_id),
                    )
                })
            })
            .transpose()?;

        let node_changed = self
            .conn
            .execute(
                "UPDATE gate_nodes SET
                    status = ?1,
                    node_version = node_version + 1,
                    claim_revision = ?2,
                    worker_id = ?3,
                    session_fingerprint = ?4,
                    worktree = ?5,
                    branch = COALESCE(?6, branch),
                    baseline_commit = COALESCE(?7, baseline_commit),
                    claim_tree = ?8,
                    active_span_id = ?9
                 WHERE run_id = ?10 AND node_id = ?11 AND (?12 IS NULL OR node_version = ?12)",
                params![
                    NodeStatus::InProgress.as_str(),
                    i64::from(claim.claim_revision),
                    claim.worker_id.as_str(),
                    claim.session_fingerprint,
                    claim.worktree,
                    claim.branch,
                    claim.baseline_commit.as_ref().map(|c| c.as_str()),
                    claim.claim_tree.as_str(),
                    claim.span_id,
                    run_id.as_str(),
                    claim.node_id,
                    expected_node_version,
                ],
            )
            .map_err(|err| map_write_err(err, "admit_claim update gate_nodes"))?;
        if node_changed != 1 {
            return Err(AcddError::new(
                ErrorCode::BackendConflict,
                format!(
                    "admit_claim CAS conflict on gate_nodes '{}/{}'",
                    run_id, claim.node_id
                ),
            ));
        }

        self.conn
            .execute(
                "INSERT INTO gate_claims (
                    run_id, node_id, claim_revision, worker_id, session_fingerprint,
                    worktree, span_id, claim_tree, claimed_at, ended_at, outcome
                ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, NULL, ?10)",
                params![
                    run_id.as_str(),
                    claim.node_id,
                    i64::from(claim.claim_revision),
                    claim.worker_id.as_str(),
                    claim.session_fingerprint,
                    claim.worktree,
                    claim.span_id,
                    claim.claim_tree.as_str(),
                    claim.claimed_at,
                    ClaimOutcome::Active.as_str(),
                ],
            )
            .map_err(|err| map_write_err(err, "admit_claim insert gate_claims"))?;
        let claim_id = self.conn.last_insert_rowid();

        self.significant_dirty = true;
        bump_write_seq(self.conn)?;

        Ok(GateClaimRecord {
            claim_id: Some(claim_id),
            run_id: run_id.clone(),
            node_id: claim.node_id.clone(),
            claim_revision: claim.claim_revision,
            worker_id: claim.worker_id.clone(),
            session_fingerprint: claim.session_fingerprint.clone(),
            worktree: claim.worktree.clone(),
            span_id: claim.span_id.clone(),
            claim_tree: claim.claim_tree.clone(),
            claimed_at: claim.claimed_at.clone(),
            ended_at: None,
            outcome: ClaimOutcome::Active,
        })
    }

    fn start_trace(
        &mut self,
        preconditions: &StoragePreconditions,
        input: &TraceStartInput,
    ) -> Result<GateTraceRecord, AcddError> {
        check_run_generation(
            self.conn,
            &input.run_id,
            preconditions.expected_run_generation,
        )?;
        let empty_skip = HashSet::new();
        check_node_preconditions(
            self.conn,
            &input.run_id,
            preconditions,
            Some(input.node_id.as_str()),
            &empty_skip,
        )?;

        self.conn
            .execute(
                "INSERT INTO gate_traces (
                    run_id, node_id, claim_revision, contract_revision, execution_digest,
                    idempotency_key, command_id, command_line, action_id, test_target,
                    status, exit_code, tests_passed, tests_failed, tests_ignored,
                    passed_tests_json, failed_tests_json, check_results_json,
                    candidate_tree_before, candidate_tree_after, log_relpath, started_at, finished_at
                ) VALUES (
                    ?1, ?2, ?3, ?4, ?5,
                    ?6, ?7, ?8, ?9, ?10,
                    'running', NULL, 0, 0, 0,
                    '[]', '[]', '[]',
                    ?11, NULL, ?12, ?13, NULL
                )",
                params![
                    input.run_id.as_str(),
                    input.node_id,
                    i64::from(input.claim_revision),
                    i64::from(input.contract_revision),
                    input.execution_digest,
                    input.idempotency_key,
                    input.command_id,
                    input.command_line,
                    input.action_id,
                    input.test_target,
                    input.candidate_tree_before.as_str(),
                    input.log_relpath,
                    input.started_at,
                ],
            )
            .map_err(|err| map_write_err(err, "start_trace insert gate_traces"))?;
        let trace_row_id = self.conn.last_insert_rowid();
        bump_write_seq(self.conn)?;

        Ok(GateTraceRecord {
            trace_row_id: Some(trace_row_id),
            run_id: input.run_id.clone(),
            node_id: input.node_id.clone(),
            claim_revision: input.claim_revision,
            contract_revision: input.contract_revision,
            execution_digest: input.execution_digest.clone(),
            idempotency_key: input.idempotency_key.clone(),
            command_id: input.command_id.clone(),
            command_line: input.command_line.clone(),
            action_id: input.action_id.clone(),
            test_target: input.test_target.clone(),
            status: TraceStatus::Running,
            exit_code: None,
            passed_tests: Vec::new(),
            failed_tests: Vec::new(),
            check_results: Vec::new(),
            candidate_tree_before: input.candidate_tree_before.clone(),
            candidate_tree_after: None,
            log_relpath: input.log_relpath.clone(),
            started_at: input.started_at.clone(),
            finished_at: None,
        })
    }

    fn finish_trace(&mut self, input: &TraceFinishInput) -> Result<(), AcddError> {
        if input.status == TraceStatus::Running {
            return Err(AcddError::new(
                ErrorCode::WorkflowSchemaInvalid,
                "finish_trace requires a non-running terminal TraceStatus",
            ));
        }
        let passed_tests_json = serialize_json(&input.passed_tests, "passed_tests_json")?;
        let failed_tests_json = serialize_json(&input.failed_tests, "failed_tests_json")?;
        let check_results_json = serialize_json(&input.check_results, "check_results_json")?;

        let changed = self
            .conn
            .execute(
                "UPDATE gate_traces SET
                    status = ?1,
                    exit_code = ?2,
                    passed_tests_json = ?3,
                    failed_tests_json = ?4,
                    check_results_json = ?5,
                    candidate_tree_after = ?6,
                    finished_at = ?7
                 WHERE trace_row_id = ?8 AND status = 'running'",
                params![
                    input.status.as_str(),
                    input.exit_code,
                    passed_tests_json,
                    failed_tests_json,
                    check_results_json,
                    input.candidate_tree_after.as_ref().map(|t| t.as_str()),
                    input.finished_at,
                    input.trace_row_id,
                ],
            )
            .map_err(|err| map_write_err(err, "finish_trace update gate_traces"))?;
        if changed != 1 {
            return Err(AcddError::new(
                ErrorCode::BackendConflict,
                format!(
                    "finish_trace failed: trace_row_id {} is missing or not in 'running' state",
                    input.trace_row_id
                ),
            ));
        }
        bump_write_seq(self.conn)?;
        Ok(())
    }

    fn mark_nodes_stale(
        &mut self,
        run_id: &RunId,
        preconditions: &StoragePreconditions,
        node_ids: &[String],
        now_utc: &str,
    ) -> Result<(), AcddError> {
        let expected_gen = i64::try_from(preconditions.expected_run_generation).map_err(|_| {
            AcddError::new(
                ErrorCode::BackendConflict,
                format!(
                    "expected_run_generation overflow: {}",
                    preconditions.expected_run_generation
                ),
            )
        })?;
        let expected_versions: HashMap<&str, u64> = preconditions
            .expected_node_versions
            .iter()
            .map(|e| (e.node_id.as_str(), e.expected_version))
            .collect();
        let target_set: HashSet<&str> = node_ids.iter().map(String::as_str).collect();
        check_node_preconditions(self.conn, run_id, preconditions, None, &target_set)?;

        let run_changed = self
            .conn
            .execute(
                "UPDATE runs SET generation = generation + 1 WHERE run_id = ?1 AND generation = ?2",
                params![run_id.as_str(), expected_gen],
            )
            .map_err(|err| map_write_err(err, "mark_nodes_stale bump runs.generation"))?;
        if run_changed != 1 {
            return Err(AcddError::new(
                ErrorCode::BackendConflict,
                format!("mark_nodes_stale CAS conflict on runs.generation for '{run_id}'"),
            ));
        }

        for node_id in node_ids {
            let patch = NodeStatusPatch {
                worker_id: Some(None),
                session_fingerprint: Some(None),
                active_span_id: Some(None),
                ..NodeStatusPatch::status_only(node_id.clone(), NodeStatus::Stale)
            };
            apply_node_patch(
                self.conn,
                run_id,
                &patch,
                expected_versions.get(node_id.as_str()).copied(),
            )?;

            self.conn
                .execute(
                    "UPDATE gate_claims
                     SET outcome = 'reopened', ended_at = ?3
                     WHERE run_id = ?1 AND node_id = ?2 AND outcome = 'active'",
                    params![run_id.as_str(), node_id, now_utc],
                )
                .map_err(|err| map_write_err(err, "mark_nodes_stale close active claim"))?;
        }

        self.significant_dirty = true;
        bump_write_seq(self.conn)?;
        Ok(())
    }

    fn apply_transition_plan(
        &mut self,
        run_id: &RunId,
        plan: &TransitionPlan,
    ) -> Result<(), AcddError> {
        let expected_versions: HashMap<&str, u64> = plan
            .preconditions
            .expected_node_versions
            .iter()
            .map(|e| (e.node_id.as_str(), e.expected_version))
            .collect();
        let patched_nodes: HashSet<&str> = plan
            .node_patches
            .iter()
            .map(|p| p.node_id.as_str())
            .collect();
        let primary_node = plan
            .preconditions
            .expected_node_versions
            .first()
            .map(|e| e.node_id.as_str())
            .or_else(|| plan.node_patches.first().map(|p| p.node_id.as_str()));

        check_node_preconditions(
            self.conn,
            run_id,
            &plan.preconditions,
            primary_node,
            &patched_nodes,
        )?;

        // Check (and optionally update/bump) runs.generation atomically.
        let needs_run_update = plan.bump_run_generation
            || plan.new_run_status.is_some()
            || plan.new_root_cycle_count.is_some()
            || plan.completed_at.is_some();

        if needs_run_update {
            let expected_gen =
                i64::try_from(plan.preconditions.expected_run_generation).map_err(|_| {
                    AcddError::new(
                        ErrorCode::BackendConflict,
                        format!(
                            "expected_run_generation overflow: {}",
                            plan.preconditions.expected_run_generation
                        ),
                    )
                })?;
            let mut sets: Vec<&'static str> = Vec::new();
            let mut values: Vec<rusqlite::types::Value> = Vec::new();
            if plan.bump_run_generation {
                sets.push("generation = generation + 1");
            }
            if let Some(status) = plan.new_run_status {
                sets.push("status = ?");
                values.push(status.as_str().to_owned().into());
            }
            if let Some(cycle_count) = plan.new_root_cycle_count {
                sets.push("root_cycle_count = ?");
                values.push(i64::from(cycle_count).into());
            }
            if let Some(ref completed_at) = plan.completed_at {
                sets.push("completed_at = ?");
                values.push(completed_at.clone().into());
            }
            let sql = format!(
                "UPDATE runs SET {} WHERE run_id = ? AND generation = ?",
                sets.join(", ")
            );
            values.push(run_id.as_str().to_owned().into());
            values.push(expected_gen.into());
            let changed = self
                .conn
                .execute(&sql, rusqlite::params_from_iter(values.iter()))
                .map_err(|err| map_write_err(err, "apply_transition_plan update runs"))?;
            if changed != 1 {
                return Err(AcddError::new(
                    ErrorCode::BackendConflict,
                    format!("apply_transition_plan CAS conflict on runs.generation for '{run_id}'"),
                ));
            }
        } else {
            check_run_generation(
                self.conn,
                run_id,
                plan.preconditions.expected_run_generation,
            )?;
        }

        for patch in &plan.node_patches {
            apply_node_patch(
                self.conn,
                run_id,
                patch,
                expected_versions.get(patch.node_id.as_str()).copied(),
            )?;
        }

        for dep in &plan.dependency_patches {
            if let Some(ref dependent) = dep.dependent_task_ref {
                self.conn
                    .execute(
                        "UPDATE task_dependencies
                         SET satisfied = ?1
                         WHERE run_id = ?2 AND task_ref = ?3 AND depends_on_run_id = ?2 AND depends_on_ref = ?4",
                        params![
                            i64::from(dep.satisfied),
                            run_id.as_str(),
                            dependent.as_str(),
                            dep.depends_on_ref.as_str(),
                        ],
                    )
                    .map_err(|err| map_write_err(err, "apply_transition_plan dependency_patch"))?;
            } else {
                self.conn
                    .execute(
                        "UPDATE task_dependencies
                         SET satisfied = ?1
                         WHERE run_id = ?2 AND depends_on_run_id = ?2 AND depends_on_ref = ?3",
                        params![
                            i64::from(dep.satisfied),
                            run_id.as_str(),
                            dep.depends_on_ref.as_str(),
                        ],
                    )
                    .map_err(|err| map_write_err(err, "apply_transition_plan dependency_patch"))?;
            }
        }

        for cp in &plan.claim_patches {
            let changed = self
                .conn
                .execute(
                    "UPDATE gate_claims
                     SET outcome = ?1, ended_at = ?2
                     WHERE run_id = ?3 AND node_id = ?4 AND claim_revision = ?5",
                    params![
                        cp.outcome.as_str(),
                        cp.ended_at,
                        run_id.as_str(),
                        cp.node_id,
                        i64::from(cp.claim_revision),
                    ],
                )
                .map_err(|err| map_write_err(err, "apply_transition_plan claim_patch"))?;
            if changed != 1 {
                return Err(AcddError::new(
                    ErrorCode::BackendConflict,
                    format!(
                        "claim_patch target missing for '{}/{}/rev-{}'",
                        run_id, cp.node_id, cp.claim_revision
                    ),
                ));
            }
        }

        for art in &plan.new_artifacts {
            insert_artifact(self.conn, art)?;
        }

        for bb in &plan.new_blackboard {
            insert_blackboard_row(self.conn, bb)?;
            self.committed_blackboard.push(bb.clone());
        }

        for bbp in &plan.blackboard_patches {
            let changed = self
                .conn
                .execute(
                    "UPDATE blackboard SET status = ?1 WHERE run_id = ?2 AND id = ?3",
                    params![bbp.status.as_str(), run_id.as_str(), bbp.id],
                )
                .map_err(|err| map_write_err(err, "apply_transition_plan blackboard_patch"))?;
            if changed != 1 {
                return Err(AcddError::new(
                    ErrorCode::BackendConflict,
                    format!("blackboard entry {} missing in run '{}'", bbp.id, run_id),
                ));
            }
        }

        for subtask in &plan.new_subtasks {
            upsert_subtask_row(self.conn, subtask)?;
        }

        if plan.significant_transition {
            self.significant_dirty = true;
        }
        bump_write_seq(self.conn)?;
        Ok(())
    }

    fn apply_sync_plan(
        &mut self,
        run_id: &RunId,
        plan: &SyncPlan,
        new_profile: Option<(&str, &str)>,
    ) -> Result<(), AcddError> {
        if !plan.added_nodes.is_empty() {
            let mut stmt = self
                .conn
                .prepare("SELECT node_id FROM gate_nodes WHERE run_id = ?1")
                .map_err(|err| map_write_err(err, "apply_sync_plan load existing node_ids"))?;
            let existing_rows = stmt
                .query_map(params![run_id.as_str()], |row| row.get::<_, String>(0))
                .map_err(|err| map_write_err(err, "apply_sync_plan query existing node_ids"))?;
            let mut existing_parents = HashSet::new();
            for row in existing_rows {
                existing_parents.insert(
                    row.map_err(|err| map_write_err(err, "apply_sync_plan read existing node_id"))?,
                );
            }
            drop(stmt);

            for node in
                order_nodes_parent_first_with_existing(&plan.added_nodes, &existing_parents)?
            {
                insert_gate_node(self.conn, node)?;
            }
        }

        self.apply_transition_plan(run_id, &plan.transition)?;

        if let Some((profile_id, profile_json)) = new_profile {
            let changed = self
                .conn
                .execute(
                    "UPDATE runs SET spec_digest = ?1, profile_id = ?2, profile_json = ?3 WHERE run_id = ?4",
                    params![plan.spec_digest, profile_id, profile_json, run_id.as_str()],
                )
                .map_err(|err| map_write_err(err, "apply_sync_plan update runs with profile"))?;
            if changed != 1 {
                return Err(AcddError::new(
                    ErrorCode::BackendConflict,
                    format!("apply_sync_plan run '{run_id}' missing"),
                ));
            }
        } else {
            let changed = self
                .conn
                .execute(
                    "UPDATE runs SET spec_digest = ?1 WHERE run_id = ?2",
                    params![plan.spec_digest, run_id.as_str()],
                )
                .map_err(|err| map_write_err(err, "apply_sync_plan update runs.spec_digest"))?;
            if changed != 1 {
                return Err(AcddError::new(
                    ErrorCode::BackendConflict,
                    format!("apply_sync_plan run '{run_id}' missing"),
                ));
            }
        }

        if !plan.seq_order_updates.is_empty() {
            for (node_id, seq_order) in &plan.seq_order_updates {
                let changed = self
                    .conn
                    .execute(
                        "UPDATE gate_nodes SET seq_order = ?1 WHERE run_id = ?2 AND node_id = ?3",
                        params![i64::from(*seq_order), run_id.as_str(), node_id],
                    )
                    .map_err(|err| map_write_err(err, "apply_sync_plan update seq_order"))?;
                if changed != 1 {
                    return Err(AcddError::new(
                        ErrorCode::BackendConflict,
                        format!("apply_sync_plan seq_order target '{run_id}/{node_id}' missing"),
                    ));
                }
            }
        }

        for dep in &plan.removed_dependencies {
            self.conn
                .execute(
                    "DELETE FROM task_dependencies
                     WHERE run_id = ?1
                       AND task_ref = ?2
                       AND depends_on_workspace = ?3
                       AND depends_on_run_id = ?4
                       AND depends_on_ref = ?5",
                    params![
                        dep.run_id.as_str(),
                        dep.task_ref.as_str(),
                        dep.depends_on_workspace,
                        dep.depends_on_run_id.as_str(),
                        dep.depends_on_ref.as_str(),
                    ],
                )
                .map_err(|err| map_write_err(err, "apply_sync_plan delete task_dependencies"))?;
        }

        for dep in &plan.added_dependencies {
            self.conn
                .execute(
                    "INSERT INTO task_dependencies (
                        run_id, task_ref, depends_on_workspace, depends_on_run_id, depends_on_ref, satisfied
                    ) VALUES (?1, ?2, ?3, ?4, ?5, ?6)
                    ON CONFLICT(run_id, task_ref, depends_on_workspace, depends_on_run_id, depends_on_ref)
                    DO UPDATE SET satisfied = excluded.satisfied",
                    params![
                        dep.run_id.as_str(),
                        dep.task_ref.as_str(),
                        dep.depends_on_workspace,
                        dep.depends_on_run_id.as_str(),
                        dep.depends_on_ref.as_str(),
                        i64::from(dep.satisfied),
                    ],
                )
                .map_err(|err| map_write_err(err, "apply_sync_plan insert task_dependencies"))?;
        }

        self.significant_dirty = true;
        bump_write_seq(self.conn)?;
        Ok(())
    }

    fn update_run_spec_id(
        &mut self,
        run_id: &RunId,
        spec_id: Option<&str>,
    ) -> Result<(), AcddError> {
        let changed = self
            .conn
            .execute(
                "UPDATE runs SET spec_id = ?1 WHERE run_id = ?2",
                params![spec_id, run_id.as_str()],
            )
            .map_err(|err| map_write_err(err, "update runs.spec_id"))?;
        if changed != 1 {
            return Err(AcddError::new(
                ErrorCode::BackendConflict,
                format!("update_run_spec_id run '{run_id}' missing"),
            ));
        }
        bump_write_seq(self.conn)?;
        Ok(())
    }

    fn update_run_target_base_commit(
        &mut self,
        run_id: &RunId,
        commit: &acdd_core::contracts::ids::CommitOid,
    ) -> Result<(), AcddError> {
        let changed = self
            .conn
            .execute(
                "UPDATE runs SET target_base_commit = ?1 WHERE run_id = ?2",
                params![commit.as_str(), run_id.as_str()],
            )
            .map_err(|err| map_write_err(err, "update runs.target_base_commit"))?;
        if changed != 1 {
            return Err(AcddError::new(
                ErrorCode::BackendConflict,
                format!("update_run_target_base_commit run '{run_id}' missing"),
            ));
        }
        self.significant_dirty = true;
        bump_write_seq(self.conn)?;
        Ok(())
    }

    fn insert_blackboard(
        &mut self,
        item: &BlackboardRecord,
    ) -> Result<BlackboardRecord, AcddError> {
        let stored = insert_blackboard_row(self.conn, item)?;
        self.committed_blackboard.push(stored.clone());
        bump_write_seq(self.conn)?;
        Ok(stored)
    }

    fn update_blackboard_status(
        &mut self,
        run_id: &RunId,
        patch: &BlackboardStatusPatch,
    ) -> Result<(), AcddError> {
        let changed = self
            .conn
            .execute(
                "UPDATE blackboard SET status = ?1 WHERE run_id = ?2 AND id = ?3",
                params![patch.status.as_str(), run_id.as_str(), patch.id],
            )
            .map_err(|err| map_write_err(err, "update_blackboard_status"))?;
        if changed != 1 {
            return Err(AcddError::new(
                ErrorCode::BackendConflict,
                format!("blackboard entry {} missing in run '{}'", patch.id, run_id),
            ));
        }
        bump_write_seq(self.conn)?;
        Ok(())
    }

    fn upsert_subtask(&mut self, subtask: &SubtaskRecord) -> Result<(), AcddError> {
        upsert_subtask_row(self.conn, subtask)?;
        bump_write_seq(self.conn)?;
        Ok(())
    }

    fn archive_and_prune_run(
        &mut self,
        preconditions: &StoragePreconditions,
        tombstone: &RunTombstoneRecord,
    ) -> Result<(), AcddError> {
        check_run_generation(
            self.conn,
            &tombstone.run_id,
            preconditions.expected_run_generation,
        )?;
        let empty_skip = HashSet::new();
        check_node_preconditions(
            self.conn,
            &tombstone.run_id,
            preconditions,
            None,
            &empty_skip,
        )?;

        let cleanup_manifest_json = serialize_json(
            &tombstone.cleanup_manifest,
            "run_tombstones.cleanup_manifest_json",
        )?;
        let tomb_gen = i64::try_from(tombstone.generation).map_err(|_| {
            AcddError::new(
                ErrorCode::WorkflowSchemaInvalid,
                format!("tombstone generation overflow: {}", tombstone.generation),
            )
        })?;

        self.conn
            .execute(
                "INSERT INTO run_tombstones (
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
                    tombstone.spec_id,
                    tombstone.title,
                    tombstone.profile_id,
                    i64::from(tombstone.is_ephemeral),
                    tomb_gen,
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
            .map_err(|err| map_write_err(err, "archive_and_prune_run insert run_tombstones"))?;

        let expected_gen = i64::try_from(preconditions.expected_run_generation).map_err(|_| {
            AcddError::new(
                ErrorCode::BackendConflict,
                format!(
                    "expected_run_generation overflow: {}",
                    preconditions.expected_run_generation
                ),
            )
        })?;
        let deleted = self
            .conn
            .execute(
                "DELETE FROM runs WHERE run_id = ?1 AND generation = ?2",
                params![tombstone.run_id.as_str(), expected_gen],
            )
            .map_err(|err| map_write_err(err, "archive_and_prune_run delete runs"))?;
        if deleted != 1 {
            return Err(AcddError::new(
                ErrorCode::BackendConflict,
                format!(
                    "archive_and_prune_run CAS conflict deleting run '{}'",
                    tombstone.run_id
                ),
            ));
        }

        self.significant_dirty = true;
        bump_write_seq(self.conn)?;
        Ok(())
    }

    fn mark_tombstone_cleaned(&mut self, run_id: &RunId) -> Result<(), AcddError> {
        write_one_tombstone(
            self.conn,
            "UPDATE run_tombstones SET cleanup_pending = 0 WHERE run_id = ?1",
            run_id,
            (
                "mark_tombstone_cleaned",
                format!("run_tombstone '{run_id}' does not exist"),
            ),
        )
    }

    fn purge_cleared_tombstone(&mut self, run_id: &RunId) -> Result<(), AcddError> {
        write_one_tombstone(
            self.conn,
            "DELETE FROM run_tombstones WHERE run_id = ?1 AND terminal_status = 'cleared'",
            run_id,
            (
                "purge_cleared_tombstone",
                format!("cleared run_tombstone '{run_id}' does not exist"),
            ),
        )?;
        self.significant_dirty = true;
        Ok(())
    }

    fn update_run_inputs_event(
        &mut self,
        run_id: &RunId,
        inputs: Option<&serde_json::Value>,
        event: Option<&serde_json::Value>,
    ) -> Result<(), AcddError> {
        let inputs_json = inputs
            .map(serde_json::to_string)
            .transpose()
            .map_err(|e| AcddError::new(ErrorCode::WorkflowSchemaInvalid, e.to_string()))?;
        let event_json = event
            .map(serde_json::to_string)
            .transpose()
            .map_err(|e| AcddError::new(ErrorCode::WorkflowSchemaInvalid, e.to_string()))?;
        self.conn
            .execute(
                "INSERT INTO swarm_inputs (run_id, node_id, inputs_json, event_json, supervisor_interventions)
                 VALUES (?1, '', ?2, ?3, 0)
                 ON CONFLICT(run_id, node_id) DO UPDATE SET inputs_json = excluded.inputs_json, event_json = excluded.event_json",
                params![run_id.as_str(), inputs_json, event_json],
            )
            .map_err(|err| map_write_err(err, "update_run_inputs_event"))?;
        bump_write_seq(self.conn)?;
        Ok(())
    }

    fn update_node_inputs(
        &mut self,
        run_id: &RunId,
        node_id: &str,
        inputs: Option<&serde_json::Value>,
    ) -> Result<(), AcddError> {
        let inputs_json = inputs
            .map(serde_json::to_string)
            .transpose()
            .map_err(|e| AcddError::new(ErrorCode::WorkflowSchemaInvalid, e.to_string()))?;
        self.conn
            .execute(
                "INSERT INTO swarm_inputs (run_id, node_id, inputs_json, event_json, supervisor_interventions)
                 VALUES (?1, ?2, ?3, NULL, 0)
                 ON CONFLICT(run_id, node_id) DO UPDATE SET inputs_json = excluded.inputs_json",
                params![run_id.as_str(), node_id, inputs_json],
            )
            .map_err(|err| map_write_err(err, "update_node_inputs"))?;
        bump_write_seq(self.conn)?;
        Ok(())
    }

    fn update_supervisor_interventions(
        &mut self,
        run_id: &RunId,
        node_id: &str,
        count: u32,
    ) -> Result<(), AcddError> {
        self.conn
            .execute(
                "INSERT INTO swarm_inputs (run_id, node_id, inputs_json, event_json, supervisor_interventions)
                 VALUES (?1, ?2, NULL, NULL, ?3)
                 ON CONFLICT(run_id, node_id) DO UPDATE SET supervisor_interventions = excluded.supervisor_interventions",
                params![run_id.as_str(), node_id, i64::from(count)],
            )
            .map_err(|err| map_write_err(err, "update_supervisor_interventions"))?;
        bump_write_seq(self.conn)?;
        Ok(())
    }
}
