//! Rejection evaluation: structured findings, attempt and cumulative review-cycle escalation, and `fail`/`fail_drift` routing.

use super::parallel::finalize_parallel_barrier_failure;
use super::review_evidence::validate_review_evidence;
use crate::machine::graph::build_preconditions;
use crate::machine::inputs::{
    MachineGateDef, MachineProfileInput, MachineProofKind, SubmitEvaluation, SubmitInput,
};
use crate::types::{
    ClaimOutcome, ClaimOutcomePatch, GateNodeRecord, NodeStatus, RejectionKind, RunGraphSnapshot,
    SubmitAction, TransitionPlan, ValidatedObservations,
};
use acdd_core::errors::{AcddError, ErrorCode};

pub(super) fn evaluate_reject(
    snapshot: &RunGraphSnapshot,
    profile: &MachineProfileInput,
    node: &GateNodeRecord,
    gate: &MachineGateDef,
    claim_revision: u32,
    obs: &ValidatedObservations,
    input: &SubmitInput,
) -> Result<SubmitEvaluation, AcddError> {
    let max_review_cycles = profile.max_review_cycles;
    let findings = input.rejection_findings.as_ref().ok_or_else(|| {
        AcddError::new(
            ErrorCode::WorkflowSchemaInvalid,
            format!(
                "submit --action reject on '{}' requires structured rejection findings",
                node.node_id
            ),
        )
    })?;

    if findings.summary.trim().is_empty() || findings.items.is_empty() {
        return Err(AcddError::new(
            ErrorCode::WorkflowSchemaInvalid,
            "rejection findings must include a non-empty summary and at least one finding item",
        ));
    }
    for (idx, item) in findings.items.iter().enumerate() {
        if item.message.trim().is_empty() || item.remediation.trim().is_empty() {
            return Err(AcddError::new(
                ErrorCode::WorkflowSchemaInvalid,
                format!(
                    "rejection finding item [{idx}] must include non-empty message and remediation"
                ),
            ));
        }
    }

    if input.custom_evidence.is_some() {
        return Err(AcddError::new(
            ErrorCode::WorkflowSchemaInvalid,
            format!(
                "submit --action reject on '{}' does not accept custom proof evidence",
                node.node_id
            ),
        ));
    }
    if let Some(ref rev) = input.review_evidence {
        if !matches!(gate.proof, MachineProofKind::Review) {
            return Err(AcddError::new(
                ErrorCode::WorkflowSchemaInvalid,
                format!(
                    "unexpected review_evidence on '{}' with proof kind {:?}",
                    node.node_id, gate.proof
                ),
            ));
        }
        validate_review_evidence(gate, rev, SubmitAction::Reject)?;
    }

    let latest_trace_row_id = snapshot
        .traces
        .iter()
        .filter(|t| t.node_id == node.node_id && t.claim_revision == claim_revision)
        .max_by_key(|t| t.trace_row_id.unwrap_or(0))
        .and_then(|t| t.trace_row_id);

    let reset_gate_id = (findings.kind == RejectionKind::ArchitecturalDrift)
        .then(|| gate.fail.as_deref().unwrap_or(node.gate_id.as_str()));

    if let Some((parent_node, parent_gate)) =
        super::parallel::resolve_parallel_parent(snapshot, profile, node)
    {
        let mut watch_ids = vec![node.node_id.as_str(), parent_node.node_id.as_str()];
        let has_in_flight = super::parallel::has_in_progress_sibling_branch(
            snapshot,
            parent_node.node_id.as_str(),
            &node.node_id,
            &mut watch_ids,
        );
        if has_in_flight {
            let artifact = super::parallel::build_findings_artifact(
                &snapshot.run.run_id,
                &node.node_id,
                claim_revision,
                findings,
                reset_gate_id,
                Some(true),
                latest_trace_row_id,
                &obs.now_utc,
            )?;
            let mut park_patch =
                crate::machine::clear_claim_patch(&node.node_id, NodeStatus::Pending, true);
            park_patch.attempt = Some(node.attempt + 1);
            let preconditions = build_preconditions(snapshot, &watch_ids, Some(node));
            return Ok(SubmitEvaluation::Apply(TransitionPlan {
                preconditions,
                bump_run_generation: true,
                new_run_status: None,
                new_root_cycle_count: None,
                completed_at: None,
                node_patches: vec![park_patch],
                dependency_patches: Vec::new(),
                claim_patches: vec![ClaimOutcomePatch {
                    node_id: node.node_id.clone(),
                    claim_revision,
                    outcome: ClaimOutcome::Rejected,
                    ended_at: obs.now_utc.clone(),
                }],
                new_artifacts: vec![artifact],
                new_blackboard: Vec::new(),
                blackboard_patches: Vec::new(),
                new_subtasks: Vec::new(),
                significant_transition: true,
            }));
        }
        return finalize_parallel_barrier_failure(
            snapshot,
            profile,
            parent_node,
            parent_gate,
            node,
            gate,
            claim_revision,
            ClaimOutcome::Rejected,
            Some(findings),
            obs,
            max_review_cycles,
            &[],
        );
    }

    let artifact = super::parallel::build_findings_artifact(
        &snapshot.run.run_id,
        &node.node_id,
        claim_revision,
        findings,
        reset_gate_id,
        None,
        latest_trace_row_id,
        &obs.now_utc,
    )?;

    let is_leaf_swarm_gate = node.task_ref.is_some() && gate.is_leaf_swarm();
    let target_fail_id = if is_leaf_swarm_gate {
        None
    } else if findings.kind == RejectionKind::ArchitecturalDrift {
        gate.fail_drift
            .as_ref()
            .filter(|id| {
                crate::machine::graph::resolve_relative_gate_target(snapshot, node, id.as_str())
                    .is_some()
            })
            .or(gate.fail.as_ref())
    } else {
        gate.fail.as_ref()
    };

    let new_attempt = node.attempt + 1;
    let is_top_level_root = node.parent_id.is_none();
    let (new_root_cycle_count, new_cycle_count, cycle_exceeded) = if target_fail_id.is_some() {
        if is_top_level_root {
            let next_rc = snapshot.run.root_cycle_count + 1;
            (Some(next_rc), None, next_rc >= gate.max_attempts)
        } else {
            let next_cc = node.cycle_count + 1;
            (None, Some(next_cc), next_cc >= gate.max_attempts)
        }
    } else {
        (None, None, false)
    };

    // `INV-CUMULATIVE-REVIEW-LOOP`: this rejection adds one persisted findings cycle to the task.
    let review_loop_exhausted =
        crate::machine::task_review_cycles(snapshot, node, max_review_cycles)
            .is_some_and(|cycles| cycles.count.saturating_add(1) >= cycles.limit);
    let escalated = new_attempt >= gate.max_attempts || cycle_exceeded || review_loop_exhausted;

    let mut watch_ids = vec![node.node_id.as_str()];
    let mut node_patches = Vec::new();

    if escalated {
        let mut patch =
            crate::machine::clear_claim_patch(&node.node_id, NodeStatus::Escalated, false);
        patch.attempt = Some(new_attempt);
        patch.cycle_count = new_cycle_count;
        node_patches.push(patch);
    } else if let Some(fail_id) = target_fail_id {
        let target = crate::machine::verify::reset_fail_target_and_intermediates(
            snapshot,
            node,
            fail_id,
            true,
            &mut watch_ids,
            &mut node_patches,
        )?;

        if target.seq_order > node.seq_order {
            if let Some(ref fallback_fail_id) = gate.fail {
                // `fail_drift` targets placed after `node` (e.g. `rearchitect`): also reset
                // `gate.fail` (`build`) and intermediate gates (`< node.seq_order`) to `Pending`.
                let fb_node = crate::machine::graph::resolve_relative_gate_target(
                    snapshot,
                    node,
                    fallback_fail_id.as_str(),
                )
                .ok_or_else(|| {
                    AcddError::new(
                        ErrorCode::WorkflowSchemaInvalid,
                        format!(
                            "fail target '{fallback_fail_id}' not found in container of '{}'",
                            node.node_id
                        ),
                    )
                })?;
                for prev in &snapshot.nodes {
                    if prev.parent_id == fb_node.parent_id
                        && prev.seq_order >= fb_node.seq_order
                        && prev.seq_order < node.seq_order
                        && prev.node_id != target.node_id
                        && prev.node_id != node.node_id
                    {
                        crate::machine::tree::reset_subtree(
                            snapshot,
                            prev,
                            NodeStatus::Pending,
                            true,
                            Some(&node.node_id),
                            &mut watch_ids,
                            &mut node_patches,
                        );
                    }
                }
            }
        }

        if target.node_id != node.node_id {
            let mut cur_patch =
                crate::machine::clear_claim_patch(&node.node_id, NodeStatus::Pending, true);
            cur_patch.attempt = Some(new_attempt);
            cur_patch.cycle_count = new_cycle_count;
            node_patches.push(cur_patch);
        } else if let Some(first) = node_patches.first_mut() {
            first.attempt = Some(new_attempt);
            first.cycle_count = new_cycle_count;
        }
    } else {
        // Reject without explicit `fail:`: keep node ready for retry.
        let mut cur_patch =
            crate::machine::clear_claim_patch(&node.node_id, NodeStatus::Ready, false);
        cur_patch.attempt = Some(new_attempt);
        node_patches.push(cur_patch);
    }

    let preconditions = build_preconditions(snapshot, &watch_ids, Some(node));

    Ok(SubmitEvaluation::Apply(TransitionPlan {
        preconditions,
        bump_run_generation: true,
        new_run_status: None,
        new_root_cycle_count,
        completed_at: None,
        node_patches,
        dependency_patches: Vec::new(),
        claim_patches: vec![ClaimOutcomePatch {
            node_id: node.node_id.clone(),
            claim_revision,
            outcome: ClaimOutcome::Rejected,
            ended_at: obs.now_utc.clone(),
        }],
        new_artifacts: vec![artifact],
        new_blackboard: Vec::new(),
        blackboard_patches: Vec::new(),
        new_subtasks: Vec::new(),
        significant_transition: true,
    }))
}
