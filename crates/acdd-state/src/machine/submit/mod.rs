//! Pure gate submission (`pass` vs `reject`), `independent_from` checks, trace freshness,
//! `immutable` / `need:` drift detection, `receipt: true` container closure, and DAG advancement.

use crate::machine::graph::{
    active_claim_for_node, build_preconditions, container_scope, find_node, is_post_task_root_node,
    resolve_gate_def_in_snapshot,
};
use crate::machine::inputs::{
    MachineGateDef, MachineProfileInput, MachineProofKind, SubmitEvaluation, SubmitInput,
    SwarmSubmitEvaluation,
};
use crate::machine::schedule::{
    all_non_cancelled_tasks_completed, check_post_task_integration_barrier,
};
use crate::machine::swarm::{apply_post_submit_swarm_transitions, SwarmEvalContext};
use crate::machine::verify::detect_scope_violations;
use crate::types::{
    ArtifactKind, BlackboardStatus, BlackboardStatusPatch, BlackboardTopic, ClaimOutcome,
    ClaimOutcomePatch, DependencySatisfiedPatch, GateArtifactRecord, GateNodeRecord, NodeKind,
    NodeStatus, NodeStatusPatch, PredecessorTreeExpectation, RunGraphSnapshot, RunStatus,
    SubmitAction, TraceStatus, TransitionPlan, ValidatedObservations,
};
use acdd_core::errors::{AcddError, ErrorCode};
use acdd_core::ids::{GateSelector, TreeOid, WorkerId};
use acdd_spec::SubtaskStatus;
use serde_json::json;
use std::collections::BTreeSet;

mod parallel;
mod reject;
mod review_evidence;
pub(crate) use parallel::{
    activate_node_and_parallel_children, finalize_parallel_barrier_failure,
    has_barrier_pending_siblings_pub, is_branch_in_progress, parse_findings_artifact,
    promote_parallel_window, resolve_parallel_parent, shares_parallel_ancestor,
    unlock_eligible_pending_tasks_for_patches,
};
use parallel::{handle_root_container_completion, has_barrier_pending_siblings};
use reject::evaluate_reject;
use review_evidence::validate_review_evidence;

/// Evaluate a `submit` (`pass` or `reject`) purely against `snapshot`, `profile`, and `obs`.
pub fn evaluate_submit(
    snapshot: &RunGraphSnapshot,
    profile: &MachineProfileInput,
    obs: &ValidatedObservations,
    input: &SubmitInput,
) -> Result<SubmitEvaluation, AcddError> {
    let node = crate::machine::require_claimed_in_progress(
        snapshot,
        &input.node_cursor,
        "submit",
        input.claim_revision,
        Some(&input.worker_id),
    )?;
    let node_id = node.node_id.as_str();

    let active_claim = active_claim_for_node(snapshot, node_id).ok_or_else(|| {
        AcddError::new(
            ErrorCode::BackendConflict,
            format!("node '{node_id}' has no active gate_claims record"),
        )
    })?;

    let gate = resolve_gate_def_in_snapshot(snapshot, profile, node)?;

    // Enforce `independent_from` worker inequality on both pass and reject.
    enforce_independent_from(snapshot, node, gate, &input.worker_id)?;

    match input.action {
        SubmitAction::Reject => evaluate_reject(
            snapshot,
            profile,
            node,
            gate,
            active_claim.claim_revision,
            obs,
            input,
        ),
        SubmitAction::Pass => evaluate_pass(
            snapshot,
            profile,
            obs,
            node,
            gate,
            active_claim.claim_revision,
            input,
        ),
    }
}

/// Evaluate `submit` (`pass` or `reject`) and atomically materialize newly activated
/// `swarm:` containers, evaluate `when:`, and evaluate `swarm.supervisor`.
pub(crate) fn evaluate_submit_with_swarm(
    snapshot: &RunGraphSnapshot,
    profile: &MachineProfileInput,
    obs: &ValidatedObservations,
    input: &SubmitInput,
    swarm_ctx: &SwarmEvalContext<'_>,
) -> Result<SwarmSubmitEvaluation, AcddError> {
    let evaluation = evaluate_submit(snapshot, profile, obs, input)?;
    match evaluation {
        SubmitEvaluation::MarkStaleAndReject { .. } => Ok(SwarmSubmitEvaluation {
            evaluation,
            added_nodes: Vec::new(),
            added_dependencies: Vec::new(),
            shard_inputs: Vec::new(),
            seq_order_updates: Vec::new(),
            supervisor_interventions: Vec::new(),
        }),
        SubmitEvaluation::Apply(mut plan) => {
            let node = find_node(snapshot, &input.node_cursor.to_node_id()?)?;
            let additions = apply_post_submit_swarm_transitions(
                snapshot,
                profile,
                obs,
                node,
                input.action,
                &mut plan,
                swarm_ctx,
                is_post_task_root_node,
            )?;
            Ok(SwarmSubmitEvaluation {
                evaluation: SubmitEvaluation::Apply(plan),
                added_nodes: additions.added_nodes,
                added_dependencies: additions.added_dependencies,
                shard_inputs: additions.shard_inputs,
                seq_order_updates: additions.seq_order_updates,
                supervisor_interventions: additions.supervisor_interventions,
            })
        }
    }
}

fn enforce_independent_from(
    snapshot: &RunGraphSnapshot,
    node: &GateNodeRecord,
    gate: &MachineGateDef,
    worker_id: &WorkerId,
) -> Result<(), AcddError> {
    for selector in &gate.independent_from {
        match selector {
            GateSelector::Local(gates) => {
                let target = resolve_local_selector(snapshot, node, gates)?;
                if let Some(author) = latest_accepted_or_current_worker(snapshot, target) {
                    if &author == worker_id {
                        return Err(AcddError::new(
                            ErrorCode::TaskReviewNotIndependent,
                            format!(
                                "worker '{worker_id}' cannot satisfy independent_from '{selector}' on '{}' because they authored '{}'",
                                node.node_id, target.node_id
                            ),
                        ));
                    }
                }
            }
            GateSelector::AllTasksGate(gates) => {
                let gate_suffix = gates
                    .iter()
                    .map(|g| g.as_str())
                    .collect::<Vec<_>>()
                    .join(".");
                for task_node in &snapshot.nodes {
                    if task_node.kind != NodeKind::Task || task_node.status == NodeStatus::Cancelled
                    {
                        continue;
                    }
                    let Some(ref task_ref) = task_node.task_ref else {
                        continue;
                    };
                    let expected_node_id = format!("task:{task_ref}:{gate_suffix}");
                    if let Some(target) = snapshot
                        .nodes
                        .iter()
                        .find(|n| n.node_id == expected_node_id)
                    {
                        if let Some(author) = latest_accepted_or_current_worker(snapshot, target) {
                            if &author == worker_id {
                                return Err(AcddError::new(
                                    ErrorCode::TaskReviewNotIndependent,
                                    format!(
                                        "worker '{worker_id}' cannot satisfy independent_from '{selector}' on '{}' because they authored '{}'",
                                        node.node_id, target.node_id
                                    ),
                                ));
                            }
                        }
                    }
                }
            }
        }
    }
    Ok(())
}

fn latest_accepted_or_current_worker(
    snapshot: &RunGraphSnapshot,
    target: &GateNodeRecord,
) -> Option<WorkerId> {
    if let Some(claim) = snapshot
        .claims
        .iter()
        .filter(|c| c.node_id == target.node_id && c.outcome == ClaimOutcome::Passed)
        .max_by_key(|c| c.claim_revision)
    {
        return Some(claim.worker_id.clone());
    }
    target.worker_id.clone()
}

fn resolve_local_selector<'a>(
    snapshot: &'a RunGraphSnapshot,
    node: &GateNodeRecord,
    gates: &[acdd_core::ids::GateId],
) -> Result<&'a GateNodeRecord, AcddError> {
    let joined = gates
        .iter()
        .map(|g| g.as_str())
        .collect::<Vec<_>>()
        .join(".");
    let target_node_id = match node.kind {
        NodeKind::TaskGate => {
            let task_ref = node.task_ref.as_ref().ok_or_else(|| {
                AcddError::new(
                    ErrorCode::WorkflowSchemaInvalid,
                    format!("task_gate '{}' missing task_ref", node.node_id),
                )
            })?;
            format!("task:{task_ref}:{joined}")
        }
        NodeKind::RootGate => {
            if let Some(ref parent_id) = node.parent_id {
                format!("{parent_id}.{joined}")
            } else {
                format!("root:{joined}")
            }
        }
        _ => format!("root:{joined}"),
    };

    snapshot
        .nodes
        .iter()
        .find(|n| n.node_id == target_node_id)
        .or_else(|| {
            // Fallback: try direct `root:<joined>` if local selector references a top-level root gate.
            let root_id = format!("root:{joined}");
            snapshot.nodes.iter().find(|n| n.node_id == root_id)
        })
        .ok_or_else(|| {
            AcddError::new(
                ErrorCode::WorkflowSchemaInvalid,
                format!(
                    "selector '{joined}' referenced from '{}' does not match any gate node",
                    node.node_id
                ),
            )
        })
}

fn evaluate_pass(
    snapshot: &RunGraphSnapshot,
    profile: &MachineProfileInput,
    obs: &ValidatedObservations,
    node: &GateNodeRecord,
    gate: &MachineGateDef,
    claim_revision: u32,
    input: &SubmitInput,
) -> Result<SubmitEvaluation, AcddError> {
    let current_tree = obs.current_tree.as_ref().ok_or_else(|| {
        AcddError::new(
            ErrorCode::TaskCandidateMismatch,
            format!(
                "submit --action pass on '{}' requires current_tree observation",
                node.node_id
            ),
        )
    })?;

    // 1. Scope barrier check.
    let admitted_scope = container_scope(snapshot, node);
    let is_unscoped_root = node.kind == NodeKind::RootGate && admitted_scope.is_empty();
    let scope_mode = crate::machine::scope::effective_scope_mode(snapshot, node);
    let violations = detect_scope_violations(
        snapshot,
        profile,
        obs,
        &admitted_scope,
        is_unscoped_root,
        scope_mode,
    );
    if !violations.is_empty() {
        return Err(AcddError::new(
            ErrorCode::OutOfScopeChanges,
            format!(
                "cannot submit '{}': working tree has out-of-scope changes: {}",
                node.node_id,
                violations.join(", ")
            ),
        ));
    }

    // 2. `need:` predecessor accepted_tree check (marks drifted predecessors stale BEFORE
    // returning any immutable-gate mismatch so drifted `need:` predecessors do not stay Completed).
    let mut required_predecessor_trees = Vec::new();
    let mut stale_node_ids = Vec::new();
    let mut stale_watch_ids = Vec::new();
    let is_zero_tree = |t: &TreeOid| t.as_str().bytes().all(|b| b == b'0');
    let current_is_zero = is_zero_tree(current_tree);
    for selector in &gate.need {
        let preds = resolve_need_targets(snapshot, node, selector)?;
        for pred in preds {
            stale_watch_ids.push(pred.node_id.as_str());
            if pred.status != NodeStatus::Completed {
                stale_node_ids.push(pred.node_id.clone());
                continue;
            }
            let pred_is_save_none = pred.accepted_tree.as_ref().is_some_and(&is_zero_tree);
            if pred_is_save_none {
                if let Some(ref pred_tree) = pred.accepted_tree {
                    required_predecessor_trees.push(PredecessorTreeExpectation {
                        node_id: pred.node_id.clone(),
                        expected_accepted_tree: pred_tree.clone(),
                    });
                }
                continue;
            }
            let live_tree = if current_is_zero {
                obs.predecessor_live_tree.as_ref()
            } else {
                Some(current_tree)
            };
            match (&pred.accepted_tree, live_tree) {
                (Some(pred_tree), Some(live)) if !is_zero_tree(pred_tree) && pred_tree == live => {
                    required_predecessor_trees.push(PredecessorTreeExpectation {
                        node_id: pred.node_id.clone(),
                        expected_accepted_tree: pred_tree.clone(),
                    });
                }
                _ => {
                    stale_node_ids.push(pred.node_id.clone());
                }
            }
        }
    }

    if !stale_node_ids.is_empty() {
        stale_node_ids.sort();
        stale_node_ids.dedup();
        let preconditions = build_preconditions(snapshot, &stale_watch_ids, None);
        return Ok(SubmitEvaluation::MarkStaleAndReject {
            error: AcddError::new(
                ErrorCode::TaskCandidateMismatch,
                format!(
                    "predecessor node(s) [{}] drifted from current tree '{}' and were marked stale",
                    stale_node_ids.join(", "),
                    current_tree
                ),
            ),
            stale_node_ids,
            preconditions,
        });
    }

    // 3. `save.immutable: true` check (`current_tree == claim_tree`).
    if gate.save.immutable() && node.claim_tree.as_ref() != Some(current_tree) {
        return Err(AcddError::new(
            ErrorCode::TaskCandidateMismatch,
            format!(
                "immutable gate '{}' detected working-tree drift from claim_tree ({:?} != {})",
                node.node_id, node.claim_tree, current_tree
            ),
        ));
    }

    // 4. Trace freshness + `current_tree` check.
    verify_pass_trace(
        snapshot,
        node,
        gate,
        claim_revision,
        current_tree,
        input.expected_execution_digest.as_ref(),
    )?;

    // 5. Proof evidence validation (`review` / `CustomSchema`) + `accepted_snapshot`.
    let new_artifacts =
        collect_pass_proof_artifacts(snapshot, profile, node, gate, current_tree, input, obs)?;

    // 6. Compute node, dependency, blackboard, and run transitions.
    let mut watch_ids = vec![node.node_id.as_str()];
    let mut transition = TransitionPlan {
        preconditions: build_preconditions(snapshot, &watch_ids, Some(node)),
        bump_run_generation: true,
        new_run_status: None,
        new_root_cycle_count: None,
        completed_at: None,
        node_patches: Vec::new(),
        dependency_patches: Vec::new(),
        claim_patches: Vec::new(),
        new_artifacts,
        new_blackboard: Vec::new(),
        blackboard_patches: Vec::new(),
        new_subtasks: Vec::new(),
        significant_transition: true,
    };

    let mut complete_patch = NodeStatusPatch::status_only(&node.node_id, NodeStatus::Completed);
    complete_patch.accepted_tree = Some(Some(current_tree.clone()));
    complete_patch.accepted_definition_digest = Some(Some(gate.definition_digest.clone()));
    complete_patch.worker_id = Some(Some(input.worker_id.clone()));
    complete_patch.active_span_id = Some(None);
    transition.node_patches.push(complete_patch);

    let is_leaf_swarm_gate = node.kind == NodeKind::TaskGate && gate.is_leaf_swarm();
    // Advance `pass:` target inside the same container/level.
    if !is_leaf_swarm_gate {
        if let Some(ref pass_id) = gate.pass {
            let next_node = snapshot
                .nodes
                .iter()
                .find(|n| n.parent_id == node.parent_id && n.gate_id == *pass_id)
                .ok_or_else(|| {
                    AcddError::new(
                        ErrorCode::WorkflowSchemaInvalid,
                        format!(
                            "pass target '{pass_id}' not found in container of '{}'",
                            node.node_id
                        ),
                    )
                })?;
            activate_node_and_parallel_children(
                snapshot,
                profile,
                next_node,
                &mut watch_ids,
                &mut transition.node_patches,
            );
        }
    }

    // Parallel container barrier & sliding-window `max_concurrency` promotion.
    if let Some((parent_node, parent_gate)) =
        parallel::resolve_parallel_parent(snapshot, profile, node)
    {
        let parent_id = parent_node.node_id.as_str();
        let newly_activated_sibling = transition.node_patches.iter().any(|p| {
            p.new_status == NodeStatus::Ready
                && p.node_id != node.node_id
                && snapshot
                    .nodes
                    .iter()
                    .find(|n| n.node_id == p.node_id)
                    .is_some_and(|n| n.parent_id.as_deref() == Some(parent_id))
        });
        let any_in_progress = newly_activated_sibling
            || parallel::has_in_progress_sibling_branch(
                snapshot,
                parent_id,
                &node.node_id,
                &mut watch_ids,
            );
        let has_pending_barrier =
            has_barrier_pending_siblings(snapshot, parent_id, Some(&node.node_id));
        if !any_in_progress && has_pending_barrier {
            return finalize_parallel_barrier_failure(
                snapshot,
                profile,
                parent_node,
                parent_gate,
                node,
                gate,
                claim_revision,
                ClaimOutcome::Passed,
                None,
                obs,
                profile.max_review_cycles,
                &[],
            );
        }
        if !has_pending_barrier {
            promote_parallel_window(
                snapshot,
                profile,
                parent_id,
                parent_gate,
                &node.node_id,
                &mut watch_ids,
                &mut transition.node_patches,
            );
        }
    }

    // Handle container completion & readiness fan-out for terminal/receipt gates.
    if profile.gate_closes_container(snapshot, node, gate) {
        match node.kind {
            NodeKind::TaskGate => {
                if let Some(early) = handle_task_receipt_completion(
                    snapshot,
                    profile,
                    obs,
                    node,
                    gate,
                    claim_revision,
                    current_tree,
                    input,
                    &mut watch_ids,
                    &mut transition,
                )? {
                    return Ok(early);
                }
            }
            NodeKind::RootGate => handle_root_receipt_completion(
                snapshot,
                obs,
                node,
                gate,
                current_tree,
                input,
                &mut transition,
            )?,
            _ => {}
        }
    }

    // Handle root container completion (e.g., `blueprint_synthesis.review` or `mode: parallel` container).
    if let Some(early) = handle_root_container_completion(
        snapshot,
        profile,
        obs,
        node,
        gate,
        claim_revision,
        current_tree,
        &mut watch_ids,
        &mut transition,
    )? {
        return Ok(early);
    }

    transition.preconditions = build_preconditions(snapshot, &watch_ids, Some(node));
    transition.preconditions.required_predecessor_trees = required_predecessor_trees;
    transition.claim_patches = vec![ClaimOutcomePatch {
        node_id: node.node_id.clone(),
        claim_revision,
        outcome: ClaimOutcome::Passed,
        ended_at: obs.now_utc.clone(),
    }];
    Ok(SubmitEvaluation::Apply(transition))
}

fn verify_pass_trace(
    snapshot: &RunGraphSnapshot,
    node: &GateNodeRecord,
    gate: &MachineGateDef,
    claim_revision: u32,
    current_tree: &TreeOid,
    expected_execution_digest: Option<&String>,
) -> Result<(), AcddError> {
    let needs_trace = matches!(
        gate.proof,
        MachineProofKind::Command | MachineProofKind::Call
    ) || !gate.checks.is_empty()
        || gate.command.is_some()
        || gate.call.is_some();
    if !needs_trace {
        return Ok(());
    }

    let trace = snapshot
        .traces
        .iter()
        .filter(|t| {
            t.node_id == node.node_id
                && t.claim_revision == claim_revision
                && t.status == TraceStatus::Passed
        })
        .max_by_key(|t| t.trace_row_id.unwrap_or(0))
        .ok_or_else(|| {
            AcddError::new(
                ErrorCode::TaskProofUnobserved,
                format!(
                    "missing fresh '{}' verification trace for '{}' at claim_revision {}",
                    TraceStatus::Passed,
                    node.node_id,
                    claim_revision
                ),
            )
        })?;

    if trace.contract_revision != node.contract_revision {
        return Err(AcddError::new(
            ErrorCode::TaskProofUnobserved,
            format!(
                "trace contract_revision {} is stale (current contract_revision: {})",
                trace.contract_revision, node.contract_revision
            ),
        ));
    }

    if let Some(expected_digest) = expected_execution_digest {
        if &trace.execution_digest != expected_digest {
            return Err(AcddError::new(
                ErrorCode::TaskProofUnobserved,
                format!(
                    "trace execution_digest '{}' does not match current '{}'",
                    trace.execution_digest, expected_digest
                ),
            ));
        }
    }

    if gate.save != crate::workflow::SavePolicy::None {
        let tree_after_ok = trace.candidate_tree_after.as_ref() == Some(current_tree);
        if &trace.candidate_tree_before != current_tree || !tree_after_ok {
            return Err(AcddError::new(
                ErrorCode::TaskProofUnobserved,
                format!(
                    "trace candidate trees ({} -> {:?}) do not match current_tree '{}'",
                    trace.candidate_tree_before, trace.candidate_tree_after, current_tree
                ),
            ));
        }
    }
    Ok(())
}

fn collect_pass_proof_artifacts(
    snapshot: &RunGraphSnapshot,
    profile: &MachineProfileInput,
    node: &GateNodeRecord,
    gate: &MachineGateDef,
    current_tree: &TreeOid,
    input: &SubmitInput,
    obs: &ValidatedObservations,
) -> Result<Vec<GateArtifactRecord>, AcddError> {
    let mut new_artifacts = Vec::new();
    match &gate.proof {
        MachineProofKind::Review => {
            if input.custom_evidence.is_some() {
                return Err(AcddError::new(
                    ErrorCode::WorkflowSchemaInvalid,
                    format!(
                        "proof: review on '{}' does not accept custom_evidence; pass review_evidence",
                        node.node_id
                    ),
                ));
            }
            let rev = input.review_evidence.as_ref().ok_or_else(|| {
                AcddError::new(
                    ErrorCode::WorkflowSchemaInvalid,
                    format!("proof: review on '{}' requires --evidence", node.node_id),
                )
            })?;
            validate_review_evidence(gate, rev, SubmitAction::Pass)?;
            new_artifacts.push(make_gate_artifact(
                snapshot,
                node,
                ArtifactKind::Proof,
                rev,
                input,
                obs,
                "review evidence",
            )?);
        }
        MachineProofKind::CustomSchema(schema_name) => {
            if input.review_evidence.is_some() {
                return Err(AcddError::new(
                    ErrorCode::WorkflowSchemaInvalid,
                    format!(
                        "proof schema '{schema_name}' on '{}' does not accept review_evidence; pass custom_evidence",
                        node.node_id
                    ),
                ));
            }
            let schema = profile.proof_schemas.get(schema_name).ok_or_else(|| {
                AcddError::new(
                    ErrorCode::WorkflowSchemaInvalid,
                    format!("proof schema '{schema_name}' is not declared in profile.proofs"),
                )
            })?;
            let val = input.custom_evidence.as_ref().ok_or_else(|| {
                AcddError::new(
                    ErrorCode::WorkflowSchemaInvalid,
                    format!(
                        "proof schema '{schema_name}' on '{}' requires --evidence JSON",
                        node.node_id
                    ),
                )
            })?;
            schema.validate_value(val, &format!("proof.{schema_name}"))?;
            validate_pre_task_tasks_proof(snapshot, node, schema, schema_name, val)?;
            new_artifacts.push(make_gate_artifact(
                snapshot,
                node,
                ArtifactKind::Proof,
                val,
                input,
                obs,
                "custom proof evidence",
            )?);
        }
        _ => {
            if input.review_evidence.is_some() || input.custom_evidence.is_some() {
                return Err(AcddError::new(
                    ErrorCode::WorkflowSchemaInvalid,
                    format!(
                        "gate '{}' (proof {:?}) does not accept proof --evidence JSON",
                        node.node_id, gate.proof
                    ),
                ));
            }
        }
    }

    let snapshot_payload = json!({
        "gate_id": gate.id.as_str(),
        "definition_digest": gate.definition_digest,
        "accepted_tree": current_tree.as_str(),
        "contract_revision": node.contract_revision,
    });
    new_artifacts.push(make_gate_artifact(
        snapshot,
        node,
        ArtifactKind::AcceptedSnapshot,
        &snapshot_payload,
        input,
        obs,
        "accepted_snapshot",
    )?);
    Ok(new_artifacts)
}

fn validate_pre_task_tasks_proof(
    snapshot: &RunGraphSnapshot,
    node: &GateNodeRecord,
    schema: &acdd_core::schema::SchemaDef,
    schema_name: &str,
    val: &serde_json::Value,
) -> Result<(), AcddError> {
    if !crate::machine::graph::is_pre_task_root_node(snapshot, node)
        || !schema.properties.contains_key("tasks")
    {
        return Ok(());
    }
    let expected_refs: BTreeSet<&str> = snapshot
        .nodes
        .iter()
        .filter(|n| n.kind == NodeKind::Task && n.status != NodeStatus::Cancelled)
        .filter_map(|n| n.task_ref.as_ref().map(|t| t.as_str()))
        .collect();
    if expected_refs.is_empty() {
        return Ok(());
    }
    let tasks_obj = val
        .get("tasks")
        .and_then(serde_json::Value::as_object)
        .ok_or_else(|| {
            AcddError::new(
                ErrorCode::WorkflowSchemaInvalid,
                format!("proof.{schema_name}.tasks must be an object keyed by task_ref"),
            )
        })?;
    let provided_keys: BTreeSet<&str> = tasks_obj.keys().map(String::as_str).collect();
    let missing_tasks: Vec<&str> = expected_refs.difference(&provided_keys).copied().collect();
    let unknown_tasks: Vec<&str> = provided_keys.difference(&expected_refs).copied().collect();
    if !missing_tasks.is_empty() || !unknown_tasks.is_empty() {
        return Err(AcddError::new(
            ErrorCode::WorkflowSchemaInvalid,
            format!(
                "proof.{schema_name}.tasks keys must match non-cancelled task_ref set 1:1 (missing_tasks: {missing_tasks:?}, unknown_tasks: {unknown_tasks:?}; use plain unquoted task_ref keys)"
            ),
        ));
    }
    for (tref, slice_val) in tasks_obj {
        if let Some(loc_val) = slice_val.get("max_net_loc") {
            if !loc_val.as_i64().is_some_and(|n| n >= 1) {
                return Err(AcddError::new(
                    ErrorCode::WorkflowSchemaInvalid,
                    format!("proof.{schema_name}.tasks.{tref}.max_net_loc must be >= 1"),
                ));
            }
        }
        for (arr_key, peer_key) in [
            ("incoming_seams", "source_task"),
            ("outgoing_seams", "target_task"),
        ] {
            for (idx, seam) in slice_val
                .get(arr_key)
                .and_then(serde_json::Value::as_array)
                .into_iter()
                .flatten()
                .enumerate()
            {
                if let Some(peer) = seam.get(peer_key).and_then(serde_json::Value::as_str) {
                    if !expected_refs.contains(peer) {
                        return Err(AcddError::new(
                            ErrorCode::WorkflowSchemaInvalid,
                            format!(
                                "proof.{schema_name}.tasks.{tref}.{arr_key}[{idx}].{peer_key} '{peer}' does not match any non-cancelled task_ref in {expected_refs:?}"
                            ),
                        ));
                    }
                }
            }
        }
    }
    Ok(())
}

fn make_gate_artifact<T: serde::Serialize>(
    snapshot: &RunGraphSnapshot,
    node: &GateNodeRecord,
    kind: ArtifactKind,
    payload: &T,
    input: &SubmitInput,
    obs: &ValidatedObservations,
    label: &str,
) -> Result<GateArtifactRecord, AcddError> {
    Ok(GateArtifactRecord {
        run_id: snapshot.run.run_id.clone(),
        node_id: node.node_id.clone(),
        claim_revision: node.claim_revision,
        kind,
        payload_json: serde_json::to_string(payload).map_err(|err| {
            AcddError::new(
                ErrorCode::WorkflowSchemaInvalid,
                format!("failed to serialize {label}: {err}"),
            )
        })?,
        snapshot_commit: input.snapshot_commit.clone(),
        created_at: obs.now_utc.clone(),
    })
}

#[allow(clippy::too_many_arguments)]
fn handle_task_receipt_completion<'a>(
    snapshot: &'a RunGraphSnapshot,
    profile: &MachineProfileInput,
    obs: &ValidatedObservations,
    node: &'a GateNodeRecord,
    gate: &MachineGateDef,
    claim_revision: u32,
    current_tree: &TreeOid,
    input: &SubmitInput,
    watch_ids: &mut Vec<&'a str>,
    transition: &mut TransitionPlan,
) -> Result<Option<SubmitEvaluation>, AcddError> {
    let parent_id = node.parent_id.as_deref().ok_or_else(|| {
        AcddError::new(
            ErrorCode::WorkflowSchemaInvalid,
            format!("task_gate '{}' has no parent task container", node.node_id),
        )
    })?;
    let parent_task = find_node(snapshot, parent_id)?;
    let task_ref = parent_task.task_ref.as_ref().ok_or_else(|| {
        AcddError::new(
            ErrorCode::WorkflowSchemaInvalid,
            format!("task container '{parent_id}' missing task_ref"),
        )
    })?;
    watch_ids.push(parent_task.node_id.as_str());

    for sub in snapshot
        .subtasks
        .iter()
        .filter(|s| s.node_id == parent_task.node_id)
    {
        if !matches!(
            sub.status,
            SubtaskStatus::Completed | SubtaskStatus::Cancelled
        ) {
            return Err(AcddError::new(
                ErrorCode::GateVerificationFailed,
                format!(
                    "cannot complete task '{task_ref}': subtask '{}' is '{}' (expected completed or cancelled)",
                    sub.subtask_ref, sub.status
                ),
            ));
        }
        if !sub
            .evidence
            .as_deref()
            .is_some_and(|e| !e.trim().is_empty())
        {
            return Err(AcddError::new(
                ErrorCode::GateVerificationFailed,
                format!(
                    "cannot complete task '{task_ref}': subtask '{}' missing non-empty evidence",
                    sub.subtask_ref
                ),
            ));
        }
    }

    let mut task_patch = NodeStatusPatch::status_only(&parent_task.node_id, NodeStatus::Completed);
    // Preserve the latest non-zero accepted_tree from the parent task or a completed sibling gate
    // when the closing gate itself uses `save: none` (zero TreeOid), so `TASK_NOT_INTEGRATED`
    // and branch landing cannot be bypassed by a state-only `deliver` gate.
    let is_non_zero = |t: &TreeOid| !t.as_str().bytes().all(|b| b == b'0');
    let effective_accepted_tree = if is_non_zero(current_tree) {
        current_tree.clone()
    } else if let Some(prev) = parent_task
        .accepted_tree
        .as_ref()
        .filter(|t| is_non_zero(t))
    {
        prev.clone()
    } else {
        snapshot
            .nodes
            .iter()
            .filter(|n| {
                n.kind == NodeKind::TaskGate
                    && n.parent_id.as_deref() == Some(parent_task.node_id.as_str())
                    && n.status == NodeStatus::Completed
            })
            .filter_map(|n| n.accepted_tree.as_ref().filter(|t| is_non_zero(t)))
            .next_back()
            .cloned()
            .unwrap_or_else(|| current_tree.clone())
    };
    task_patch.accepted_tree = Some(Some(effective_accepted_tree));
    let mut inv = parent_task.invariants.clone();
    for v in &input.verified_invariants {
        if !inv.verified.contains(v) {
            inv.verified.push(v.clone());
        }
    }
    task_patch.invariants = Some(inv.clone());
    transition.node_patches.push(task_patch);

    for sibling in &snapshot.nodes {
        if sibling.kind == NodeKind::TaskGate
            && sibling.parent_id.as_deref() == Some(parent_task.node_id.as_str())
            && sibling.node_id != node.node_id
            && sibling.status == NodeStatus::Pending
        {
            watch_ids.push(sibling.node_id.as_str());
            transition.node_patches.push(NodeStatusPatch::status_only(
                &sibling.node_id,
                NodeStatus::Cancelled,
            ));
        }
    }

    transition
        .dependency_patches
        .push(DependencySatisfiedPatch {
            depends_on_ref: task_ref.clone(),
            dependent_task_ref: None,
            satisfied: true,
        });

    let receipt_payload = json!({
        "run_id": snapshot.run.run_id.as_str(),
        "node_cursor": input.node_cursor.to_string(),
        "gate_id": node.gate_id,
        "worker_id": input.worker_id.as_str(),
        "claim_revision": node.claim_revision,
        "contract_revision": node.contract_revision,
        "candidate_tree": current_tree.as_str(),
        "committed_oid": input.snapshot_commit.as_ref().map(|c| c.as_str()),
        "accepted_at": obs.now_utc,
        "rollup": {
            "verified_invariants": inv,
            "review_summary": input.summary,
        }
    });
    transition.new_artifacts.push(make_gate_artifact(
        snapshot,
        node,
        ArtifactKind::Receipt,
        &receipt_payload,
        input,
        obs,
        "task receipt",
    )?);

    parallel::unblock_newly_ready_tasks(
        snapshot,
        profile,
        task_ref,
        obs,
        watch_ids,
        &mut transition.node_patches,
    );

    parallel::complete_swarm_container_and_advance(
        snapshot,
        profile,
        obs,
        node,
        gate,
        parent_task,
        claim_revision,
        current_tree,
        watch_ids,
        transition,
    )
}

fn handle_root_receipt_completion(
    snapshot: &RunGraphSnapshot,
    obs: &ValidatedObservations,
    node: &GateNodeRecord,
    gate: &MachineGateDef,
    current_tree: &TreeOid,
    input: &SubmitInput,
    transition: &mut TransitionPlan,
) -> Result<(), AcddError> {
    if is_post_task_root_node(snapshot, node) {
        if !all_non_cancelled_tasks_completed(snapshot) {
            return Err(AcddError::new(
                ErrorCode::GateVerificationFailed,
                "cannot close root receipt gate before all non-cancelled tasks complete",
            ));
        }
        check_post_task_integration_barrier(snapshot, obs)?;
    }

    let receipt_payload = json!({
        "run_id": snapshot.run.run_id.as_str(),
        "node_cursor": input.node_cursor.to_string(),
        "gate_id": gate.id.as_str(),
        "worker_id": input.worker_id.as_str(),
        "claim_revision": node.claim_revision,
        "contract_revision": node.contract_revision,
        "candidate_tree": current_tree.as_str(),
        "committed_oid": input.snapshot_commit.as_ref().map(|c| c.as_str()),
        "accepted_at": obs.now_utc,
        "rollup": {
            "verified_invariants": {
                "applicable": input.verified_invariants,
                "verified": input.verified_invariants,
            },
            "review_summary": input.summary,
        }
    });
    transition.new_artifacts.push(make_gate_artifact(
        snapshot,
        node,
        ArtifactKind::Receipt,
        &receipt_payload,
        input,
        obs,
        "root receipt",
    )?);

    if gate.pass.is_none() && node.parent_id.is_none() {
        transition.new_run_status = Some(RunStatus::Completed);
        transition.completed_at = Some(obs.now_utc.clone());
    }
    Ok(())
}

/// Pure helper to compute blackboard status patches when closing a container at `receipt: true`.
pub fn plan_container_blackboard_cleanup(
    snapshot: &RunGraphSnapshot,
    container_node_id: &str,
    items: &[crate::types::BlackboardRecord],
) -> Vec<BlackboardStatusPatch> {
    let owned_node_ids: BTreeSet<&str> = snapshot
        .nodes
        .iter()
        .filter(|n| {
            n.node_id == container_node_id || n.parent_id.as_deref() == Some(container_node_id)
        })
        .map(|n| n.node_id.as_str())
        .collect();

    let mut patches = Vec::new();
    for item in items {
        let Some(id) = item.id else {
            continue;
        };
        if !matches!(
            item.status,
            BlackboardStatus::Open | BlackboardStatus::Acknowledged
        ) {
            continue;
        }
        let in_container = item
            .node_id
            .as_deref()
            .is_some_and(|nid| owned_node_ids.contains(nid));
        if !in_container {
            continue;
        }
        let new_status = match item.topic {
            BlackboardTopic::Notes | BlackboardTopic::Draft => BlackboardStatus::Resolved,
            BlackboardTopic::Deferred => BlackboardStatus::CarriedOver,
            _ => continue,
        };
        patches.push(BlackboardStatusPatch {
            id,
            status: new_status,
        });
    }
    patches
}

pub(crate) fn resolve_need_targets<'a>(
    snapshot: &'a RunGraphSnapshot,
    node: &GateNodeRecord,
    selector: &GateSelector,
) -> Result<Vec<&'a GateNodeRecord>, AcddError> {
    match selector {
        GateSelector::Local(gates) => Ok(vec![resolve_local_selector(snapshot, node, gates)?]),
        GateSelector::AllTasksGate(gates) => {
            let suffix = gates
                .iter()
                .map(|g| g.as_str())
                .collect::<Vec<_>>()
                .join(".");
            let mut out = Vec::new();
            for task_node in &snapshot.nodes {
                if task_node.kind != NodeKind::Task || task_node.status == NodeStatus::Cancelled {
                    continue;
                }
                if let Some(ref task_ref) = task_node.task_ref {
                    let nid = format!("task:{task_ref}:{suffix}");
                    if let Some(found) = snapshot.nodes.iter().find(|n| n.node_id == nid) {
                        out.push(found);
                    }
                }
            }
            if out.is_empty() {
                return Err(AcddError::new(
                    ErrorCode::WorkflowSchemaInvalid,
                    format!("need selector '{selector}' matched no task gates"),
                ));
            }
            Ok(out)
        }
    }
}
