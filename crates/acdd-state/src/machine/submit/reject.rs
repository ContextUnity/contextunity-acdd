//! Rejection evaluation: structured findings, attempt and cumulative review-cycle escalation, and declarative `fail:` routing.

use super::eval_ctx::{Attempt, EvalCtx};
use super::parallel::{
    compute_reset_gate_id, finalize_parallel_barrier_failure, reset_reentry_before_anchor,
    resolve_fail_route, FindingsMeta,
};
use crate::machine::graph::build_preconditions;
use crate::machine::inputs::{SubmitEvaluation, SubmitInput};
use crate::types::{ClaimOutcome, ClaimOutcomePatch, NodeStatus, TransitionPlan};
use acdd_core::errors::{AcddError, ErrorCode};

fn validate_rejection_findings(
    findings: &crate::types::RejectionFindings,
) -> Result<(), AcddError> {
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
    Ok(())
}

fn evaluate_parallel_reject(
    ctx: EvalCtx<'_>,
    attempt: Attempt<'_>,
    (parent_node, parent_gate): (
        &crate::types::GateNodeRecord,
        &crate::machine::inputs::MachineGateDef,
    ),
    findings: &crate::types::RejectionFindings,
    latest_trace_row_id: Option<i64>,
) -> Result<SubmitEvaluation, AcddError> {
    let EvalCtx {
        snapshot,
        profile,
        obs,
        swarm_ctx,
    } = ctx;
    let Attempt {
        node,
        gate,
        claim_revision,
    } = attempt;
    let child_reset_context = parent_gate
        .fail
        .as_ref()
        .map(|r| (parent_node, r))
        .or_else(|| gate.fail.as_ref().map(|r| (node, r)))
        .map(|(anchor, routing)| {
            resolve_fail_route(
                snapshot,
                profile,
                anchor,
                routing,
                &findings.kind,
                swarm_ctx,
            )
            .map(|res| res.reset_context)
        })
        .transpose()?
        .unwrap_or(false);
    let mut watch_ids = vec![node.node_id.as_str(), parent_node.node_id.as_str()];
    if super::parallel::has_in_progress_sibling_branch(
        snapshot,
        parent_node.node_id.as_str(),
        node.node_id.as_str(),
        &mut watch_ids,
    ) {
        let artifact = super::parallel::build_findings_artifact(
            &snapshot.run.run_id,
            node.node_id.as_str(),
            claim_revision,
            findings,
            FindingsMeta {
                reset_worker_context: child_reset_context,
                barrier_pending: Some(true),
                trace_row_id: latest_trace_row_id,
                ..FindingsMeta::default()
            },
            &obs.now_utc,
        )?;
        let mut park_patch =
            crate::machine::clear_claim_patch(node.node_id.as_str(), NodeStatus::Pending, true);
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
    finalize_parallel_barrier_failure(
        ctx,
        (parent_node, parent_gate),
        attempt,
        ClaimOutcome::Rejected,
        Some(findings),
        &[],
    )
}

pub(super) fn evaluate_reject(
    ctx: EvalCtx<'_>,
    attempt: Attempt<'_>,
    input: &SubmitInput,
) -> Result<SubmitEvaluation, AcddError> {
    let EvalCtx {
        snapshot,
        profile,
        obs,
        swarm_ctx,
    } = ctx;
    let Attempt {
        node,
        gate,
        claim_revision,
    } = attempt;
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
    validate_rejection_findings(findings)?;

    if input.custom_evidence.is_some() {
        return Err(AcddError::new(
            ErrorCode::WorkflowSchemaInvalid,
            format!(
                "submit --action reject on '{}' does not accept custom proof evidence",
                node.node_id
            ),
        ));
    }

    let latest_trace_row_id = snapshot
        .traces
        .iter()
        .filter(|t| t.node_id == node.node_id && t.claim_revision == claim_revision)
        .max_by_key(|t| t.trace_row_id.unwrap_or(0))
        .and_then(|t| t.trace_row_id);

    if let Some(parent) = super::parallel::resolve_parallel_parent(snapshot, profile, node)? {
        return evaluate_parallel_reject(ctx, attempt, parent, findings, latest_trace_row_id);
    }

    let is_leaf_swarm_gate = node.task_ref.is_some() && gate.is_leaf_swarm();
    let resolved_route = if is_leaf_swarm_gate {
        None
    } else if let Some(ref routing) = gate.fail {
        Some(resolve_fail_route(
            snapshot,
            profile,
            node,
            routing,
            &findings.kind,
            swarm_ctx,
        )?)
    } else {
        None
    };
    let reset_worker_context = resolved_route.as_ref().is_some_and(|r| r.reset_context);
    let reset_gate_id = resolved_route
        .as_ref()
        .map(|r| compute_reset_gate_id(snapshot, profile, node, r, swarm_ctx))
        .transpose()?
        .flatten();

    let artifact = super::parallel::build_findings_artifact(
        &snapshot.run.run_id,
        node.node_id.as_str(),
        claim_revision,
        findings,
        FindingsMeta {
            reset_worker_context,
            reset_gate_id,
            trace_row_id: latest_trace_row_id,
            ..FindingsMeta::default()
        },
        &obs.now_utc,
    )?;

    let new_attempt = node.attempt + 1;
    let is_top_level_root = node.parent_id.is_none();
    let (new_root_cycle_count, new_cycle_count, cycle_exceeded) = if resolved_route.is_some() {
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

    let mut plan = TransitionPlan::new(build_preconditions(snapshot, &[], Some(node)));
    plan.push_claim_patch(ClaimOutcomePatch {
        node_id: node.node_id.clone(),
        claim_revision,
        outcome: ClaimOutcome::Rejected,
        ended_at: obs.now_utc.clone(),
    });
    plan.push_artifact(artifact);
    let mut watch_ids = vec![node.node_id.as_str()];

    if escalated {
        let mut patch =
            crate::machine::clear_claim_patch(node.node_id.as_str(), NodeStatus::Escalated, false);
        patch.attempt = Some(new_attempt);
        patch.cycle_count = new_cycle_count;
        plan.push_node_patch(patch);
    } else if let Some(ref resolved) = resolved_route {
        let target = crate::machine::verify::reset_fail_target_and_intermediates(
            snapshot,
            profile,
            node,
            resolved.fail_id.as_str(),
            true,
            &mut watch_ids,
            &mut plan,
        )?;
        reset_reentry_before_anchor(
            snapshot,
            profile,
            node,
            resolved,
            swarm_ctx,
            &mut watch_ids,
            &mut plan,
        )?;

        if target.node_id != node.node_id {
            let mut cur_patch =
                crate::machine::clear_claim_patch(node.node_id.as_str(), NodeStatus::Pending, true);
            cur_patch.attempt = Some(new_attempt);
            cur_patch.cycle_count = new_cycle_count;
            plan.push_node_patch(cur_patch);
        } else if let Some(mut first) = plan.node_patches.first().cloned() {
            first.attempt = Some(new_attempt);
            first.cycle_count = new_cycle_count;
            plan.merge_node_patch(first);
        }
    } else {
        // Reject without explicit `fail:`: keep node ready for retry.
        let mut cur_patch =
            crate::machine::clear_claim_patch(node.node_id.as_str(), NodeStatus::Ready, false);
        cur_patch.attempt = Some(new_attempt);
        plan.push_node_patch(cur_patch);
    }

    plan.preconditions
        .expect_snapshot_versions(snapshot, &watch_ids);
    Ok(SubmitEvaluation::Apply(TransitionPlan {
        new_root_cycle_count,
        ..plan
    }))
}
