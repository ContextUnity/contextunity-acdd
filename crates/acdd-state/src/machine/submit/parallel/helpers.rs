//! Parallel container window activation, branch progress, and parent resolution.

use super::findings::node_has_barrier_pending;
use crate::machine::graph::resolve_gate_def_in_snapshot;
use crate::machine::inputs::{MachineGateDef, MachineProfileInput};
use crate::machine::tree::gate_def::resolve_relative_gate_target;
use crate::machine::tree::linear::find_next_linear_sibling;
use crate::machine::tree::patch::{
    effective_node_status, is_precompleted_skip, is_terminal_eff, reset_subtree, upsert_patch,
};
use crate::machine::tree::region::is_swarm_container_node;
use crate::types::{
    GateNodeRecord, NodeKind, NodeStatus, NodeStatusPatch, RunGraphSnapshot, TransitionPlan,
};
use acdd_core::errors::{AcddError, ErrorCode};
use std::collections::BTreeSet;

/// Return `true` when `branch` (or any descendant of a `NodeKind::Container` branch) is `InProgress`.
pub(crate) fn is_branch_in_progress(snapshot: &RunGraphSnapshot, branch: &GateNodeRecord) -> bool {
    if branch.status == NodeStatus::InProgress {
        return true;
    }
    branch.kind == NodeKind::Container
        && snapshot.nodes.iter().any(|child| {
            child.parent_id.as_ref().map(|p| p.as_str()) == Some(branch.node_id.as_str())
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
            if child.parent_id.as_ref().map(|p| p.as_str()) == Some(branch.node_id.as_str()) {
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
        if child.parent_id.as_ref().map(|p| p.as_str()) == Some(parent_id)
            && child.node_id.as_str() != exclude_node_id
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
) -> Result<Option<(&'a GateNodeRecord, &'a MachineGateDef)>, AcddError> {
    let Some(parent_id) = node.parent_id.as_ref().map(|p| p.as_str()) else {
        return Ok(None);
    };
    let parent_node = crate::machine::graph::find_node(snapshot, parent_id)?;
    if parent_node.is_shard_root() {
        return Ok(None);
    }
    let parent_gate = resolve_gate_def_in_snapshot(snapshot, profile, parent_node)?;
    Ok((parent_gate.mode == acdd_core::GateMode::Parallel).then_some((parent_node, parent_gate)))
}

pub(crate) fn subtree_activation_limit(
    snapshot: &RunGraphSnapshot,
    profile: &MachineProfileInput,
    node: &GateNodeRecord,
) -> Result<usize, AcddError> {
    if node.kind != NodeKind::Container || node.is_shard_root() {
        return Ok(1);
    }
    let g = resolve_gate_def_in_snapshot(snapshot, profile, node)?;
    Ok(match g.mode {
        acdd_core::GateMode::Parallel => g.max_concurrency.unwrap_or(usize::MAX).max(1),
        acdd_core::GateMode::Linear => 1,
    })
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
    plan: &mut TransitionPlan,
) -> Result<bool, AcddError> {
    if is_precompleted_skip(snapshot, &plan.node_patches, target) {
        return Ok(false);
    }
    let tid = target.node_id.as_str();
    upsert_patch(
        watch_ids,
        plan,
        tid,
        NodeStatusPatch::status_only(tid, NodeStatus::Ready),
        Some(NodeStatus::Ready),
    );
    if is_swarm_container_node(snapshot, target) {
        return Ok(true);
    }
    if target.kind == NodeKind::Container {
        let limit = subtree_activation_limit(snapshot, profile, target)?;
        let mut children: Vec<_> = snapshot
            .nodes
            .iter()
            .filter(|n| n.parent_id.as_ref().map(|p| p.as_str()) == Some(tid))
            .collect();
        children.sort_by_key(|n| n.seq_order);
        let mut activated = 0usize;
        for c in children {
            if activated >= limit {
                break;
            }
            if !is_precompleted_skip(snapshot, &plan.node_patches, c)
                && !is_terminal_eff(snapshot, &plan.node_patches, c.node_id.as_str())
                && activate_node_and_parallel_children(snapshot, profile, c, watch_ids, plan)?
            {
                activated += 1;
            }
        }
        if snapshot.nodes.iter().all(|c| {
            c.parent_id.as_ref().map(|p| p.as_str()) != Some(tid)
                || is_terminal_eff(snapshot, &plan.node_patches, c.node_id.as_str())
        }) {
            upsert_patch(
                watch_ids,
                plan,
                tid,
                NodeStatusPatch::status_only(tid, NodeStatus::Completed),
                Some(NodeStatus::Completed),
            );
            return Ok(false);
        }
    }
    Ok(true)
}

fn resolve_next_pass_node<'a>(
    snapshot: &'a RunGraphSnapshot,
    profile: &MachineProfileInput,
    node_patches: &[NodeStatusPatch],
    cur_node: &'a GateNodeRecord,
    cur_pass: Option<&str>,
) -> Result<Option<&'a GateNodeRecord>, AcddError> {
    if let Some(pid) = cur_pass {
        let Some(next) = resolve_relative_gate_target(snapshot, cur_node, pid) else {
            let msg = format!(
                "pass target '{pid}' not found in container of '{}'",
                cur_node.node_id
            );
            return Err(AcddError::new(ErrorCode::WorkflowSchemaInvalid, msg));
        };
        return Ok(Some(next));
    }
    find_next_linear_sibling(snapshot, profile, node_patches, cur_node)
}

fn prepare_backward_pass_jump<'a>(
    snapshot: &'a RunGraphSnapshot,
    next_node: &'a GateNodeRecord,
    cur_node: &GateNodeRecord,
    eff: Option<NodeStatus>,
    skip: bool,
    watch_ids: &mut Vec<&'a str>,
    plan: &mut TransitionPlan,
) -> bool {
    if eff == Some(NodeStatus::Cancelled) {
        return false;
    }
    if skip {
        return true;
    }
    reset_subtree(
        snapshot,
        next_node,
        NodeStatus::Pending,
        true,
        None,
        watch_ids,
        plan,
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
                plan,
            );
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
    plan: &mut TransitionPlan,
) -> Result<PassChainOutcome<'a>, AcddError> {
    let mut cur_node = start_node;
    let mut cur_pass: Option<String> = initial_pass.map(str::to_owned);
    let mut seen: BTreeSet<&str> = BTreeSet::from([start_node.node_id.as_str()]);
    loop {
        let Some(next_node) = resolve_next_pass_node(
            snapshot,
            profile,
            &plan.node_patches,
            cur_node,
            cur_pass.as_deref(),
        )?
        else {
            let tail = (cur_node.node_id != start_node.node_id).then_some(cur_node);
            return Ok(PassChainOutcome::Exhausted(tail));
        };
        if !seen.insert(next_node.node_id.as_str()) {
            return Ok(PassChainOutcome::Exhausted(None));
        }
        let eff = effective_node_status(snapshot, &plan.node_patches, next_node.node_id.as_str());
        let skip = is_precompleted_skip(snapshot, &plan.node_patches, next_node);
        let backward = next_node.seq_order <= cur_node.seq_order;
        let can_advance = if backward {
            prepare_backward_pass_jump(snapshot, next_node, cur_node, eff, skip, watch_ids, plan)
        } else {
            skip || matches!(eff, Some(NodeStatus::Pending | NodeStatus::Stale))
        };
        if !can_advance {
            return Ok(PassChainOutcome::Exhausted(None));
        }
        if !skip
            && activate_node_and_parallel_children(snapshot, profile, next_node, watch_ids, plan)?
        {
            return Ok(PassChainOutcome::Activated);
        }
        cur_node = next_node;
        cur_pass = resolve_gate_def_in_snapshot(snapshot, profile, next_node)?
            .pass
            .clone();
    }
}

pub(crate) fn promote_parallel_window<'a>(
    snapshot: &'a RunGraphSnapshot,
    profile: &MachineProfileInput,
    parent_id: &str,
    parent_gate: &MachineGateDef,
    completed_node_id: &str,
    watch_ids: &mut Vec<&'a str>,
    plan: &mut TransitionPlan,
) -> Result<(), AcddError> {
    let limit = parent_gate.max_concurrency.unwrap_or(usize::MAX).max(1);
    let active_count = snapshot
        .nodes
        .iter()
        .filter(|n| {
            n.parent_id.as_ref().map(|p| p.as_str()) == Some(parent_id)
                && n.node_id.as_str() != completed_node_id
                && matches!(
                    effective_node_status(snapshot, &plan.node_patches, n.node_id.as_str()),
                    Some(NodeStatus::Ready | NodeStatus::InProgress)
                )
        })
        .count();
    let mut pending_children: Vec<&GateNodeRecord> = snapshot
        .nodes
        .iter()
        .filter(|n| {
            n.parent_id.as_ref().map(|p| p.as_str()) == Some(parent_id)
                && n.node_id.as_str() != completed_node_id
                && effective_node_status(snapshot, &plan.node_patches, n.node_id.as_str())
                    == Some(NodeStatus::Pending)
                && !node_has_barrier_pending(snapshot, n)
                && !is_precompleted_skip(snapshot, &plan.node_patches, n)
        })
        .collect();
    pending_children.sort_by_key(|n| n.seq_order);
    let mut slots = limit.saturating_sub(active_count);
    for child in pending_children {
        if slots == 0 {
            break;
        }
        if activate_node_and_parallel_children(snapshot, profile, child, watch_ids, plan)? {
            slots -= 1;
        }
    }
    Ok(())
}
