//! Consolidated parallel barrier failure reset and escalation handling.

use super::helpers::{
    build_findings_artifact, node_has_barrier_pending, parse_findings_artifact,
    subtree_activation_limit, StoredFindingsArtifact,
};
use crate::machine::graph::{
    active_claim_for_node, build_preconditions, resolve_gate_def_in_snapshot,
};
use crate::machine::inputs::{MachineGateDef, MachineProfileInput, SubmitEvaluation};
use crate::types::{
    ArtifactKind, ClaimOutcome, ClaimOutcomePatch, GateNodeRecord, NodeKind, NodeStatus,
    NodeStatusPatch, RejectionFindings, RejectionKind, RunGraphSnapshot, TransitionPlan,
    ValidatedObservations,
};
use acdd_core::errors::AcddError;

fn reset_barrier_subtree<'a>(
    snapshot: &'a RunGraphSnapshot,
    profile: &MachineProfileInput,
    node: &'a GateNodeRecord,
    status: NodeStatus,
    current_attempt: (&str, u32),
    watch_ids: &mut Vec<&'a str>,
    node_patches: &mut Vec<NodeStatusPatch>,
) {
    watch_ids.push(node.node_id.as_str());
    let mut patch = crate::machine::clear_claim_patch(&node.node_id, status, true);
    if node_has_barrier_pending(snapshot, node) {
        patch.claim_revision = Some(node.claim_revision + 1);
    }
    if node.node_id == current_attempt.0 {
        patch.attempt = Some(current_attempt.1);
    }
    node_patches.push(patch);

    if !matches!(node.kind, NodeKind::Container | NodeKind::Task) {
        return;
    }

    let limit = if status == NodeStatus::Ready {
        subtree_activation_limit(snapshot, profile, node)
    } else {
        0
    };
    let mut grandchildren: Vec<&GateNodeRecord> = snapshot
        .nodes
        .iter()
        .filter(|n| n.parent_id.as_deref() == Some(node.node_id.as_str()))
        .collect();
    grandchildren.sort_by_key(|n| n.seq_order);
    for (idx, grandchild) in grandchildren.into_iter().enumerate() {
        let grand_status = if idx < limit {
            NodeStatus::Ready
        } else {
            NodeStatus::Pending
        };
        reset_barrier_subtree(
            snapshot,
            profile,
            grandchild,
            grand_status,
            current_attempt,
            watch_ids,
            node_patches,
        );
    }
}

fn settle_escalated_subtree<'a>(
    snapshot: &'a RunGraphSnapshot,
    node: &'a GateNodeRecord,
    settled_status: NodeStatus,
    completed_ids: &[&str],
    now_utc: &str,
    watch_ids: &mut Vec<&'a str>,
    patches: &mut (&mut Vec<NodeStatusPatch>, &mut Vec<ClaimOutcomePatch>),
) {
    if completed_ids.contains(&node.node_id.as_str()) {
        return;
    }
    if !matches!(
        node.status,
        NodeStatus::Completed | NodeStatus::Cancelled | NodeStatus::Escalated
    ) {
        watch_ids.push(node.node_id.as_str());
        patches.0.push(crate::machine::clear_claim_patch(
            &node.node_id,
            settled_status,
            false,
        ));
        if let Some(active) = active_claim_for_node(snapshot, &node.node_id) {
            patches.1.push(ClaimOutcomePatch {
                node_id: node.node_id.clone(),
                claim_revision: active.claim_revision,
                outcome: ClaimOutcome::Cancelled,
                ended_at: now_utc.to_owned(),
            });
        }
    }
    if matches!(node.kind, NodeKind::Container | NodeKind::Task) {
        for child in &snapshot.nodes {
            if child.parent_id.as_deref() == Some(node.node_id.as_str()) {
                settle_escalated_subtree(
                    snapshot,
                    child,
                    NodeStatus::Cancelled,
                    completed_ids,
                    now_utc,
                    watch_ids,
                    patches,
                );
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn finalize_parallel_barrier_failure(
    snapshot: &RunGraphSnapshot,
    profile: &MachineProfileInput,
    parent_node: &GateNodeRecord,
    parent_gate: &MachineGateDef,
    current_node: &GateNodeRecord,
    current_gate: &MachineGateDef,
    current_claim_revision: u32,
    current_outcome: ClaimOutcome,
    current_rejection: Option<&RejectionFindings>,
    obs: &ValidatedObservations,
    max_review_cycles: u32,
    completed_trailing: &[&str],
) -> Result<SubmitEvaluation, AcddError> {
    let mut branches: Vec<(u32, &str, StoredFindingsArtifact)> = snapshot
        .nodes
        .iter()
        .filter(|n| {
            n.parent_id.as_deref() == Some(parent_node.node_id.as_str())
                && n.node_id != current_node.node_id
                && node_has_barrier_pending(snapshot, n)
        })
        .filter_map(|n| {
            let parsed = snapshot
                .artifacts
                .iter()
                .filter(|a| {
                    a.node_id == n.node_id
                        && a.claim_revision == n.claim_revision
                        && a.kind == ArtifactKind::Findings
                })
                .max_by_key(|a| a.created_at.as_str())
                .and_then(|a| parse_findings_artifact(&a.payload_json))?;
            Some((n.seq_order, n.gate_id.as_str(), parsed))
        })
        .collect();
    if let Some(rej) = current_rejection {
        branches.push((
            current_node.seq_order,
            current_node.gate_id.as_str(),
            StoredFindingsArtifact {
                findings: rej.clone(),
                reset_worker_context: rej.kind == RejectionKind::ArchitecturalDrift,
                reset_gate_id: None,
                barrier_pending: false,
            },
        ));
    }
    branches.sort_by_key(|(seq, _, _)| *seq);

    let mut consolidated_kind = RejectionKind::Defect;
    let mut summaries = Vec::with_capacity(branches.len());
    let mut items = Vec::new();
    let mut blackboard_message_id = None;
    for (_, gate_id, stored) in &branches {
        if stored.findings.kind == RejectionKind::ArchitecturalDrift {
            consolidated_kind = RejectionKind::ArchitecturalDrift;
        }
        summaries.push(format!("[{gate_id}] {}", stored.findings.summary));
        items.extend(stored.findings.items.iter().cloned());
        if blackboard_message_id.is_none() {
            blackboard_message_id = stored.findings.blackboard_message_id;
        }
    }

    let target_fail_id = if consolidated_kind == RejectionKind::ArchitecturalDrift {
        parent_gate
            .fail_drift
            .as_ref()
            .or(parent_gate.fail.as_ref())
            .or(current_gate.fail_drift.as_ref())
            .or(current_gate.fail.as_ref())
    } else {
        parent_gate.fail.as_ref().or(current_gate.fail.as_ref())
    }
    .filter(|fid| {
        snapshot
            .nodes
            .iter()
            .any(|n| n.parent_id == parent_node.parent_id && n.gate_id == **fid)
    });

    let consolidated_findings = RejectionFindings {
        kind: consolidated_kind,
        summary: summaries.join("; "),
        blackboard_message_id,
        items,
    };
    let reset_gate_id = (consolidated_kind == RejectionKind::ArchitecturalDrift)
        .then(|| target_fail_id.map(|id| id.as_str()))
        .flatten();
    let consolidated_artifact = build_findings_artifact(
        &snapshot.run.run_id,
        &parent_node.node_id,
        parent_node.claim_revision,
        &consolidated_findings,
        reset_gate_id,
        Some(false),
        None,
        &obs.now_utc,
    )?;

    let new_attempt = if current_rejection.is_some() {
        current_node.attempt + 1
    } else {
        current_node.attempt
    };
    let any_parked_exhausted = snapshot.nodes.iter().any(|n| {
        n.parent_id.as_deref() == Some(parent_node.node_id.as_str())
            && n.node_id != current_node.node_id
            && node_has_barrier_pending(snapshot, n)
            && resolve_gate_def_in_snapshot(snapshot, profile, n)
                .map(|g| n.attempt >= g.max_attempts)
                .unwrap_or(false)
    });
    let new_parent_cycle = parent_node.cycle_count + 1;
    let review_loop_exhausted =
        crate::machine::task_review_cycles(snapshot, current_node, max_review_cycles)
            .is_some_and(|cycles| cycles.count.saturating_add(1) >= cycles.limit);
    let escalated = (current_rejection.is_some() && new_attempt >= current_gate.max_attempts)
        || any_parked_exhausted
        || new_parent_cycle >= parent_gate.max_attempts
        || review_loop_exhausted;

    let mut watch_ids = vec![current_node.node_id.as_str(), parent_node.node_id.as_str()];
    let mut node_patches: Vec<NodeStatusPatch> = Vec::new();
    let mut children: Vec<&GateNodeRecord> = snapshot
        .nodes
        .iter()
        .filter(|n| n.parent_id.as_deref() == Some(parent_node.node_id.as_str()))
        .collect();
    children.sort_by_key(|n| n.seq_order);

    let mut claim_patches = vec![ClaimOutcomePatch {
        node_id: current_node.node_id.clone(),
        claim_revision: current_claim_revision,
        outcome: current_outcome,
        ended_at: obs.now_utc.clone(),
    }];

    if escalated {
        let mut parent_patch =
            crate::machine::clear_claim_patch(&parent_node.node_id, NodeStatus::Escalated, false);
        parent_patch.cycle_count = Some(new_parent_cycle);
        node_patches.push(parent_patch);
        let accepted_tree = obs
            .current_tree
            .clone()
            .or_else(|| current_node.claim_tree.clone());
        for &cid in completed_trailing {
            if cid != current_node.node_id {
                watch_ids.push(cid);
                let mut cpatch = NodeStatusPatch::status_only(cid, NodeStatus::Completed);
                cpatch.accepted_tree = Some(accepted_tree.clone());
                node_patches.push(cpatch);
            }
        }
        let mut patch_pair = (&mut node_patches, &mut claim_patches);
        for child in &children {
            if child.node_id == current_node.node_id {
                if current_rejection.is_some() {
                    let mut cur_patch = crate::machine::clear_claim_patch(
                        &current_node.node_id,
                        NodeStatus::Escalated,
                        false,
                    );
                    cur_patch.attempt = Some(new_attempt);
                    patch_pair.0.push(cur_patch);
                } else {
                    let mut cur_patch =
                        NodeStatusPatch::status_only(&current_node.node_id, NodeStatus::Completed);
                    cur_patch.accepted_tree = Some(accepted_tree.clone());
                    patch_pair.0.push(cur_patch);
                }
            } else if !completed_trailing.contains(&child.node_id.as_str())
                && !matches!(
                    child.status,
                    NodeStatus::Completed | NodeStatus::Cancelled | NodeStatus::Escalated
                )
            {
                let settled_status = if node_has_barrier_pending(snapshot, child) {
                    NodeStatus::Escalated
                } else {
                    NodeStatus::Cancelled
                };
                settle_escalated_subtree(
                    snapshot,
                    child,
                    settled_status,
                    completed_trailing,
                    &obs.now_utc,
                    &mut watch_ids,
                    &mut patch_pair,
                );
            }
        }
    } else if let Some(fail_id) = target_fail_id {
        let _ = crate::machine::verify::reset_fail_target_and_intermediates(
            snapshot,
            parent_node,
            fail_id,
            true,
            &mut watch_ids,
            &mut node_patches,
        )?;
        for child in &children {
            reset_barrier_subtree(
                snapshot,
                profile,
                child,
                NodeStatus::Pending,
                (&current_node.node_id, new_attempt),
                &mut watch_ids,
                &mut node_patches,
            );
        }
        let mut parent_patch =
            crate::machine::clear_claim_patch(&parent_node.node_id, NodeStatus::Pending, true);
        parent_patch.cycle_count = Some(new_parent_cycle);
        node_patches.push(parent_patch);
    } else {
        let limit = parent_gate.max_concurrency.unwrap_or(children.len()).max(1);
        for (idx, child) in children.iter().enumerate() {
            let status = if idx < limit {
                NodeStatus::Ready
            } else {
                NodeStatus::Pending
            };
            reset_barrier_subtree(
                snapshot,
                profile,
                child,
                status,
                (&current_node.node_id, new_attempt),
                &mut watch_ids,
                &mut node_patches,
            );
        }
        let mut parent_patch =
            NodeStatusPatch::status_only(&parent_node.node_id, NodeStatus::Ready);
        parent_patch.cycle_count = Some(new_parent_cycle);
        node_patches.push(parent_patch);
    }

    let preconditions = build_preconditions(snapshot, &watch_ids, Some(current_node));
    Ok(SubmitEvaluation::Apply(TransitionPlan {
        preconditions,
        bump_run_generation: true,
        new_run_status: None,
        new_root_cycle_count: None,
        completed_at: None,
        node_patches,
        dependency_patches: Vec::new(),
        claim_patches,
        new_artifacts: vec![consolidated_artifact],
        new_blackboard: Vec::new(),
        blackboard_patches: Vec::new(),
        new_subtasks: Vec::new(),
        significant_transition: true,
    }))
}
