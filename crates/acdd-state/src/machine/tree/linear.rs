//! Linear-container sibling progression and recovery-sibling handling.

use super::gate_def::{resolve_gate_def_in_snapshot, resolve_relative_gate_target};
use super::nav::{collect_descendant_nodes, find_node};
use super::patch::{effective_node_status, is_precompleted_skip, is_terminal_eff, upsert_patch};
use super::region::{
    is_post_task_root_node, is_pre_task_root_node, is_root_region_candidate,
    is_swarm_container_node,
};
use crate::machine::inputs::MachineProfileInput;
use crate::types::{GateNodeRecord, NodeStatus, NodeStatusPatch, RunGraphSnapshot, TransitionPlan};
use acdd_core::errors::AcddError;
use std::collections::BTreeSet;

/// Return `true` when `container` progresses its direct children linearly (`mode: linear` or shard root).
pub(crate) fn is_linear_container(
    snapshot: &RunGraphSnapshot,
    profile: &MachineProfileInput,
    container: &GateNodeRecord,
) -> Result<bool, AcddError> {
    if is_swarm_container_node(snapshot, container) {
        return Ok(false);
    }
    if container.is_shard_root() {
        return Ok(true);
    }
    Ok(
        resolve_gate_def_in_snapshot(snapshot, profile, container)?.mode
            == acdd_core::GateMode::Linear,
    )
}

fn sibling_targets_candidate(
    snapshot: &RunGraphSnapshot,
    profile: &MachineProfileInput,
    sib: &GateNodeRecord,
    candidate_id: &str,
    on_fail: bool,
) -> Result<bool, AcddError> {
    for from_node in
        std::iter::once(sib).chain(collect_descendant_nodes(snapshot, sib.node_id.as_str()))
    {
        if from_node.is_shard_root() || from_node.status == NodeStatus::Cancelled {
            continue;
        }
        let def = resolve_gate_def_in_snapshot(snapshot, profile, from_node)?;
        let selectors: Vec<&str> = if on_fail {
            let mut out = def.fail.as_ref().map(|f| f.targets()).unwrap_or_default();
            if let Some(target) = def.on_exhausted.as_deref() {
                out.push(target);
            }
            out
        } else {
            def.pass.as_deref().into_iter().collect()
        };
        if selectors.into_iter().any(|selector_id| {
            resolve_relative_gate_target(snapshot, from_node, selector_id)
                .is_some_and(|target| target.node_id.as_str() == candidate_id)
        }) {
            return Ok(true);
        }
    }
    Ok(false)
}

/// Return `true` when `candidate` is a recovery sibling in a linear container
/// (targeted by an earlier sibling's `fail:` route without any `pass:` targeting it).
pub(crate) fn is_recovery_gate_sibling(
    snapshot: &RunGraphSnapshot,
    profile: &MachineProfileInput,
    candidate: &GateNodeRecord,
) -> Result<bool, AcddError> {
    if candidate.is_shard_root()
        || (candidate.parent_id.is_none()
            && !is_pre_task_root_node(snapshot, candidate)
            && !is_post_task_root_node(snapshot, candidate))
    {
        return Ok(false);
    }
    resolve_gate_def_in_snapshot(snapshot, profile, candidate)?;
    let mut siblings: Vec<&GateNodeRecord> = snapshot
        .nodes
        .iter()
        .filter(|n| {
            n.parent_id == candidate.parent_id
                && (candidate.parent_id.is_some()
                    || (is_pre_task_root_node(snapshot, n)
                        == is_pre_task_root_node(snapshot, candidate)
                        && is_post_task_root_node(snapshot, n)
                            == is_post_task_root_node(snapshot, candidate)))
        })
        .collect();
    siblings.sort_by_key(|n| n.seq_order);
    let Some(cand_idx) = siblings.iter().position(|n| n.node_id == candidate.node_id) else {
        return Ok(false);
    };
    let mut targeted_by_earlier_fail = false;
    for s in &siblings[..cand_idx] {
        if sibling_targets_candidate(snapshot, profile, s, candidate.node_id.as_str(), true)? {
            targeted_by_earlier_fail = true;
            break;
        }
    }
    if !targeted_by_earlier_fail {
        return Ok(false);
    }
    for s in &siblings {
        if sibling_targets_candidate(snapshot, profile, s, candidate.node_id.as_str(), false)? {
            return Ok(false);
        }
    }
    Ok(true)
}

pub(crate) fn has_next_non_recovery_linear_sibling(
    snapshot: &RunGraphSnapshot,
    profile: &MachineProfileInput,
    patches: &[NodeStatusPatch],
    start: &GateNodeRecord,
) -> Result<bool, AcddError> {
    let mut cur = start;
    let mut seen: BTreeSet<&str> = BTreeSet::from([start.node_id.as_str()]);
    while let Some(next) = find_next_linear_sibling(snapshot, profile, patches, cur)? {
        if !seen.insert(next.node_id.as_str()) {
            return Ok(false);
        }
        if !is_precompleted_skip(snapshot, patches, next) {
            return Ok(true);
        }
        if next.is_shard_root() {
            cur = next;
            continue;
        }
        if let Some(pid) = resolve_gate_def_in_snapshot(snapshot, profile, next)?
            .pass
            .as_deref()
        {
            let Some(target) = resolve_relative_gate_target(snapshot, next, pid) else {
                return Ok(false);
            };
            if target.seq_order <= next.seq_order
                || is_recovery_gate_sibling(snapshot, profile, target)?
                || !seen.insert(target.node_id.as_str())
            {
                return Ok(false);
            }
            if !is_precompleted_skip(snapshot, patches, target)
                && !is_terminal_eff(snapshot, patches, target.node_id.as_str())
            {
                return Ok(true);
            }
            cur = target;
            continue;
        }
        cur = next;
    }
    Ok(false)
}

pub(crate) fn cancel_pending_recovery_siblings_if_terminal<'a>(
    snapshot: &'a RunGraphSnapshot,
    profile: &MachineProfileInput,
    parent_node: &GateNodeRecord,
    exclude_id: &str,
    watch_ids: &mut Vec<&'a str>,
    plan: &mut TransitionPlan,
) -> Result<bool, AcddError> {
    if !is_linear_container(snapshot, profile, parent_node)? {
        return Ok(false);
    }
    let incomplete: Vec<&'a GateNodeRecord> = snapshot
        .nodes
        .iter()
        .filter(|n| {
            n.parent_id.as_ref().map(|p| p.as_str()) == Some(parent_node.node_id.as_str())
                && n.node_id.as_str() != exclude_id
                && !is_terminal_eff(snapshot, &plan.node_patches, n.node_id.as_str())
        })
        .collect();
    if incomplete.is_empty() {
        return Ok(false);
    }
    for n in &incomplete {
        if effective_node_status(snapshot, &plan.node_patches, n.node_id.as_str())
            != Some(NodeStatus::Pending)
            || !is_recovery_gate_sibling(snapshot, profile, n)?
        {
            return Ok(false);
        }
    }
    for n in incomplete {
        upsert_patch(
            watch_ids,
            plan,
            n.node_id.as_str(),
            NodeStatusPatch::status_only(n.node_id.as_str(), NodeStatus::Cancelled),
            Some(NodeStatus::Cancelled),
        );
    }
    Ok(true)
}

pub(crate) fn pick_next_non_recovery<'a>(
    snapshot: &'a RunGraphSnapshot,
    profile: &MachineProfileInput,
    cur_node: &GateNodeRecord,
    same: impl Fn(&GateNodeRecord) -> bool,
) -> Result<Option<&'a GateNodeRecord>, AcddError> {
    let mut cands: Vec<&'a GateNodeRecord> = snapshot
        .nodes
        .iter()
        .filter(|n| n.node_id != cur_node.node_id && n.seq_order > cur_node.seq_order && same(n))
        .collect();
    cands.sort_by_key(|n| n.seq_order);
    for n in cands {
        if !is_recovery_gate_sibling(snapshot, profile, n)? {
            return Ok(Some(n));
        }
    }
    Ok(None)
}

pub(crate) fn find_next_linear_sibling<'a>(
    snapshot: &'a RunGraphSnapshot,
    profile: &MachineProfileInput,
    patches: &[crate::types::NodeStatusPatch],
    cur_node: &GateNodeRecord,
) -> Result<Option<&'a GateNodeRecord>, AcddError> {
    let pick_next = |same: &dyn Fn(&GateNodeRecord) -> bool| {
        pick_next_non_recovery(snapshot, profile, cur_node, |n| {
            same(n)
                && (matches!(
                    effective_node_status(snapshot, patches, n.node_id.as_str()),
                    Some(NodeStatus::Pending | NodeStatus::Stale)
                ) || is_precompleted_skip(snapshot, patches, n))
        })
    };
    if let Some(ref pid) = cur_node.parent_id {
        let parent = find_node(snapshot, pid.as_str())?;
        return if is_linear_container(snapshot, profile, parent)? {
            pick_next(&|n| n.parent_id.as_ref().map(|p| p.as_str()) == Some(pid.as_str()))
        } else {
            Ok(None)
        };
    }
    if is_pre_task_root_node(snapshot, cur_node) {
        return pick_next(&|n| n.parent_id.is_none() && is_pre_task_root_node(snapshot, n));
    }
    if is_post_task_root_node(snapshot, cur_node) {
        return pick_next(&|n| n.parent_id.is_none() && is_post_task_root_node(snapshot, n));
    }
    if is_root_region_candidate(snapshot, cur_node)
        && !snapshot
            .nodes
            .iter()
            .any(|n| is_swarm_container_node(snapshot, n) || n.task_ref.is_some())
    {
        return pick_next(&|n| n.parent_id.is_none() && is_root_region_candidate(snapshot, n));
    }
    Ok(None)
}
