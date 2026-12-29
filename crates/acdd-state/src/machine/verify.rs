//! Pure verification evaluation, RFC-8785 `execution_digest` computation, scope barrier checks,
//! universal `proof: command` exit-code validation, and mechanical `fail:` routing.

use crate::machine::gate::membrane::{detect_scope_violations, Membrane};
use crate::machine::graph::{
    active_claim_for_node, build_preconditions, container_scope, resolve_gate_def_in_snapshot,
};
use crate::machine::inputs::{
    ActionExecutionOutcome, MachineGateDef, MachineProfileInput, MachineProofKind,
    VerifyEvaluation, VerifyInput,
};
use crate::types::{
    ClaimOutcome, ClaimOutcomePatch, GateNodeRecord, NodeStatus, RunGraphSnapshot,
    TraceFinishInput, TraceStartInput, TraceStatus, TransitionPlan, ValidatedObservations,
};
use acdd_core::config::{DEFAULT_CODE_DB, DEFAULT_STATE_DB};
use acdd_core::errors::{AcddError, ErrorCode};
use acdd_core::format::json::canonical_json_sha256;
use acdd_core::path_policy::WorkspacePathPolicy;
use serde::Serialize;
use serde_json::Value;

/// Structured inputs hashed via RFC-8785 SHA-256 into `gate_traces.execution_digest`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExecutionDigestInput {
    /// Active `contract_revision` of the claimed node.
    pub contract_revision: u32,
    /// Canonical digest of the `GateDef`.
    pub gate_def_digest: String,
    /// Effective admitted scope (`scope ∪ extended_scope`).
    pub admitted_scope: Vec<String>,
    /// Deterministic resolved command lines/patterns.
    pub resolved_commands: Vec<String>,
    /// Optional `--test` target.
    pub test_target: Option<String>,
    /// JSON `with:` parameters passed to `call:`.
    pub call_with: Value,
    /// JSON check definitions/parameters (`[[qualified, params], ...]`).
    pub checks_params: Value,
    /// Optional live code-map index generation salt.
    pub index_generation: Option<String>,
    /// Optional live worktree files digest salt.
    pub live_files_digest: Option<String>,
}

#[derive(Serialize)]
struct ExecutionDigestPayload<'a> {
    contract_revision: u32,
    gate_def_digest: &'a str,
    admitted_scope: &'a [String],
    resolved_commands: &'a [String],
    test_target: &'a Option<String>,
    call_with: &'a Value,
    checks_params: &'a Value,
    index_generation: &'a Option<String>,
    live_files_digest: &'a Option<String>,
}

#[derive(Serialize)]
struct CheckParamEntry<'a> {
    name: &'a str,
    params: &'a Value,
}

/// Serialize gate check definitions deterministically for `execution_digest` hashing.
pub(crate) fn serialize_checks_params(checks: &[crate::machine::inputs::MachineCheckDef]) -> Value {
    let entries: Vec<CheckParamEntry<'_>> = checks
        .iter()
        .map(|c| CheckParamEntry {
            name: &c.qualified_name,
            params: &c.params,
        })
        .collect();
    serde_json::to_value(entries).unwrap_or_else(|_| Value::Array(Vec::new()))
}

/// Compute the deterministic RFC-8785 SHA-256 `execution_digest`.
pub fn compute_execution_digest(input: &ExecutionDigestInput) -> Result<String, AcddError> {
    let payload = serde_json::to_value(ExecutionDigestPayload {
        contract_revision: input.contract_revision,
        gate_def_digest: &input.gate_def_digest,
        admitted_scope: &input.admitted_scope,
        resolved_commands: &input.resolved_commands,
        test_target: &input.test_target,
        call_with: &input.call_with,
        checks_params: &input.checks_params,
        index_generation: &input.index_generation,
        live_files_digest: &input.live_files_digest,
    })
    .map_err(|err| {
        AcddError::new(
            ErrorCode::WorkflowSchemaInvalid,
            format!("failed to serialize execution digest payload: {err}"),
        )
    })?;
    Ok(canonical_json_sha256(&payload))
}

/// Evaluate a verification observation purely against the claimed node's gate contract.
pub fn evaluate_verify(
    snapshot: &RunGraphSnapshot,
    profile: &MachineProfileInput,
    obs: &ValidatedObservations,
    input: &VerifyInput,
) -> Result<VerifyEvaluation, AcddError> {
    let node = crate::machine::require_claimed_in_progress(
        snapshot,
        &input.node_cursor,
        "verify",
        input.claim_revision,
        input.worker_id.as_ref(),
    )?;

    let gate = resolve_gate_def_in_snapshot(snapshot, profile, node)?;
    let admitted_scope = container_scope(snapshot, node);
    let checks_params = serialize_checks_params(&gate.checks);

    let execution_digest = compute_execution_digest(&ExecutionDigestInput {
        contract_revision: node.contract_revision,
        gate_def_digest: gate.definition_digest.clone(),
        admitted_scope: admitted_scope.clone(),
        resolved_commands: input.resolved_commands.clone(),
        test_target: input.test_target.clone(),
        call_with: gate.with_params.clone(),
        checks_params,
        index_generation: input.index_generation.clone(),
        live_files_digest: input.live_files_digest.clone(),
    })?;

    let idempotency_key = gate.call.as_ref().map(|_| {
        format!(
            "{}:{}:{}:{}",
            snapshot.run.run_id, node.node_id, node.claim_revision, execution_digest
        )
    });

    let trace_start = TraceStartInput {
        run_id: snapshot.run.run_id.clone(),
        node_id: node.node_id.clone(),
        claim_revision: node.claim_revision,
        contract_revision: node.contract_revision,
        execution_digest: execution_digest.clone(),
        idempotency_key,
        command_id: input.command_id.clone(),
        command_line: input.command_line.clone(),
        action_id: input.action_id.clone(),
        test_target: input.test_target.clone(),
        candidate_tree_before: input.exec_obs.candidate_tree_before.clone(),
        log_relpath: input.log_relpath.clone(),
        started_at: input.started_at.clone(),
    };

    let (trace_status, outcome) =
        classify_verify_outcome(snapshot, profile, obs, node, gate, &admitted_scope, input);

    let trace_finish = TraceFinishInput {
        trace_row_id: 0,
        status: trace_status,
        exit_code: input.exec_obs.exit_code,
        passed_tests: Vec::new(),
        failed_tests: Vec::new(),
        check_results: input.exec_obs.check_results.clone(),
        candidate_tree_after: input.exec_obs.candidate_tree_after.clone(),
        execution_digest: Some(execution_digest.clone()),
        finished_at: obs.now_utc.clone(),
    };

    let preconditions = build_preconditions(snapshot, &[node.node_id.as_str()], Some(node));

    let failure_transition = match (
        &outcome,
        gate.agent.as_ref(),
        gate.fail.as_ref().and_then(|f| f.default_target()),
    ) {
        (Err(err), None, Some(fail_id))
            if err.code != ErrorCode::MutatingActionUncertainOutcome =>
        {
            Some(build_mechanical_failure_transition(
                snapshot, profile, node, gate, fail_id, obs,
            )?)
        }
        _ => None,
    };

    Ok(VerifyEvaluation {
        execution_digest,
        trace_start,
        trace_finish,
        preconditions,
        outcome,
        failure_transition,
    })
}

/// Resolve the effective `WorkspacePathPolicy` from shell observations (preserving configured
/// custom `state_db`/`code_db` overrides and active managed spec/archive paths).
pub(crate) fn effective_path_policy(
    snapshot: &RunGraphSnapshot,
    obs: &ValidatedObservations,
) -> WorkspacePathPolicy {
    let mut policy = obs.path_policy.clone().unwrap_or_else(|| {
        WorkspacePathPolicy::new(
            snapshot.run.spec_path.iter().cloned(),
            DEFAULT_STATE_DB,
            DEFAULT_CODE_DB,
        )
    });
    if let Some(ref spec_path) = snapshot.run.spec_path {
        if let Some(norm) = acdd_core::path_policy::normalize_rel_path(spec_path) {
            policy.engine_managed_paths.insert(norm);
        }
    }
    policy
}

fn classify_verify_outcome(
    snapshot: &RunGraphSnapshot,
    profile: &MachineProfileInput,
    obs: &ValidatedObservations,
    node: &GateNodeRecord,
    gate: &MachineGateDef,
    admitted_scope: &[String],
    input: &VerifyInput,
) -> (TraceStatus, Result<(), AcddError>) {
    let exec = &input.exec_obs;
    if let Some(ActionExecutionOutcome::UncertainCrash) = exec.action_outcome {
        return (
            TraceStatus::Aborted,
            Err(AcddError::new(
                ErrorCode::MutatingActionUncertainOutcome,
                format!(
                    "mutating domain action crashed mid-execution on '{}' without recoverable lookup result",
                    node.node_id
                ),
            )),
        );
    }

    let barrier = Membrane::policy_for_node(snapshot, node, gate, admitted_scope);
    let scope_violations = detect_scope_violations(snapshot, profile, obs, barrier);
    if !scope_violations.is_empty() {
        return (
            TraceStatus::ScopeViolation,
            Err(AcddError::new(
                ErrorCode::OutOfScopeChanges,
                format!(
                    "working tree changes outside admitted scope for '{}': {}",
                    node.node_id,
                    scope_violations.join(", ")
                ),
            )),
        );
    }

    if exec.aborted {
        return (
            TraceStatus::Aborted,
            Err(AcddError::new(
                ErrorCode::GateVerificationFailed,
                format!("verification aborted on '{}'", node.node_id),
            )),
        );
    }
    if exec.timed_out {
        return (
            TraceStatus::TimedOut,
            Err(AcddError::new(
                ErrorCode::GateVerificationFailed,
                format!("verification timed out on '{}'", node.node_id),
            )),
        );
    }

    if let Some(ActionExecutionOutcome::Failed(ref msg)) = exec.action_outcome {
        return (
            TraceStatus::Failed,
            Err(AcddError::new(
                ErrorCode::GateVerificationFailed,
                format!("domain action failed on '{}': {msg}", node.node_id),
            )),
        );
    }

    match &gate.proof {
        MachineProofKind::Command
        | MachineProofKind::Call
        | MachineProofKind::None
        | MachineProofKind::CustomSchema(_) => {
            if matches!(gate.proof, MachineProofKind::Command) || gate.command.is_some() {
                if let Err(err) = verify_command_success(node, input) {
                    return (TraceStatus::Failed, Err(err));
                }
            }
            if (matches!(gate.proof, MachineProofKind::Call) || gate.call.is_some())
                && !matches!(exec.action_outcome, Some(ActionExecutionOutcome::Succeeded))
            {
                return (
                    TraceStatus::Failed,
                    Err(AcddError::new(
                        ErrorCode::GateVerificationFailed,
                        format!("gate '{}' requires successful call execution", node.node_id),
                    )),
                );
            }
            if let Err(err) = verify_required_checks(gate, &exec.check_results) {
                return (TraceStatus::CheckFailed, Err(err));
            }
            (TraceStatus::Passed, Ok(()))
        }
    }
}

fn verify_command_success(node: &GateNodeRecord, input: &VerifyInput) -> Result<(), AcddError> {
    let exec = &input.exec_obs;
    if exec.exit_code != Some(0) {
        return Err(AcddError::new(
            ErrorCode::GateVerificationFailed,
            format!(
                "command on '{}' exited with {:?} (expected 0)",
                node.node_id, exec.exit_code
            ),
        ));
    }

    Ok(())
}

fn verify_required_checks(
    gate: &MachineGateDef,
    observed: &[crate::types::CheckResultRecord],
) -> Result<(), AcddError> {
    let mut used = vec![false; observed.len()];
    for req in &gate.checks {
        let Some((domain, check)) = req.qualified_name.split_once('.') else {
            return Err(AcddError::new(
                ErrorCode::WorkflowSchemaInvalid,
                format!("invalid check identifier '{}'", req.qualified_name),
            ));
        };
        let Some(pos) = observed
            .iter()
            .enumerate()
            .position(|(idx, r)| !used[idx] && r.domain == domain && r.check == check)
        else {
            return Err(AcddError::new(
                ErrorCode::GateVerificationFailed,
                format!(
                    "required domain check '{}' was not executed",
                    req.qualified_name
                ),
            ));
        };
        used[pos] = true;
        let rec = &observed[pos];
        if !rec.passed {
            return Err(AcddError::new(
                ErrorCode::GateVerificationFailed,
                format!(
                    "domain check '{}' failed: {}",
                    req.qualified_name, rec.summary
                ),
            ));
        }
    }
    Ok(())
}

pub(super) fn reset_fail_target_and_intermediates<'a>(
    snapshot: &'a RunGraphSnapshot,
    profile: &MachineProfileInput,
    node: &GateNodeRecord,
    fail_id: &str,
    clear_mid_claims: bool,
    watch_ids: &mut Vec<&'a str>,
    plan: &mut TransitionPlan,
) -> Result<&'a GateNodeRecord, AcddError> {
    let target = crate::machine::graph::resolve_relative_gate_target(snapshot, node, fail_id)
        .filter(|t| {
            !super::tree::patch::is_precompleted_skip(snapshot, &plan.node_patches, t)
                && t.status != NodeStatus::Cancelled
        })
        .ok_or_else(|| {
            AcddError::new(
                ErrorCode::WorkflowSchemaInvalid,
                format!(
                    "fail target '{fail_id}' not found in container of '{}'",
                    node.node_id
                ),
            )
        })?;
    super::tree::patch::reset_subtree(
        snapshot,
        target,
        NodeStatus::Ready,
        true,
        Some(node.node_id.as_str()),
        watch_ids,
        plan,
    );
    super::submit::parallel::activate_node_and_parallel_children(
        snapshot, profile, target, watch_ids, plan,
    )?;

    if target.seq_order <= node.seq_order {
        for mid in &snapshot.nodes {
            if mid.parent_id == target.parent_id
                && mid.seq_order > target.seq_order
                && mid.seq_order < node.seq_order
                && mid.node_id != node.node_id
            {
                super::tree::patch::reset_subtree(
                    snapshot,
                    mid,
                    NodeStatus::Pending,
                    clear_mid_claims,
                    Some(node.node_id.as_str()),
                    watch_ids,
                    plan,
                );
            }
        }
    }
    Ok(target)
}

fn build_mechanical_failure_transition(
    snapshot: &RunGraphSnapshot,
    profile: &MachineProfileInput,
    node: &GateNodeRecord,
    gate: &MachineGateDef,
    fail_id: &str,
    obs: &ValidatedObservations,
) -> Result<TransitionPlan, AcddError> {
    let is_top_level_root = node.parent_id.is_none();
    let (mut new_root_cycle_count, mut new_node_cycle_count, exceeded) = if is_top_level_root {
        let next_cycle = snapshot.run.root_cycle_count + 1;
        (Some(next_cycle), None, next_cycle >= gate.max_attempts)
    } else {
        let next_cycle = node.cycle_count + 1;
        (None, Some(next_cycle), next_cycle >= gate.max_attempts)
    };
    let candidate = gate.on_exhausted.as_deref().map(|tid| (node, tid));
    let (escalated, exhaustion_target) =
        crate::machine::submit::exhaustion::resolve_exhaustion_decision(
            snapshot,
            profile,
            node,
            crate::machine::submit::exhaustion::ExhaustionMode::MechanicalFailure,
            exceeded,
            candidate,
        )?;
    if exhaustion_target.is_some() {
        if is_top_level_root {
            new_root_cycle_count = Some(0);
        } else {
            new_node_cycle_count = Some(0);
        }
    }

    let mut plan = TransitionPlan::new(build_preconditions(snapshot, &[], Some(node)));
    if let Some(active) = active_claim_for_node(snapshot, node.node_id.as_str()) {
        plan.push_claim_patch(ClaimOutcomePatch {
            node_id: node.node_id.clone(),
            claim_revision: active.claim_revision,
            outcome: ClaimOutcome::Rejected,
            ended_at: obs.now_utc.clone(),
        });
    }

    let mut watch_ids = vec![node.node_id.as_str()];

    let cleared_patch = |status: NodeStatus, reset_attempt: bool| {
        let mut patch = super::clear_claim_patch(node.node_id.as_str(), status, false);
        patch.cycle_count = new_node_cycle_count;
        if reset_attempt {
            patch.attempt = Some(0);
        }
        patch
    };

    if escalated {
        plan.push_node_patch(cleared_patch(NodeStatus::Escalated, false));
    } else {
        let target_id = exhaustion_target.map_or(fail_id, |t| t.gate_id.as_str());
        let reset_attempt = exhaustion_target.is_some();
        let target = reset_fail_target_and_intermediates(
            snapshot,
            profile,
            node,
            target_id,
            reset_attempt,
            &mut watch_ids,
            &mut plan,
        )?;
        if let Some(ex_target) = exhaustion_target {
            let resolved = crate::machine::submit::parallel::ResolvedFailRoute {
                fail_id: &ex_target.gate_id,
                target: ex_target,
                reset_context: true,
            };
            crate::machine::submit::parallel::reset_reentry_before_anchor(
                snapshot,
                profile,
                node,
                &resolved,
                None,
                &mut watch_ids,
                &mut plan,
            )?;
        }

        if target.node_id != node.node_id {
            plan.push_node_patch(cleared_patch(NodeStatus::Pending, reset_attempt));
        } else if let Some(mut first) = plan.node_patches.first().cloned() {
            // Self-loop fallback (rare, update cycle_count on target_patch).
            first.cycle_count = new_node_cycle_count;
            plan.merge_node_patch(first);
        }
    }

    plan.preconditions
        .expect_snapshot_versions(snapshot, &watch_ids);
    Ok(TransitionPlan {
        new_root_cycle_count,
        ..plan
    })
}

#[cfg(test)]
mod tests {
    use super::evaluate_verify;
    use crate::machine::inputs::{
        ActionExecutionOutcome, MachineGateDef, MachineGitPolicy, MachineProfileInput,
        MachineProofKind, VerifyExecutionObservation, VerifyInput,
    };
    use crate::types::{
        ClaimOutcome, GateClaimRecord, GateNodeRecord, IsolationMode, NodeKind, NodeStatus,
        RunGraphSnapshot, RunRecord, RunStatus, SaveAction, TraceStatus, ValidatedObservations,
    };
    use acdd_core::contracts::ids::{
        GateId, NodeCursor, RunId, RunName, TaskRef, TreeOid, WorkerId,
    };
    use acdd_core::spec::InvariantsState;
    use serde_json::json;
    use std::collections::{BTreeMap, BTreeSet};

    #[test]
    fn command_and_call_checks_verification_matrix() {
        let run_id = RunId::new("run-verify-call").expect("run_id");
        let t1 = TaskRef::new("T1").expect("task_ref");
        let build_gate = GateId::new("build").expect("gate_id");
        let node_id = "task:T1:build";
        let tree_oid = TreeOid::new("0".repeat(40)).expect("tree");

        let snapshot = RunGraphSnapshot {
            run: RunRecord {
                run_id: run_id.clone(),
                run_name: RunName::new("run-verify-call").expect("run_name"),
                collection: None,
                workspace: "/tmp/ws".to_owned(),
                profile_id: acdd_core::contracts::ids::ProfileId::new("code").unwrap(),
                profile_json: "{}".to_owned(),
                spec_path: None,
                spec_id: None,
                spec_digest: "d".to_owned(),
                attached_specs: Vec::new(),
                is_ephemeral: false,
                isolation: IsolationMode::InPlace,
                target_base: None,
                target_base_commit: None,
                branch: None,
                worktree: None,
                trace_id: "0123456789abcdef0123456789abcdef"
                    .parse()
                    .expect("valid trace id"),
                status: RunStatus::Active,
                cancellation_reason: None,
                root_cycle_count: 0,
                generation: 1,
                created_at: "2026-01-01T00:00:00Z".to_owned(),
                completed_at: None,
            },
            nodes: vec![
                GateNodeRecord {
                    run_id: run_id.clone(),
                    node_id: acdd_core::contracts::ids::NodeId::new("task:T1").unwrap(),
                    parent_id: None,
                    kind: NodeKind::Container,
                    task_ref: Some(t1.clone()),
                    gate_id: acdd_core::contracts::ids::NodeGateId::task_container(),
                    seq_order: 1,
                    status: NodeStatus::InProgress,
                    node_version: 1,
                    isolation: IsolationMode::InPlace,
                    attempt: 1,
                    cycle_count: 0,
                    max_attempts: 3,
                    claim_revision: 1,
                    contract_revision: 1,
                    worker_id: None,
                    session_fingerprint: None,
                    branch: None,
                    worktree: None,
                    baseline_commit: None,
                    claim_tree: Some(tree_oid.clone()),
                    accepted_tree: None,
                    accepted_definition_digest: None,
                    tags: vec![],
                    invariants: InvariantsState::default(),
                    scope: vec!["src/**".to_owned()],
                    extended_scope: vec![],
                    active_span_id: None,
                    last_session_id: None,
                    reuse_count: 0,
                    last_context_tokens: None,
                },
                GateNodeRecord {
                    run_id: run_id.clone(),
                    node_id: acdd_core::contracts::ids::NodeId::new(node_id).unwrap(),
                    parent_id: Some(acdd_core::contracts::ids::NodeId::new("task:T1").unwrap()),
                    kind: NodeKind::Gate,
                    task_ref: Some(t1.clone()),
                    gate_id: acdd_core::contracts::ids::NodeGateId::new("build").unwrap(),
                    seq_order: 2,
                    status: NodeStatus::InProgress,
                    node_version: 1,
                    isolation: IsolationMode::InPlace,
                    attempt: 1,
                    cycle_count: 0,
                    max_attempts: 3,
                    claim_revision: 1,
                    contract_revision: 1,
                    worker_id: Some(WorkerId::new("w1").expect("worker_id")),
                    session_fingerprint: None,
                    branch: None,
                    worktree: None,
                    baseline_commit: None,
                    claim_tree: Some(tree_oid.clone()),
                    accepted_tree: None,
                    accepted_definition_digest: None,
                    tags: vec![],
                    invariants: InvariantsState::default(),
                    scope: vec![],
                    extended_scope: vec![],
                    active_span_id: None,
                    last_session_id: None,
                    reuse_count: 0,
                    last_context_tokens: None,
                },
            ],
            dependencies: vec![],
            claims: vec![GateClaimRecord {
                claim_id: Some(1),
                run_id,
                node_id: acdd_core::contracts::ids::NodeId::new(node_id).unwrap(),
                claim_revision: 1,
                worker_id: WorkerId::new("w1").expect("worker_id"),
                session_fingerprint: None,
                worktree: "/tmp/ws".to_owned(),
                span_id: "0123456789abcdef".parse().expect("valid span id"),
                claim_tree: tree_oid.clone(),
                claimed_at: "2026-01-01T00:00:00Z".to_owned(),
                ended_at: None,
                outcome: ClaimOutcome::Active,
            }],
            traces: vec![],
            artifacts: vec![],
            subtasks: vec![],
        };

        let obs = ValidatedObservations {
            current_tree: Some(tree_oid.clone()),
            container_tree: Some(tree_oid.clone()),
            now_utc: "2026-01-01T00:00:05Z".to_owned(),
            ..ValidatedObservations::default()
        };

        // Proof::Call with `command` enforces zero-exit, and duplicate checks match 1:1.
        use crate::machine::inputs::MachineCheckDef;
        use crate::types::CheckResultRecord;

        let chk = |passed: bool| CheckResultRecord {
            domain: "code".to_owned(),
            check: "seam".to_owned(),
            passed,
            summary: if passed {
                "ok".to_owned()
            } else {
                "fail".to_owned()
            },
            diagnostics: Vec::new(),
            execution_digest_salt: None,
        };
        let call_cases = [
            // (has_command, exit_code, action_outcome, checks_count, observed_checks, exp_pass, exp_trace)
            (
                true,
                Some(1),
                Some(ActionExecutionOutcome::Succeeded),
                0,
                vec![],
                false,
                TraceStatus::Failed,
            ),
            (
                true,
                Some(0),
                Some(ActionExecutionOutcome::Succeeded),
                0,
                vec![],
                true,
                TraceStatus::Passed,
            ),
            (
                false,
                None,
                Some(ActionExecutionOutcome::Succeeded),
                2,
                vec![chk(true), chk(false)],
                false,
                TraceStatus::CheckFailed,
            ),
            (
                false,
                None,
                Some(ActionExecutionOutcome::Succeeded),
                2,
                vec![chk(true)],
                false,
                TraceStatus::CheckFailed,
            ),
            (
                false,
                None,
                Some(ActionExecutionOutcome::Succeeded),
                2,
                vec![chk(true), chk(true)],
                true,
                TraceStatus::Passed,
            ),
        ];

        for (
            idx,
            (has_cmd, exit_code, action_outcome, checks_count, check_results, exp_pass, exp_trace),
        ) in call_cases.into_iter().enumerate()
        {
            let mut gate = MachineGateDef::minimal(build_gate.clone());
            gate.proof = MachineProofKind::Call;
            gate.call = Some("http.deploy".to_owned());
            gate.command = has_cmd.then(|| "build_check".to_owned());
            gate.checks = (0..checks_count)
                .map(|i| MachineCheckDef {
                    qualified_name: "code.seam".to_owned(),
                    params: json!({ "idx": i }),
                })
                .collect();
            let profile = MachineProfileInput {
                profile_id: acdd_core::contracts::ids::ProfileId::new("code").unwrap(),
                profile_json: "{}".to_owned(),
                git: MachineGitPolicy::default(),
                default_save: SaveAction::Commit,
                protected_paths: Vec::new(),
                tags: BTreeSet::from(["default".to_owned()]),
                proof_schemas: BTreeMap::new(),
                max_review_cycles: 3,
                gates: vec![MachineGateDef {
                    swarm: Some(acdd_core::SwarmDef {
                        over: acdd_core::WithSource::Expr("spec.tasks".to_owned()),
                        gates: vec![gate],
                        max_concurrency: None,
                        supervisor: None,
                    }),
                    ..MachineGateDef::minimal(GateId::new("tasks").expect("gate_id"))
                }],
            };
            let input = VerifyInput {
                node_cursor: NodeCursor::task(t1.clone(), vec![build_gate.clone()]),
                worker_id: Some(WorkerId::new("w1").expect("worker_id")),
                claim_revision: Some(1),
                test_target: None,
                command_id: has_cmd
                    .then(|| acdd_core::contracts::ids::CommandId::new("build_check").unwrap()),
                command_line: has_cmd.then(|| "cargo test".to_owned()),
                resolved_commands: Vec::new(),
                action_id: Some(acdd_core::contracts::ids::ActionId::new("http.deploy").unwrap()),
                index_generation: None,
                live_files_digest: None,
                log_relpath: ".acdd/run/log.txt".to_owned(),
                started_at: "2026-01-01T00:00:00Z".to_owned(),
                exec_obs: VerifyExecutionObservation {
                    timed_out: false,
                    aborted: false,
                    exit_code,
                    stderr_tail: String::new(),
                    check_results,
                    action_outcome,
                    candidate_tree_before: tree_oid.clone(),
                    candidate_tree_after: Some(tree_oid.clone()),
                },
            };
            let eval = evaluate_verify(&snapshot, &profile, &obs, &input)
                .expect("evaluate_verify returns structured VerifyEvaluation");
            assert_eq!(
                eval.outcome.is_ok(),
                exp_pass,
                "call_case[{idx}]: {:?}",
                eval.outcome
            );
            assert_eq!(eval.trace_finish.status, exp_trace, "call_case[{idx}]");
        }

        // Custom state_db/code_db overrides and APFS case-variant protected_paths in detect_scope_violations.
        let custom_policy = acdd_core::path_policy::WorkspacePathPolicy::new(
            Vec::<String>::new(),
            "var/custom-state.sqlite",
            "var/custom-code.sqlite",
        );
        let mut custom_profile = MachineProfileInput {
            profile_id: acdd_core::contracts::ids::ProfileId::new("code").unwrap(),
            profile_json: "{}".to_owned(),
            git: MachineGitPolicy::default(),
            default_save: SaveAction::Commit,
            protected_paths: vec!["Cargo.toml".to_owned()],
            tags: BTreeSet::from(["default".to_owned()]),
            proof_schemas: BTreeMap::new(),
            max_review_cycles: 3,
            gates: Vec::new(),
        };
        let scope = vec!["**".to_owned()];
        let strict_gate = MachineGateDef::minimal(build_gate.clone());
        let strict_node = &snapshot.nodes[1];
        let mut unscoped_root_node = strict_node.clone();
        unscoped_root_node.task_ref = None;
        unscoped_root_node.parent_id = None;
        unscoped_root_node.kind = NodeKind::Gate;
        unscoped_root_node.scope = Vec::new();
        for &(changed, unscoped_root, expect_violation) in &[
            ("var/custom-state.sqlite", false, true),
            ("var/custom-state.sqlite-wal", false, true),
            ("VAR/CUSTOM-CODE.SQLITE", false, true),
            ("CARGO.TOML", false, true),
            ("CARGO.TOML", true, true),
            ("var/allowed.rs", false, false),
            ("var/allowed.rs", true, false),
        ] {
            let custom_obs = ValidatedObservations {
                changed_paths: vec![changed.to_owned()],
                path_policy: Some(custom_policy.clone()),
                ..ValidatedObservations::default()
            };
            let (node, admitted): (&GateNodeRecord, &[String]) = if unscoped_root {
                (&unscoped_root_node, &[])
            } else {
                (strict_node, &scope)
            };
            let barrier = crate::machine::gate::membrane::Membrane::policy_for_node(
                &snapshot,
                node,
                &strict_gate,
                admitted,
            );
            let v = crate::machine::gate::membrane::detect_scope_violations(
                &snapshot,
                &custom_profile,
                &custom_obs,
                barrier,
            );
            assert_eq!(
                !v.is_empty(),
                expect_violation,
                "detect_scope_violations({changed:?}, unscoped={unscoped_root})"
            );
        }
        // ScopeMode::Lazy admits non-protected out-of-scope paths while keeping protected_paths blocked.
        let mut lazy_snapshot = snapshot.clone();
        lazy_snapshot.run.isolation = IsolationMode::Worktree;
        lazy_snapshot.nodes[0].isolation = IsolationMode::Worktree;
        lazy_snapshot.nodes[1].isolation = IsolationMode::Worktree;
        let lazy_obs = ValidatedObservations {
            changed_paths: vec!["src/outside.rs".to_owned(), "Cargo.toml".to_owned()],
            path_policy: Some(custom_policy),
            ..ValidatedObservations::default()
        };
        let lazy_admitted = ["src/only_a.rs".to_owned()];
        let lazy_barrier = crate::machine::gate::membrane::Membrane::policy_for_node(
            &lazy_snapshot,
            &lazy_snapshot.nodes[1],
            &strict_gate,
            &lazy_admitted,
        );
        let lazy_violations = crate::machine::gate::membrane::detect_scope_violations(
            &lazy_snapshot,
            &custom_profile,
            &lazy_obs,
            lazy_barrier,
        );
        assert_eq!(lazy_violations, vec!["Cargo.toml".to_owned()]);
        custom_profile.protected_paths.clear();
    }
}
