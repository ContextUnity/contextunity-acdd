//! Run-level row writers for `SqliteTx`: full run-graph insertion and transition-plan run,
//! dependency, and claim updates.

use super::tx_ops::{map_write_err, order_nodes_parent_first, serialize_json, SqliteTx};
use crate::types::{RunGraphSnapshot, TransitionPlan};
use acdd_core::contracts::ids::RunId;
use acdd_core::errors::{AcddError, ErrorCode};
use rusqlite::params;

impl SqliteTx<'_> {
    pub(super) fn insert_graph_rows(&self, graph: &RunGraphSnapshot) -> Result<(), AcddError> {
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
                    run.profile_id.as_str(),
                    run.profile_json,
                    run.spec_path,
                    run.spec_id.as_ref().map(|s| s.as_str()),
                    run.spec_digest,
                    i64::from(run.is_ephemeral),
                    run.isolation.as_str(),
                    run.target_base,
                    run.target_base_commit.as_ref().map(|c| c.as_str()),
                    run.branch,
                    run.worktree,
                    run.trace_id.to_string(),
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
            self.insert_gate_node(node)?;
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
            self.upsert_subtask_row(subtask)?;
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
                        claim.node_id.as_str(),
                        i64::from(claim.claim_revision),
                        claim.worker_id.as_str(),
                        claim.session_fingerprint,
                        claim.worktree,
                        claim.span_id.to_string(),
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
                        trace.node_id.as_str(),
                        i64::from(trace.claim_revision),
                        i64::from(trace.contract_revision),
                        trace.execution_digest,
                        trace.idempotency_key,
                        trace.command_id.as_ref().map(|s| s.as_str()),
                        trace.command_line,
                        trace.action_id.as_ref().map(|s| s.as_str()),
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
            self.insert_artifact(artifact)?;
        }
        Ok(())
    }

    pub(super) fn apply_run_transition_update(
        &self,
        run_id: &RunId,
        plan: &TransitionPlan,
    ) -> Result<(), AcddError> {
        let needs_run_update = plan.bump_run_generation
            || plan.new_run_status.is_some()
            || plan.new_root_cycle_count.is_some()
            || plan.completed_at.is_some();
        if !needs_run_update {
            return self.check_run_generation(run_id, plan.preconditions.expected_run_generation);
        }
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
        Ok(())
    }

    pub(super) fn apply_dependency_and_claim_patches(
        &self,
        run_id: &RunId,
        plan: &TransitionPlan,
    ) -> Result<(), AcddError> {
        for dep in &plan.dependency_patches {
            if let Some(ref dependent) = dep.dependent_task_ref {
                self.conn.execute(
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
                        cp.node_id.as_str(),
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
        Ok(())
    }
}
