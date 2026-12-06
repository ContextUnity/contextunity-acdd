//! Parallel container admission, sliding-window promotion, and consolidated barrier failure.

use crate::machine::graph::{
    active_claim_for_node, build_preconditions, find_node, is_pre_task_root_node, resolve_gate_def,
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

/// Return `true` when `branch` (or any descendant of a `NodeKind::Container` branch) is `InProgress`.
pub(crate) fn is_branch_in_progress(snapshot: &RunGraphSnapshot, branch: &GateNodeRecord) -> bool {
    if branch.status == NodeStatus::InProgress {
        return true;
    }
    branch.kind == NodeKind::Container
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
    if branch.kind == NodeKind::Container {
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
        if resolve_gate_def(profile, parent).is_ok_and(|g| g.mode == GateMode::Parallel) {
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
    let parent_gate = resolve_gate_def(profile, parent_node).ok()?;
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

pub(super) fn activate_node_and_parallel_children<'a>(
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
    if target.kind == NodeKind::Container {
        let limit = resolve_gate_def(profile, target)
            .ok()
            .map(|g| match g.mode {
                acdd_core::GateMode::Parallel => g.max_concurrency.unwrap_or(usize::MAX).max(1),
                acdd_core::GateMode::Linear => 1,
            })
            .unwrap_or(1);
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

pub(super) fn promote_parallel_window<'a>(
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
                && matches!(n.status, NodeStatus::Ready | NodeStatus::InProgress)
        })
        .count();
    let mut pending_children: Vec<&GateNodeRecord> = snapshot
        .nodes
        .iter()
        .filter(|n| {
            n.parent_id.as_deref() == Some(parent_id)
                && n.node_id != completed_node_id
                && n.status == NodeStatus::Pending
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

    if node.kind != NodeKind::Container {
        return;
    }

    let limit = if status == NodeStatus::Ready {
        resolve_gate_def(profile, node)
            .ok()
            .map(|g| match g.mode {
                acdd_core::GateMode::Parallel => g.max_concurrency.unwrap_or(usize::MAX).max(1),
                acdd_core::GateMode::Linear => 1,
            })
            .unwrap_or(1)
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
pub(super) fn finalize_parallel_barrier_failure(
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
            && resolve_gate_def(profile, n)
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
            watch_ids.push(cid);
            let mut cpatch = NodeStatusPatch::status_only(cid, NodeStatus::Completed);
            cpatch.accepted_tree = Some(accepted_tree.clone());
            node_patches.push(cpatch);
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
            } else if !matches!(
                child.status,
                NodeStatus::Completed | NodeStatus::Cancelled | NodeStatus::Escalated
            ) {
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

    let mut completed_parents: Vec<&str> = Vec::new();
    let mut cur_node = node;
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
                        let mut trailing = completed_parents.clone();
                        trailing.push(node.node_id.as_str());
                        return finalize_parallel_barrier_failure(
                            snapshot,
                            profile,
                            grandparent_node,
                            grandparent_gate,
                            node,
                            gate,
                            claim_revision,
                            ClaimOutcome::Passed,
                            None,
                            obs,
                            profile.max_review_cycles,
                            &trailing,
                        )
                        .map(Some);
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
            return Ok(None);
        }
        watch_ids.push(parent_id.as_str());
        let mut parent_patch = NodeStatusPatch::status_only(parent_id, NodeStatus::Completed);
        parent_patch.accepted_tree = Some(Some(current_tree.clone()));
        transition.node_patches.push(parent_patch);
        completed_parents.push(parent_id.as_str());

        let Ok(parent_node) = find_node(snapshot, parent_id) else {
            break;
        };
        let Ok(parent_gate) = resolve_gate_def(profile, parent_node) else {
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
            }
            break;
        }
        cur_node = parent_node;
    }

    if is_pre_task_root_node(snapshot, node) {
        let other_pre_incomplete = snapshot.nodes.iter().any(|n| {
            is_pre_task_root_node(snapshot, n)
                && n.node_id != node.node_id
                && !completed_parents.contains(&n.node_id.as_str())
                && !matches!(n.status, NodeStatus::Completed | NodeStatus::Cancelled)
        });
        if !other_pre_incomplete {
            super::activate_tasks_after_pre_barrier(
                snapshot,
                obs,
                watch_ids,
                &mut transition.node_patches,
            );
        }
        return Ok(None);
    }

    let any_other_incomplete = snapshot.nodes.iter().any(|n| {
        n.node_id != node.node_id
            && !completed_parents.contains(&n.node_id.as_str())
            && !matches!(n.status, NodeStatus::Completed | NodeStatus::Cancelled)
    });
    if !any_other_incomplete {
        transition.new_run_status = Some(RunStatus::Completed);
        transition.completed_at = Some(obs.now_utc.clone());
    }
    Ok(None)
}
