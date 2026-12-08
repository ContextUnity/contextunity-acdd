//! Consolidated parallel barrier failure reset and escalation handling.

use super::helpers::{
    build_findings_artifact, compute_reset_gate_id, node_has_barrier_pending,
    parse_findings_artifact, reset_reentry_before_anchor, resolve_fail_route,
    subtree_activation_limit, StoredFindingsArtifact,
};
use crate::machine::graph::{
    active_claim_for_node, build_preconditions, resolve_gate_def_in_snapshot,
};
use crate::machine::inputs::{
    MachineFailRouting, MachineGateDef, MachineProfileInput, SubmitEvaluation,
};
use crate::machine::swarm::SwarmEvalContext;
use crate::machine::tree::is_precompleted_skip;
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
    if is_precompleted_skip(snapshot, node_patches, node) {
        return;
    }
    watch_ids.push(node.node_id.as_str());
    let mut patch = crate::machine::clear_claim_patch(&node.node_id, status, true);
    if node_has_barrier_pending(snapshot, node) {
        patch.claim_revision = Some(node.claim_revision + 1);
    }
    if node.node_id == current_attempt.0 {
        patch.attempt = Some(current_attempt.1);
    }
    node_patches.push(patch);

    if node.kind != NodeKind::Container {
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
    let mut active = 0usize;
    for grandchild in grandchildren {
        if is_precompleted_skip(snapshot, node_patches, grandchild) {
            continue;
        }
        let grand_status = if active < limit {
            active += 1;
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
    if node.kind == NodeKind::Container {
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
fn reset_parallel_children_and_parent<'a>(
    snapshot: &'a RunGraphSnapshot,
    profile: &MachineProfileInput,
    parent_node: &'a GateNodeRecord,
    children: &[&'a GateNodeRecord],
    current_attempt: (&str, u32),
    new_parent_cycle: u32,
    parent_status: NodeStatus,
    clear_parent_claim: bool,
    ready_target_id: Option<&str>,
    max_ready: Option<usize>,
    watch_ids: &mut Vec<&'a str>,
    node_patches: &mut Vec<NodeStatusPatch>,
) {
    let mut active = 0usize;
    for child in children {
        if is_precompleted_skip(snapshot, node_patches, child) {
            continue;
        }
        let status = if let Some(tid) = ready_target_id {
            if child.node_id == tid {
                NodeStatus::Ready
            } else {
                NodeStatus::Pending
            }
        } else if max_ready.is_some_and(|limit| active < limit) {
            active += 1;
            NodeStatus::Ready
        } else {
            NodeStatus::Pending
        };
        reset_barrier_subtree(
            snapshot,
            profile,
            child,
            status,
            current_attempt,
            watch_ids,
            node_patches,
        );
    }
    let mut parent_patch = if clear_parent_claim {
        crate::machine::clear_claim_patch(&parent_node.node_id, parent_status, true)
    } else {
        NodeStatusPatch::status_only(&parent_node.node_id, parent_status)
    };
    parent_patch.cycle_count = Some(new_parent_cycle);
    node_patches.push(parent_patch);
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
    swarm_ctx: Option<&SwarmEvalContext<'_>>,
) -> Result<SubmitEvaluation, AcddError> {
    let mut branches: Vec<(
        &GateNodeRecord,
        Option<&MachineGateDef>,
        StoredFindingsArtifact,
    )> = snapshot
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
            let gate_def = resolve_gate_def_in_snapshot(snapshot, profile, n).ok();
            Some((n, gate_def, parsed))
        })
        .collect();
    if let Some(rej) = current_rejection {
        branches.push((
            current_node,
            Some(current_gate),
            StoredFindingsArtifact {
                findings: rej.clone(),
                reset_worker_context: false,
                reset_gate_id: None,
                barrier_pending: false,
            },
        ));
    }
    branches.sort_by_key(|(n, _, _)| n.seq_order);

    let mut summaries = Vec::with_capacity(branches.len());
    let mut items = Vec::new();
    let mut blackboard_message_id = None;
    for (branch_node, _, stored) in &branches {
        summaries.push(format!(
            "[{}] {}",
            branch_node.gate_id, stored.findings.summary
        ));
        items.extend(stored.findings.items.iter().cloned());
        if blackboard_message_id.is_none() {
            blackboard_message_id = stored.findings.blackboard_message_id;
        }
    }

    let mut consolidated_kind = branches
        .first()
        .map(|(_, _, stored)| stored.findings.kind.clone())
        .unwrap_or_else(RejectionKind::defect);
    let chosen = match &parent_gate.fail {
        Some(routing @ MachineFailRouting::Routes(routes)) => routes
            .iter()
            .find(|r| branches.iter().any(|(_, _, s)| s.findings.kind == r.kind))
            .map(|r| (parent_node, routing, r.kind.clone()))
            .or_else(|| {
                (!branches.is_empty()).then(|| (parent_node, routing, consolidated_kind.clone()))
            }),
        Some(routing @ MachineFailRouting::Scalar(_)) => {
            (!branches.is_empty()).then(|| (parent_node, routing, consolidated_kind.clone()))
        }
        None => {
            let mut candidates: Vec<_> = branches
                .iter()
                .filter_map(|(cn, cg, s)| {
                    let r = cg.and_then(|g| g.fail.as_ref())?;
                    let (_, rc) = r.resolve(&s.findings.kind)?;
                    Some((*cn, r, s.findings.kind.clone(), rc))
                })
                .collect();
            candidates.sort_by_key(|(_, _, _, rc)| !*rc);
            candidates
                .into_iter()
                .next()
                .map(|(cn, r, k, _)| (cn, r, k))
        }
    };
    let resolved_fail = chosen
        .map(|(anchor, routing, kind)| {
            consolidated_kind = kind;
            resolve_fail_route(
                snapshot,
                profile,
                anchor,
                routing,
                &consolidated_kind,
                swarm_ctx,
            )
        })
        .transpose()?;

    let consolidated_findings = RejectionFindings {
        kind: consolidated_kind,
        summary: summaries.join("; "),
        blackboard_message_id,
        items,
    };
    let reset_anchor = resolved_fail
        .as_ref()
        .filter(|r| r.target.parent_id.as_deref() != Some(parent_node.node_id.as_str()))
        .and_then(|r| {
            std::iter::successors(Some(parent_node), |cur| {
                cur.parent_id
                    .as_deref()
                    .and_then(|pid| snapshot.nodes.iter().find(|n| n.node_id == pid))
            })
            .find(|anc| anc.parent_id == r.target.parent_id)
        })
        .unwrap_or(parent_node);
    let reset_worker_context = resolved_fail.as_ref().is_some_and(|r| r.reset_context);
    let reset_gate_id = resolved_fail
        .as_ref()
        .and_then(|r| compute_reset_gate_id(snapshot, profile, reset_anchor, r, swarm_ctx));
    let consolidated_artifact = build_findings_artifact(
        &snapshot.run.run_id,
        &parent_node.node_id,
        parent_node.claim_revision,
        &consolidated_findings,
        reset_worker_context,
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
    } else if let Some(ref resolved) = resolved_fail {
        if resolved.target.parent_id.as_deref() == Some(parent_node.node_id.as_str()) {
            reset_parallel_children_and_parent(
                snapshot,
                profile,
                parent_node,
                &children,
                (&current_node.node_id, new_attempt),
                new_parent_cycle,
                NodeStatus::Ready,
                false,
                Some(&resolved.target.node_id),
                None,
                &mut watch_ids,
                &mut node_patches,
            );
        } else {
            let _ = crate::machine::verify::reset_fail_target_and_intermediates(
                snapshot,
                reset_anchor,
                resolved.fail_id,
                true,
                &mut watch_ids,
                &mut node_patches,
            )?;
            reset_reentry_before_anchor(
                snapshot,
                profile,
                reset_anchor,
                resolved,
                swarm_ctx,
                &mut watch_ids,
                &mut node_patches,
            );
            reset_parallel_children_and_parent(
                snapshot,
                profile,
                parent_node,
                &children,
                (&current_node.node_id, new_attempt),
                new_parent_cycle,
                NodeStatus::Pending,
                true,
                None,
                None,
                &mut watch_ids,
                &mut node_patches,
            );
        }
    } else {
        let limit = parent_gate.max_concurrency.unwrap_or(children.len()).max(1);
        reset_parallel_children_and_parent(
            snapshot,
            profile,
            parent_node,
            &children,
            (&current_node.node_id, new_attempt),
            new_parent_cycle,
            NodeStatus::Ready,
            false,
            None,
            Some(limit),
            &mut watch_ids,
            &mut node_patches,
        );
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
