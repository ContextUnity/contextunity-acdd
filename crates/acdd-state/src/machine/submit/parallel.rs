//! Parallel container admission, sliding-window promotion, and consolidated barrier failure.

use crate::machine::graph::{
    active_claim_for_node, build_preconditions, find_node, is_pre_task_root_node,
    resolve_gate_def_in_snapshot,
};
use crate::machine::inputs::{MachineGateDef, MachineProfileInput, SubmitEvaluation};
use crate::types::{
    ArtifactKind, ClaimOutcome, ClaimOutcomePatch, GateArtifactRecord, GateNodeRecord, NodeKind,
    NodeStatus, NodeStatusPatch, RejectionFindings, RejectionKind, RunGraphSnapshot, RunStatus,
    TransitionPlan, ValidatedObservations,
};
use acdd_core::GateMode;
use acdd_core::errors::{AcddError, ErrorCode};
use acdd_core::ids::TreeOid;
use serde::Deserialize;
use serde_json::json;

/// Internal storage view of a persisted [`ArtifactKind::Findings`] JSON payload.
#[derive(Debug, Clone, Deserialize)]
pub(crate) struct StoredFindingsArtifact {
    #[serde(flatten)]
    pub(crate) findings: RejectionFindings,
    #[serde(default)]
    pub(crate) reset_worker_context: bool,
    #[serde(default)]
    pub(crate) reset_gate_id: Option<String>,
    #[serde(default)]
    pub(crate) barrier_pending: bool,
}

/// Return `true` when `branch` (or any descendant of a `NodeKind::Container` / `NodeKind::Task` branch) is `InProgress`.
pub(crate) fn is_branch_in_progress(snapshot: &RunGraphSnapshot, branch: &GateNodeRecord) -> bool {
    if branch.status == NodeStatus::InProgress {
        return true;
    }
    matches!(branch.kind, NodeKind::Container | NodeKind::Task)
        && snapshot.nodes.iter().any(|child| {
            child.parent_id.as_deref() == Some(branch.node_id.as_str())
                && is_branch_in_progress(snapshot, child)
        })
}

fn collect_branch_watch_ids<'a>(
    snapshot: &'a RunGraphSnapshot,
    branch: &'a GateNodeRecord,
    watch_ids: &mut Vec<&'a str>,
) {
    watch_ids.push(branch.node_id.as_str());
    if matches!(branch.kind, NodeKind::Container | NodeKind::Task) {
        for child in &snapshot.nodes {
            if child.parent_id.as_deref() == Some(branch.node_id.as_str()) {
                collect_branch_watch_ids(snapshot, child, watch_ids);
            }
        }
    }
}

/// Return `true` if `parent_id` has any sibling branch (other than `exclude_node_id`) currently
/// `InProgress` (including descendants of nested `Container` branches), recording watched IDs.
pub(crate) fn has_in_progress_sibling_branch<'a>(
    snapshot: &'a RunGraphSnapshot,
    parent_id: &str,
    exclude_node_id: &str,
    watch_ids: &mut Vec<&'a str>,
) -> bool {
    let mut found = false;
    for child in &snapshot.nodes {
        if child.parent_id.as_deref() == Some(parent_id)
            && child.node_id != exclude_node_id
            && is_branch_in_progress(snapshot, child)
        {
            found = true;
            collect_branch_watch_ids(snapshot, child, watch_ids);
        }
    }
    found
}

/// Return `true` when `a` and `b` share an enclosing `mode: parallel` container ancestor.
pub(crate) fn shares_parallel_ancestor(
    snapshot: &RunGraphSnapshot,
    profile: &MachineProfileInput,
    a: &GateNodeRecord,
    b: &GateNodeRecord,
) -> bool {
    let mut cur = a;
    while let Some(ref pid) = cur.parent_id {
        let Ok(parent) = find_node(snapshot, pid) else {
            break;
        };
        if resolve_gate_def_in_snapshot(snapshot, profile, parent)
            .is_ok_and(|g| g.mode == GateMode::Parallel)
        {
            let mut b_cur = b;
            while let Some(ref b_pid) = b_cur.parent_id {
                if b_pid == pid {
                    return true;
                }
                let Ok(b_parent) = find_node(snapshot, b_pid) else {
                    break;
                };
                b_cur = b_parent;
            }
        }
        cur = parent;
    }
    false
}

/// Resolve the owning parallel container node and definition when `node` is a direct child of a `mode: parallel` container.
pub(crate) fn resolve_parallel_parent<'a>(
    snapshot: &'a RunGraphSnapshot,
    profile: &'a MachineProfileInput,
    node: &GateNodeRecord,
) -> Option<(&'a GateNodeRecord, &'a MachineGateDef)> {
    let parent_id = node.parent_id.as_deref()?;
    let parent_node = find_node(snapshot, parent_id).ok()?;
    let parent_gate = resolve_gate_def_in_snapshot(snapshot, profile, parent_node).ok()?;
    (parent_gate.mode == acdd_core::GateMode::Parallel).then_some((parent_node, parent_gate))
}

/// Build an [`ArtifactKind::Findings`] record with optional reset and barrier metadata.
#[allow(clippy::too_many_arguments)]
pub(super) fn build_findings_artifact(
    run_id: &acdd_core::ids::RunId,
    node_id: &str,
    claim_revision: u32,
    findings: &RejectionFindings,
    reset_gate_id: Option<&str>,
    barrier_pending: Option<bool>,
    trace_row_id: Option<i64>,
    now_utc: &str,
) -> Result<GateArtifactRecord, AcddError> {
    let reset_worker_context = findings.kind == RejectionKind::ArchitecturalDrift;
    let mut payload = serde_json::Map::new();
    payload.insert("kind".to_owned(), json!(findings.kind));
    payload.insert(
        "reset_worker_context".to_owned(),
        json!(reset_worker_context),
    );
    payload.insert("reset_gate_id".to_owned(), json!(reset_gate_id));
    if let Some(bp) = barrier_pending {
        payload.insert("barrier_pending".to_owned(), json!(bp));
    }
    payload.insert("summary".to_owned(), json!(findings.summary));
    payload.insert(
        "blackboard_message_id".to_owned(),
        json!(findings.blackboard_message_id),
    );
    payload.insert("items".to_owned(), json!(findings.items));
    if let Some(tid) = trace_row_id {
        payload.insert("trace_row_id".to_owned(), json!(tid));
    }
    let payload_json = serde_json::to_string(&serde_json::Value::Object(payload)).map_err(|err| {
        AcddError::new(
            ErrorCode::WorkflowSchemaInvalid,
            format!("failed to serialize findings artifact: {err}"),
        )
    })?;
    Ok(GateArtifactRecord {
        run_id: run_id.clone(),
        node_id: node_id.to_owned(),
        claim_revision,
        kind: ArtifactKind::Findings,
        payload_json,
        snapshot_commit: None,
        created_at: now_utc.to_owned(),
    })
}

/// Deserialize a persisted [`ArtifactKind::Findings`] JSON payload.
pub(crate) fn parse_findings_artifact(payload_json: &str) -> Option<StoredFindingsArtifact> {
    serde_json::from_str::<StoredFindingsArtifact>(payload_json).ok()
}

pub(super) fn node_has_barrier_pending(snapshot: &RunGraphSnapshot, node: &GateNodeRecord) -> bool {
    if node.status != NodeStatus::Pending || node.claim_revision == 0 {
        return false;
    }
    snapshot
        .artifacts
        .iter()
        .filter(|a| {
            a.node_id == node.node_id
                && a.claim_revision == node.claim_revision
                && a.kind == ArtifactKind::Findings
        })
        .max_by_key(|a| a.created_at.as_str())
        .and_then(|a| parse_findings_artifact(&a.payload_json))
        .is_some_and(|parsed| parsed.barrier_pending)
}

pub(super) fn has_barrier_pending_siblings(
    snapshot: &RunGraphSnapshot,
    parent_id: &str,
    exclude_node_id: Option<&str>,
) -> bool {
    snapshot.nodes.iter().any(|n| {
        n.parent_id.as_deref() == Some(parent_id)
            && exclude_node_id != Some(n.node_id.as_str())
            && node_has_barrier_pending(snapshot, n)
    })
}

pub(crate) fn has_barrier_pending_siblings_pub(
    snapshot: &RunGraphSnapshot,
    parent_id: &str,
    exclude_node_id: Option<&str>,
) -> bool {
    has_barrier_pending_siblings(snapshot, parent_id, exclude_node_id)
}

fn subtree_activation_limit(
    snapshot: &RunGraphSnapshot,
    profile: &MachineProfileInput,
    node: &GateNodeRecord,
) -> usize {
    if node.kind == NodeKind::Container {
        resolve_gate_def_in_snapshot(snapshot, profile, node)
            .ok()
            .map(|g| match g.mode {
                acdd_core::GateMode::Parallel => g.max_concurrency.unwrap_or(usize::MAX).max(1),
                acdd_core::GateMode::Linear => 1,
            })
            .unwrap_or(1)
    } else {
        1
    }
}

pub(crate) fn activate_node_and_parallel_children<'a>(
    snapshot: &'a RunGraphSnapshot,
    profile: &MachineProfileInput,
    target: &'a GateNodeRecord,
    watch_ids: &mut Vec<&'a str>,
    node_patches: &mut Vec<NodeStatusPatch>,
) {
    watch_ids.push(target.node_id.as_str());
    node_patches.push(NodeStatusPatch::status_only(
        &target.node_id,
        NodeStatus::Ready,
    ));
    if matches!(target.kind, NodeKind::Container | NodeKind::Task) {
        let limit = subtree_activation_limit(snapshot, profile, target);
        let mut children: Vec<&GateNodeRecord> = snapshot
            .nodes
            .iter()
            .filter(|n| n.parent_id.as_deref() == Some(target.node_id.as_str()))
            .collect();
        children.sort_by_key(|n| n.seq_order);
        for child in children.into_iter().take(limit) {
            activate_node_and_parallel_children(snapshot, profile, child, watch_ids, node_patches);
        }
    }
}

pub(crate) fn promote_parallel_window<'a>(
    snapshot: &'a RunGraphSnapshot,
    profile: &MachineProfileInput,
    parent_id: &str,
    parent_gate: &MachineGateDef,
    completed_node_id: &str,
    watch_ids: &mut Vec<&'a str>,
    node_patches: &mut Vec<NodeStatusPatch>,
) {
    let limit = parent_gate.max_concurrency.unwrap_or(usize::MAX).max(1);
    let active_count = snapshot
        .nodes
        .iter()
        .filter(|n| {
            n.parent_id.as_deref() == Some(parent_id)
                && n.node_id != completed_node_id
                && matches!(
                    crate::machine::swarm::effective_node_status(snapshot, node_patches, &n.node_id),
                    Some(NodeStatus::Ready | NodeStatus::InProgress)
                )
        })
        .count();
    let mut pending_children: Vec<&GateNodeRecord> = snapshot
        .nodes
        .iter()
        .filter(|n| {
            n.parent_id.as_deref() == Some(parent_id)
                && n.node_id != completed_node_id
                && crate::machine::swarm::effective_node_status(snapshot, node_patches, &n.node_id)
                    == Some(NodeStatus::Pending)
                && !node_has_barrier_pending(snapshot, n)
        })
        .collect();
    pending_children.sort_by_key(|n| n.seq_order);
    for child in pending_children
        .into_iter()
        .take(limit.saturating_sub(active_count))
    {
        activate_node_and_parallel_children(snapshot, profile, child, watch_ids, node_patches);
    }
}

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
                    let mut cur_patch = NodeStatusPatch::status_only(
                        &current_node.node_id,
                        NodeStatus::Completed,
                    );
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
        let mut parent_patch = NodeStatusPatch::status_only(&parent_node.node_id, NodeStatus::Ready);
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

pub(super) enum PropagationOutcome<'a> {
    Early(Box<SubmitEvaluation>),
    StoppedAtIncompleteSibling,
    Completed {
        completed_parents: Vec<&'a str>,
        activated_next: bool,
    },
}

#[allow(clippy::too_many_arguments)]
pub(super) fn propagate_container_completion<'a>(
    snapshot: &'a RunGraphSnapshot,
    profile: &MachineProfileInput,
    obs: &ValidatedObservations,
    start_node: &'a GateNodeRecord,
    trigger_node: &'a GateNodeRecord,
    trigger_gate: &MachineGateDef,
    claim_revision: u32,
    current_tree: &TreeOid,
    extra_completed: &[&'a str],
    watch_ids: &mut Vec<&'a str>,
    transition: &mut TransitionPlan,
) -> Result<PropagationOutcome<'a>, AcddError> {
    let mut completed_parents: Vec<&'a str> = Vec::new();
    let mut activated_next = false;
    let mut cur_node = start_node;
    while let Some(ref parent_id) = cur_node.parent_id {
        let sibling_incomplete = snapshot.nodes.iter().any(|n| {
            n.parent_id.as_deref() == Some(parent_id.as_str())
                && n.node_id != cur_node.node_id
                && !matches!(n.status, NodeStatus::Completed | NodeStatus::Cancelled)
        });
        if sibling_incomplete {
            if cur_node.kind == NodeKind::Container {
                if let Some((grandparent_node, grandparent_gate)) =
                    resolve_parallel_parent(snapshot, profile, cur_node)
                {
                    let mut barrier_watch = Vec::new();
                    let any_in_progress = has_in_progress_sibling_branch(
                        snapshot,
                        grandparent_node.node_id.as_str(),
                        &cur_node.node_id,
                        &mut barrier_watch,
                    );
                    let has_pending_barrier = has_barrier_pending_siblings(
                        snapshot,
                        grandparent_node.node_id.as_str(),
                        Some(&cur_node.node_id),
                    );
                    if !any_in_progress && has_pending_barrier {
                        let mut trailing: Vec<&str> = extra_completed.to_vec();
                        trailing.extend(completed_parents.iter().copied());
                        trailing.push(trigger_node.node_id.as_str());
                        let eval = finalize_parallel_barrier_failure(
                            snapshot,
                            profile,
                            grandparent_node,
                            grandparent_gate,
                            trigger_node,
                            trigger_gate,
                            claim_revision,
                            ClaimOutcome::Passed,
                            None,
                            obs,
                            profile.max_review_cycles,
                            &trailing,
                        )?;
                        return Ok(PropagationOutcome::Early(Box::new(eval)));
                    }
                    if !has_pending_barrier {
                        promote_parallel_window(
                            snapshot,
                            profile,
                            grandparent_node.node_id.as_str(),
                            grandparent_gate,
                            &cur_node.node_id,
                            watch_ids,
                            &mut transition.node_patches,
                        );
                    }
                }
            }
            return Ok(PropagationOutcome::StoppedAtIncompleteSibling);
        }
        watch_ids.push(parent_id.as_str());
        let mut parent_patch = NodeStatusPatch::status_only(parent_id, NodeStatus::Completed);
        parent_patch.accepted_tree = Some(Some(current_tree.clone()));
        transition.node_patches.push(parent_patch);
        completed_parents.push(parent_id.as_str());

        let Ok(parent_node) = find_node(snapshot, parent_id) else {
            break;
        };
        let Ok(parent_gate) = resolve_gate_def_in_snapshot(snapshot, profile, parent_node) else {
            break;
        };
        if let Some(ref next_id) = parent_gate.pass {
            if let Some(next_node) = snapshot
                .nodes
                .iter()
                .find(|n| n.parent_id == parent_node.parent_id && n.gate_id == *next_id)
            {
                activate_node_and_parallel_children(
                    snapshot,
                    profile,
                    next_node,
                    watch_ids,
                    &mut transition.node_patches,
                );
                activated_next = true;
            }
            break;
        }
        cur_node = parent_node;
    }
    Ok(PropagationOutcome::Completed {
        completed_parents,
        activated_next,
    })
}

#[allow(clippy::too_many_arguments)]
pub(super) fn handle_root_container_completion<'a>(
    snapshot: &'a RunGraphSnapshot,
    profile: &MachineProfileInput,
    obs: &ValidatedObservations,
    node: &'a GateNodeRecord,
    gate: &MachineGateDef,
    claim_revision: u32,
    current_tree: &TreeOid,
    watch_ids: &mut Vec<&'a str>,
    transition: &mut TransitionPlan,
) -> Result<Option<SubmitEvaluation>, AcddError> {
    if node.kind != NodeKind::RootGate || gate.pass.is_some() {
        return Ok(None);
    }

    let completed_parents = match propagate_container_completion(
        snapshot,
        profile,
        obs,
        node,
        node,
        gate,
        claim_revision,
        current_tree,
        &[],
        watch_ids,
        transition,
    )? {
        PropagationOutcome::Early(eval) => return Ok(Some(*eval)),
        PropagationOutcome::StoppedAtIncompleteSibling => return Ok(None),
        PropagationOutcome::Completed {
            completed_parents, ..
        } => completed_parents,
    };

    if is_pre_task_root_node(snapshot, node) {
        let other_pre_incomplete = snapshot.nodes.iter().any(|n| {
            is_pre_task_root_node(snapshot, n)
                && n.node_id != node.node_id
                && !completed_parents.contains(&n.node_id.as_str())
                && !matches!(n.status, NodeStatus::Completed | NodeStatus::Cancelled)
        });
        if !other_pre_incomplete {
            activate_tasks_after_pre_barrier(
                snapshot,
                profile,
                obs,
                watch_ids,
                &mut transition.node_patches,
            );
        }
        return Ok(None);
    }

    let any_other_incomplete = snapshot.nodes.iter().any(|n| {
        !matches!(
            crate::machine::swarm::effective_node_status(
                snapshot,
                &transition.node_patches,
                &n.node_id,
            ),
            Some(NodeStatus::Completed | NodeStatus::Cancelled)
        )
    });
    if !any_other_incomplete {
        transition.new_run_status = Some(RunStatus::Completed);
        transition.completed_at = Some(obs.now_utc.clone());
    }
    Ok(None)
}

#[allow(clippy::too_many_arguments)]
pub(super) fn complete_swarm_container_and_advance<'a>(
    snapshot: &'a RunGraphSnapshot,
    profile: &MachineProfileInput,
    obs: &ValidatedObservations,
    node: &'a GateNodeRecord,
    gate: &MachineGateDef,
    parent_task: &'a GateNodeRecord,
    claim_revision: u32,
    current_tree: &TreeOid,
    watch_ids: &mut Vec<&'a str>,
    transition: &mut TransitionPlan,
) -> Result<Option<SubmitEvaluation>, AcddError> {
    let mut container_pass_activated = false;
    let mut stopped_at_incomplete_sibling = false;
    if let Some(ref container_id) = parent_task.parent_id {
        if let Some(container_node) = snapshot.nodes.iter().find(|n| &n.node_id == container_id) {
            if crate::machine::graph::is_swarm_container_node(snapshot, container_node) {
                let all_container_tasks_done = snapshot.nodes.iter().all(|n| {
                    n.kind != NodeKind::Task
                        || n.parent_id.as_deref() != Some(container_id.as_str())
                        || n.node_id == parent_task.node_id
                        || matches!(n.status, NodeStatus::Cancelled | NodeStatus::Completed)
                });
                if all_container_tasks_done
                    && !matches!(
                        container_node.status,
                        NodeStatus::Completed | NodeStatus::Cancelled
                    )
                {
                    watch_ids.push(container_node.node_id.as_str());
                    let mut container_patch = NodeStatusPatch::status_only(
                        &container_node.node_id,
                        NodeStatus::Completed,
                    );
                    container_patch.accepted_tree = Some(Some(current_tree.clone()));
                    transition.node_patches.push(container_patch);
                    let container_pass_id =
                        resolve_gate_def_in_snapshot(snapshot, profile, container_node)
                            .ok()
                            .and_then(|g| g.pass.as_ref());
                    if let Some(pass_id) = container_pass_id {
                        if let Some(next_node) = snapshot.nodes.iter().find(|n| {
                            n.parent_id == container_node.parent_id && n.gate_id == *pass_id
                        }) {
                            if next_node.status == NodeStatus::Pending {
                                watch_ids.push(next_node.node_id.as_str());
                                activate_node_and_parallel_children(
                                    snapshot,
                                    profile,
                                    next_node,
                                    watch_ids,
                                    &mut transition.node_patches,
                                );
                                container_pass_activated = true;
                            }
                        }
                    } else if container_node.parent_id.is_some() {
                        let extra = [parent_task.node_id.as_str(), container_node.node_id.as_str()];
                        match propagate_container_completion(
                            snapshot,
                            profile,
                            obs,
                            container_node,
                            node,
                            gate,
                            claim_revision,
                            current_tree,
                            &extra,
                            watch_ids,
                            transition,
                        )? {
                            PropagationOutcome::Early(eval) => return Ok(Some(*eval)),
                            PropagationOutcome::StoppedAtIncompleteSibling => {
                                stopped_at_incomplete_sibling = true;
                            }
                            PropagationOutcome::Completed { activated_next, .. } => {
                                container_pass_activated = activated_next;
                            }
                        }
                    } else if let Some(next_swarm) = snapshot
                        .nodes
                        .iter()
                        .filter(|n| {
                            n.parent_id.is_none()
                                && crate::machine::graph::is_swarm_container_node(snapshot, n)
                                && n.seq_order > container_node.seq_order
                                && n.status == NodeStatus::Pending
                        })
                        .min_by_key(|n| n.seq_order)
                    {
                        watch_ids.push(next_swarm.node_id.as_str());
                        transition.node_patches.push(NodeStatusPatch::status_only(
                            &next_swarm.node_id,
                            NodeStatus::Ready,
                        ));
                        container_pass_activated = true;
                    }
                }
            }
        }
    }

    let others_done = snapshot.nodes.iter().all(|n| {
        n.kind != NodeKind::Task
            || n.node_id == parent_task.node_id
            || matches!(n.status, NodeStatus::Cancelled | NodeStatus::Completed)
    });
    if !container_pass_activated
        && !stopped_at_incomplete_sibling
        && others_done
        && (snapshot.run.isolation != crate::types::IsolationMode::Worktree
            || obs.unintegrated_tasks.is_empty())
    {
        if let Some(first_post) = snapshot
            .nodes
            .iter()
            .filter(|n| crate::machine::graph::is_post_task_root_node(snapshot, n))
            .min_by_key(|n| n.seq_order)
        {
            if first_post.status == NodeStatus::Pending {
                watch_ids.push(first_post.node_id.as_str());
                activate_node_and_parallel_children(
                    snapshot,
                    profile,
                    first_post,
                    watch_ids,
                    &mut transition.node_patches,
                );
            }
        }
    }

    let any_incomplete = snapshot.nodes.iter().any(|n| {
        !matches!(
            crate::machine::swarm::effective_node_status(
                snapshot,
                &transition.node_patches,
                &n.node_id,
            ),
            Some(NodeStatus::Completed | NodeStatus::Cancelled)
        )
    });
    if !any_incomplete && transition.new_run_status.is_none() {
        transition.new_run_status = Some(RunStatus::Completed);
        transition.completed_at = Some(obs.now_utc.clone());
    }
    Ok(None)
}

fn unlock_eligible_pending_tasks<'a>(
    snapshot: &'a RunGraphSnapshot,
    profile: &MachineProfileInput,
    task_statuses: &std::collections::BTreeMap<&acdd_core::ids::TaskRef, NodeStatus>,
    obs: &ValidatedObservations,
    watch_ids: &mut Vec<&'a str>,
    node_patches: &mut Vec<NodeStatusPatch>,
) {
    let mut active_by_container: std::collections::BTreeMap<&str, usize> =
        std::collections::BTreeMap::new();
    for n in &snapshot.nodes {
        if n.kind == NodeKind::Task {
            if let Some(ref pid) = n.parent_id {
                let effective = n
                    .task_ref
                    .as_ref()
                    .and_then(|tr| task_statuses.get(tr).copied())
                    .unwrap_or(n.status);
                if matches!(effective, NodeStatus::Ready | NodeStatus::InProgress) {
                    *active_by_container.entry(pid.as_str()).or_insert(0) += 1;
                }
            }
        }
    }

    for task_node in &snapshot.nodes {
        if task_node.kind != NodeKind::Task
            || crate::machine::swarm::effective_node_status(
                snapshot,
                node_patches,
                &task_node.node_id,
            ) != Some(NodeStatus::Pending)
        {
            continue;
        }
        let Some(ref tref) = task_node.task_ref else {
            continue;
        };
        let all_deps_ok = snapshot
            .dependencies
            .iter()
            .filter(|d| &d.task_ref == tref)
            .all(|dep| {
                crate::machine::schedule::is_dep_satisfied_against_statuses(
                    &snapshot.run.run_id,
                    dep,
                    |ref_id| task_statuses.get(ref_id).copied() == Some(NodeStatus::Completed),
                    obs,
                )
            });
        if !all_deps_ok {
            continue;
        }

        if let Some(ref pid) = task_node.parent_id {
            let parent_container = snapshot.nodes.iter().find(|c| &c.node_id == pid);
            if parent_container.is_some_and(|c| {
                crate::machine::swarm::effective_node_status(snapshot, node_patches, &c.node_id)
                    == Some(NodeStatus::Pending)
            }) {
                continue;
            }
            let max_conc = parent_container
                .and_then(|c| resolve_gate_def_in_snapshot(snapshot, profile, c).ok())
                .and_then(|g| g.swarm.as_ref())
                .and_then(|sw| sw.max_concurrency);
            if let Some(limit) = max_conc {
                let active = active_by_container.get(pid.as_str()).copied().unwrap_or(0);
                if active >= limit {
                    continue;
                }
                *active_by_container.entry(pid.as_str()).or_insert(0) += 1;
            }
        }

        watch_ids.push(task_node.node_id.as_str());
        node_patches.push(NodeStatusPatch::status_only(
            &task_node.node_id,
            NodeStatus::Ready,
        ));
        if let Some(first_gate) = snapshot
            .nodes
            .iter()
            .filter(|n| n.parent_id.as_deref() == Some(task_node.node_id.as_str()))
            .min_by_key(|n| n.seq_order)
        {
            if crate::machine::swarm::effective_node_status(
                snapshot,
                node_patches,
                &first_gate.node_id,
            ) == Some(NodeStatus::Pending)
            {
                watch_ids.push(first_gate.node_id.as_str());
                node_patches.push(NodeStatusPatch::status_only(
                    &first_gate.node_id,
                    NodeStatus::Ready,
                ));
            }
        }
    }
}

pub(super) fn unblock_newly_ready_tasks<'a>(
    snapshot: &'a RunGraphSnapshot,
    profile: &MachineProfileInput,
    just_completed: &acdd_core::ids::TaskRef,
    obs: &ValidatedObservations,
    watch_ids: &mut Vec<&'a str>,
    node_patches: &mut Vec<NodeStatusPatch>,
) {
    let task_statuses: std::collections::BTreeMap<&acdd_core::ids::TaskRef, NodeStatus> = snapshot
        .nodes
        .iter()
        .filter(|n| n.kind == NodeKind::Task)
        .filter_map(|n| {
            n.task_ref.as_ref().map(|tr| {
                let st = if tr == just_completed {
                    NodeStatus::Completed
                } else {
                    n.status
                };
                (tr, st)
            })
        })
        .collect();

    unlock_eligible_pending_tasks(snapshot, profile, &task_statuses, obs, watch_ids, node_patches);
}

pub(crate) fn unlock_eligible_pending_tasks_for_patches<'a>(
    snapshot: &'a RunGraphSnapshot,
    profile: &MachineProfileInput,
    obs: &ValidatedObservations,
    watch_ids: &mut Vec<&'a str>,
    node_patches: &mut Vec<NodeStatusPatch>,
) {
    let task_statuses: std::collections::BTreeMap<&acdd_core::ids::TaskRef, NodeStatus> = snapshot
        .nodes
        .iter()
        .filter(|n| n.kind == NodeKind::Task)
        .filter_map(|n| {
            n.task_ref.as_ref().map(|tr| {
                let st = crate::machine::swarm::effective_node_status(
                    snapshot,
                    node_patches,
                    &n.node_id,
                )
                .unwrap_or(n.status);
                (tr, st)
            })
        })
        .collect();
    unlock_eligible_pending_tasks(snapshot, profile, &task_statuses, obs, watch_ids, node_patches);
}

pub(super) fn activate_tasks_after_pre_barrier<'a>(
    snapshot: &'a RunGraphSnapshot,
    profile: &MachineProfileInput,
    obs: &ValidatedObservations,
    watch_ids: &mut Vec<&'a str>,
    node_patches: &mut Vec<NodeStatusPatch>,
) {
    if let Some(block) = snapshot
        .nodes
        .iter()
        .filter(|b| {
            b.parent_id.is_none()
                && crate::machine::graph::is_swarm_container_node(snapshot, b)
                && b.status == NodeStatus::Pending
        })
        .min_by_key(|b| b.seq_order)
    {
        watch_ids.push(block.node_id.as_str());
        node_patches.push(NodeStatusPatch::status_only(
            &block.node_id,
            NodeStatus::Ready,
        ));
    }

    let task_statuses: std::collections::BTreeMap<&acdd_core::ids::TaskRef, NodeStatus> = snapshot
        .nodes
        .iter()
        .filter(|n| n.kind == NodeKind::Task)
        .filter_map(|n| n.task_ref.as_ref().map(|tr| (tr, n.status)))
        .collect();

    unlock_eligible_pending_tasks(snapshot, profile, &task_statuses, obs, watch_ids, node_patches);
}
