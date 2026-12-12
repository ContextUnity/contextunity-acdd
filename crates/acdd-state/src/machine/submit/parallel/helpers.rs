//! Shared parallel container helpers, findings artifact codecs, and window activation.

use crate::machine::graph::resolve_gate_def_in_snapshot;
use crate::machine::inputs::{MachineFailRouting, MachineGateDef, MachineProfileInput};
use crate::machine::swarm::SwarmEvalContext;
use crate::machine::tree::{
    effective_node_status, find_next_linear_sibling, is_precompleted_skip,
    is_recovery_gate_sibling, is_swarm_container_node, is_terminal_eff, reset_subtree,
    resolve_relative_gate_target, upsert_patch,
};
use crate::types::{
    ArtifactKind, GateArtifactRecord, GateNodeRecord, NodeKind, NodeStatus, NodeStatusPatch,
    RejectionFindings, RejectionKind, RunGraphSnapshot,
};
use acdd_core::errors::{AcddError, ErrorCode};
use serde::Deserialize;
use serde_json::json;
use std::collections::BTreeSet;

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

pub(crate) use crate::machine::graph::shares_parallel_ancestor;

/// Resolve the owning parallel container node and definition when `node` is a direct child of a `mode: parallel` container.
pub(crate) fn resolve_parallel_parent<'a>(
    snapshot: &'a RunGraphSnapshot,
    profile: &'a MachineProfileInput,
    node: &GateNodeRecord,
) -> Option<(&'a GateNodeRecord, &'a MachineGateDef)> {
    let parent_id = node.parent_id.as_deref()?;
    let parent_node = crate::machine::graph::find_node(snapshot, parent_id).ok()?;
    let parent_gate = resolve_gate_def_in_snapshot(snapshot, profile, parent_node).ok()?;
    (parent_gate.mode == acdd_core::GateMode::Parallel).then_some((parent_node, parent_gate))
}

/// Resolved declarative `fail:` target node and `reset_context` flag.
pub(in crate::machine::submit) struct ResolvedFailRoute<'a> {
    pub(in crate::machine::submit) fail_id: &'a str,
    pub(in crate::machine::submit) target: &'a GateNodeRecord,
    pub(in crate::machine::submit) reset_context: bool,
}

fn is_fail_target_excluded(
    snapshot: &RunGraphSnapshot,
    profile: &MachineProfileInput,
    node: &GateNodeRecord,
    swarm_ctx: Option<&SwarmEvalContext<'_>>,
) -> Result<bool, AcddError> {
    if is_precompleted_skip(snapshot, &[], node) || node.status == NodeStatus::Cancelled {
        return Ok(true);
    }
    let (Some(sctx), Ok(gd)) = (
        swarm_ctx.filter(|_| node.status == NodeStatus::Pending),
        resolve_gate_def_in_snapshot(snapshot, profile, node),
    ) else {
        return Ok(false);
    };
    if !crate::machine::swarm::eval_node_when(snapshot, profile, node, gd, sctx, None, None)? {
        return Ok(true);
    }
    let mut children = snapshot
        .nodes
        .iter()
        .filter(|c| c.parent_id.as_deref() == Some(node.node_id.as_str()))
        .peekable();
    if node.kind == NodeKind::Container && gd.swarm.is_none() && children.peek().is_some() {
        return children.try_fold(true, |acc, c| {
            Ok(acc && is_fail_target_excluded(snapshot, profile, c, swarm_ctx)?)
        });
    }
    Ok(false)
}

/// Resolve `kind` against `routing` relative to `anchor_node`, failing closed if `routing` is a
/// route map without an entry for `kind`, and falling back to an available route if the primary
/// target is missing or excluded by `when:`.
pub(in crate::machine::submit) fn resolve_fail_route<'a>(
    snapshot: &'a RunGraphSnapshot,
    profile: &MachineProfileInput,
    anchor_node: &GateNodeRecord,
    routing: &'a MachineFailRouting,
    kind: &RejectionKind,
    swarm_ctx: Option<&SwarmEvalContext<'_>>,
) -> Result<ResolvedFailRoute<'a>, AcddError> {
    let err = |msg: String| AcddError::new(ErrorCode::WorkflowSchemaInvalid, msg);
    let anchor_id = &anchor_node.node_id;
    let resolve_direct =
        |fail_id: &'a str, reset_context: bool| -> Result<ResolvedFailRoute<'a>, AcddError> {
            let target =
                resolve_relative_gate_target(snapshot, anchor_node, fail_id).ok_or_else(|| {
                    err(format!(
                        "fail target '{fail_id}' not found in container of '{anchor_id}'"
                    ))
                })?;
            if is_fail_target_excluded(snapshot, profile, target, swarm_ctx)? {
                return Err(err(format!(
                "fail target '{fail_id}' in container of '{anchor_id}' is excluded by when:/skip"
            )));
            }
            Ok(ResolvedFailRoute {
                fail_id,
                target,
                reset_context,
            })
        };
    match routing {
        MachineFailRouting::Scalar(target_id) => resolve_direct(target_id.as_str(), false),
        MachineFailRouting::Routes(routes) => {
            let route = routes.iter().find(|r| &r.kind == kind).ok_or_else(|| {
                err(format!(
                    "rejection kind '{kind}' on '{anchor_id}' is not declared in fail route map"
                ))
            })?;
            if let Ok(found) = resolve_direct(route.to.as_str(), route.reset_context) {
                return Ok(found);
            }
            routes
                .iter()
                .filter(|r| !r.reset_context)
                .chain(routes.iter().filter(|r| r.reset_context))
                .find_map(|r| {
                    resolve_direct(r.to.as_str(), route.reset_context || r.reset_context).ok()
                })
                .ok_or_else(|| {
                    err(format!(
                        "fail target '{}' not found in container of '{anchor_id}'",
                        route.to
                    ))
                })
        }
    }
}

fn resolve_reentry_gate<'a>(
    snapshot: &'a RunGraphSnapshot,
    profile: &MachineProfileInput,
    anchor_node: &GateNodeRecord,
    resolved: &ResolvedFailRoute<'a>,
    swarm_ctx: Option<&SwarmEvalContext<'_>>,
) -> Option<&'a GateNodeRecord> {
    if resolved.target.parent_id != anchor_node.parent_id
        || resolved.target.seq_order <= anchor_node.seq_order
    {
        return None;
    }
    let mut cur = resolved.target;
    let mut seen = BTreeSet::from([cur.node_id.as_str()]);
    for _ in 0..snapshot.nodes.len() {
        let tg = resolve_gate_def_in_snapshot(snapshot, profile, cur).ok()?;
        let next = if let Some(next_id) = tg.pass.as_deref() {
            resolve_relative_gate_target(snapshot, cur, next_id)?
        } else if cur.node_id != resolved.target.node_id {
            snapshot
                .nodes
                .iter()
                .filter(|n| {
                    n.parent_id == cur.parent_id
                        && n.seq_order > cur.seq_order
                        && !is_recovery_gate_sibling(snapshot, profile, n)
                })
                .min_by_key(|n| n.seq_order)?
        } else {
            return None;
        };
        if !seen.insert(next.node_id.as_str())
            || next.status == NodeStatus::Cancelled
            || next.node_id == anchor_node.node_id
        {
            return None;
        }
        if !is_fail_target_excluded(snapshot, profile, next, swarm_ctx).unwrap_or(false)
            && next.parent_id == anchor_node.parent_id
            && next.seq_order < anchor_node.seq_order
        {
            return Some(next);
        }
        cur = next;
    }
    None
}

/// Determine the `reset_gate_id` whose cached worker context must be discarded, preferring the
/// earlier re-entry gate when the route targets a post-anchor recovery gate with an earlier
/// continuation edge.
pub(in crate::machine::submit) fn compute_reset_gate_id<'a>(
    snapshot: &'a RunGraphSnapshot,
    profile: &MachineProfileInput,
    anchor_node: &GateNodeRecord,
    resolved: &ResolvedFailRoute<'a>,
    swarm_ctx: Option<&SwarmEvalContext<'_>>,
) -> Option<&'a str> {
    resolved.reset_context.then(|| {
        resolve_reentry_gate(snapshot, profile, anchor_node, resolved, swarm_ctx)
            .unwrap_or(resolved.target)
            .gate_id
            .as_str()
    })
}

/// Reset an earlier re-entry gate and intermediate siblings (`< anchor_node.seq_order`) to
/// `Pending` when routing to a recovery sibling placed after `anchor_node`.
pub(in crate::machine::submit) fn reset_reentry_before_anchor<'a>(
    snapshot: &'a RunGraphSnapshot,
    profile: &MachineProfileInput,
    anchor_node: &'a GateNodeRecord,
    resolved: &ResolvedFailRoute<'a>,
    swarm_ctx: Option<&SwarmEvalContext<'_>>,
    watch_ids: &mut Vec<&'a str>,
    node_patches: &mut Vec<NodeStatusPatch>,
) {
    let Some(fb) = resolve_reentry_gate(snapshot, profile, anchor_node, resolved, swarm_ctx) else {
        return;
    };
    for prev in snapshot.nodes.iter().filter(|p| {
        p.parent_id == fb.parent_id
            && p.seq_order >= fb.seq_order
            && p.seq_order < anchor_node.seq_order
            && p.node_id != resolved.target.node_id
            && p.node_id != anchor_node.node_id
    }) {
        reset_subtree(
            snapshot,
            prev,
            NodeStatus::Pending,
            true,
            Some(&anchor_node.node_id),
            watch_ids,
            node_patches,
        );
    }
}

/// Build an [`ArtifactKind::Findings`] record with optional reset and barrier metadata.
#[allow(clippy::too_many_arguments)]
pub(in crate::machine::submit) fn build_findings_artifact(
    run_id: &acdd_core::contracts::ids::RunId,
    node_id: &str,
    claim_revision: u32,
    findings: &RejectionFindings,
    reset_worker_context: bool,
    reset_gate_id: Option<&str>,
    barrier_pending: Option<bool>,
    trace_row_id: Option<i64>,
    now_utc: &str,
) -> Result<GateArtifactRecord, AcddError> {
    let mut payload = json!({
        "kind": findings.kind,
        "reset_worker_context": reset_worker_context,
        "reset_gate_id": reset_gate_id,
        "summary": findings.summary,
        "blackboard_message_id": findings.blackboard_message_id,
        "items": findings.items,
    });
    if let Some(map) = payload.as_object_mut() {
        if let Some(bp) = barrier_pending {
            map.insert("barrier_pending".into(), json!(bp));
        }
        if let Some(tid) = trace_row_id {
            map.insert("trace_row_id".into(), json!(tid));
        }
    }
    let payload_json = serde_json::to_string(&payload).map_err(|err| {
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

pub(in crate::machine::submit) fn node_has_barrier_pending(
    snapshot: &RunGraphSnapshot,
    node: &GateNodeRecord,
) -> bool {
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

pub(crate) fn has_barrier_pending_siblings(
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

pub(crate) fn subtree_activation_limit(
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

pub(crate) enum PassChainOutcome<'a> {
    Activated,
    Exhausted(Option<&'a GateNodeRecord>),
}

pub(crate) fn activate_node_and_parallel_children<'a>(
    snapshot: &'a RunGraphSnapshot,
    profile: &MachineProfileInput,
    target: &'a GateNodeRecord,
    watch_ids: &mut Vec<&'a str>,
    node_patches: &mut Vec<NodeStatusPatch>,
) -> bool {
    if is_precompleted_skip(snapshot, node_patches, target) {
        return false;
    }
    let tid = target.node_id.as_str();
    upsert_patch(
        watch_ids,
        node_patches,
        tid,
        NodeStatusPatch::status_only(tid, NodeStatus::Ready),
        Some(NodeStatus::Ready),
    );
    if is_swarm_container_node(snapshot, target) {
        return true;
    }
    if target.kind == NodeKind::Container {
        let limit = subtree_activation_limit(snapshot, profile, target);
        let mut children: Vec<_> = snapshot
            .nodes
            .iter()
            .filter(|n| n.parent_id.as_deref() == Some(tid))
            .collect();
        children.sort_by_key(|n| n.seq_order);
        let mut activated = 0usize;
        for c in children {
            if activated >= limit {
                break;
            }
            if !is_precompleted_skip(snapshot, node_patches, c)
                && !is_terminal_eff(snapshot, node_patches, &c.node_id)
                && activate_node_and_parallel_children(
                    snapshot,
                    profile,
                    c,
                    watch_ids,
                    node_patches,
                )
            {
                activated += 1;
            }
        }
        if snapshot.nodes.iter().all(|c| {
            c.parent_id.as_deref() != Some(tid)
                || is_terminal_eff(snapshot, node_patches, &c.node_id)
        }) {
            upsert_patch(
                watch_ids,
                node_patches,
                tid,
                NodeStatusPatch::status_only(tid, NodeStatus::Completed),
                Some(NodeStatus::Completed),
            );
            return false;
        }
    }
    true
}

pub(crate) fn activate_pass_chain<'a>(
    snapshot: &'a RunGraphSnapshot,
    profile: &MachineProfileInput,
    start_node: &'a GateNodeRecord,
    initial_pass: Option<&str>,
    watch_ids: &mut Vec<&'a str>,
    node_patches: &mut Vec<NodeStatusPatch>,
) -> Result<PassChainOutcome<'a>, AcddError> {
    let mut cur_node = start_node;
    let mut cur_pass: Option<String> = initial_pass.map(str::to_owned);
    let mut seen: BTreeSet<&str> = BTreeSet::from([start_node.node_id.as_str()]);
    loop {
        let next_node = if let Some(pid) = cur_pass.as_deref() {
            let Some(next) = resolve_relative_gate_target(snapshot, cur_node, pid) else {
                let msg = format!(
                    "pass target '{pid}' not found in container of '{}'",
                    cur_node.node_id
                );
                return Err(AcddError::new(ErrorCode::WorkflowSchemaInvalid, msg));
            };
            next
        } else if let Some(n) = find_next_linear_sibling(snapshot, profile, node_patches, cur_node)
        {
            n
        } else {
            let tail = (cur_node.node_id != start_node.node_id).then_some(cur_node);
            return Ok(PassChainOutcome::Exhausted(tail));
        };
        if !seen.insert(next_node.node_id.as_str()) {
            return Ok(PassChainOutcome::Exhausted(None));
        }
        let eff = effective_node_status(snapshot, node_patches, &next_node.node_id);
        let skip = is_precompleted_skip(snapshot, node_patches, next_node);
        let backward = next_node.seq_order <= cur_node.seq_order;
        if backward {
            if eff == Some(NodeStatus::Cancelled) {
                return Ok(PassChainOutcome::Exhausted(None));
            }
            if !skip {
                reset_subtree(
                    snapshot,
                    next_node,
                    NodeStatus::Pending,
                    true,
                    None,
                    watch_ids,
                    node_patches,
                );
                for mid in &snapshot.nodes {
                    if mid.parent_id == next_node.parent_id
                        && mid.seq_order > next_node.seq_order
                        && mid.seq_order < cur_node.seq_order
                        && mid.node_id != cur_node.node_id
                    {
                        reset_subtree(
                            snapshot,
                            mid,
                            NodeStatus::Pending,
                            true,
                            None,
                            watch_ids,
                            node_patches,
                        );
                    }
                }
            }
        }
        if !backward && !skip && !matches!(eff, Some(NodeStatus::Pending | NodeStatus::Stale)) {
            return Ok(PassChainOutcome::Exhausted(None));
        }
        if !skip
            && activate_node_and_parallel_children(
                snapshot,
                profile,
                next_node,
                watch_ids,
                node_patches,
            )
        {
            return Ok(PassChainOutcome::Activated);
        }
        cur_node = next_node;
        cur_pass = resolve_gate_def_in_snapshot(snapshot, profile, next_node)
            .ok()
            .and_then(|d| d.pass.clone());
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
                    effective_node_status(snapshot, node_patches, &n.node_id),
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
                && effective_node_status(snapshot, node_patches, &n.node_id)
                    == Some(NodeStatus::Pending)
                && !node_has_barrier_pending(snapshot, n)
                && !is_precompleted_skip(snapshot, node_patches, n)
        })
        .collect();
    pending_children.sort_by_key(|n| n.seq_order);
    let mut slots = limit.saturating_sub(active_count);
    for child in pending_children {
        if slots == 0 {
            break;
        }
        if activate_node_and_parallel_children(snapshot, profile, child, watch_ids, node_patches) {
            slots -= 1;
        }
    }
}
