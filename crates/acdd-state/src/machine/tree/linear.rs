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
use std::collections::BTreeSet;

/// Return `true` when `container` progresses its direct children linearly (`mode: linear` or shard root).
pub(crate) fn is_linear_container(
    snapshot: &RunGraphSnapshot,
    profile: &MachineProfileInput,
    container: &GateNodeRecord,
) -> bool {
    !is_swarm_container_node(snapshot, container)
        && (container.is_shard_root()
            || resolve_gate_def_in_snapshot(snapshot, profile, container)
                .is_ok_and(|g| g.mode == acdd_core::GateMode::Linear))
}

/// Return `true` when `candidate` is a recovery sibling in a linear container
/// (targeted by an earlier sibling's `fail:` route without any `pass:` targeting it).
pub(crate) fn is_recovery_gate_sibling(
    snapshot: &RunGraphSnapshot,
    profile: &MachineProfileInput,
    candidate: &GateNodeRecord,
) -> bool {
    if candidate.parent_id.is_none()
        && !is_pre_task_root_node(snapshot, candidate)
        && !is_post_task_root_node(snapshot, candidate)
    {
        return false;
    }
    if resolve_gate_def_in_snapshot(snapshot, profile, candidate).is_err() {
        return false;
    }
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
        return false;
    };
    let sibling_targets_candidate = |sib: &GateNodeRecord, on_fail: bool| -> bool {
        std::iter::once(sib)
            .chain(collect_descendant_nodes(snapshot, &sib.node_id))
            .any(|from_node| {
                let Ok(def) = resolve_gate_def_in_snapshot(snapshot, profile, from_node) else {
                    return false;
                };
                let selectors: Vec<&str> = if on_fail {
                    def.fail.as_ref().map(|f| f.targets()).unwrap_or_default()
                } else {
                    def.pass.as_deref().into_iter().collect()
                };
                selectors.into_iter().any(|selector_id| {
                    resolve_relative_gate_target(snapshot, from_node, selector_id)
                        .is_some_and(|target| target.node_id == candidate.node_id)
                })
            })
    };
    let targeted_by_earlier_fail = siblings[..cand_idx]
        .iter()
        .any(|s| sibling_targets_candidate(s, true));
    let targeted_by_any_pass = siblings.iter().any(|s| sibling_targets_candidate(s, false));
    targeted_by_earlier_fail && !targeted_by_any_pass
}

pub(crate) fn has_next_non_recovery_linear_sibling(
    snapshot: &RunGraphSnapshot,
    profile: &MachineProfileInput,
    patches: &[NodeStatusPatch],
    start: &GateNodeRecord,
) -> bool {
    let mut cur = start;
    let mut seen: BTreeSet<&str> = BTreeSet::from([start.node_id.as_str()]);
    while let Some(next) = find_next_linear_sibling(snapshot, profile, patches, cur) {
        if !seen.insert(next.node_id.as_str()) {
            return false;
        }
        if !is_precompleted_skip(snapshot, patches, next) {
            return true;
        }
        if let Some(pid) = resolve_gate_def_in_snapshot(snapshot, profile, next)
            .ok()
            .and_then(|d| d.pass.as_deref())
        {
            let Some(target) = resolve_relative_gate_target(snapshot, next, pid) else {
                return false;
            };
            if target.seq_order <= next.seq_order
                || is_recovery_gate_sibling(snapshot, profile, target)
                || !seen.insert(target.node_id.as_str())
            {
                return false;
            }
            if !is_precompleted_skip(snapshot, patches, target)
                && !is_terminal_eff(snapshot, patches, &target.node_id)
            {
                return true;
            }
            cur = target;
            continue;
        }
        cur = next;
    }
    false
}

pub(crate) fn cancel_pending_recovery_siblings_if_terminal<'a>(
    snapshot: &'a RunGraphSnapshot,
    profile: &MachineProfileInput,
    parent_node: &GateNodeRecord,
    exclude_id: &str,
    watch_ids: &mut Vec<&'a str>,
    plan: &mut TransitionPlan,
) -> bool {
    if !is_linear_container(snapshot, profile, parent_node) {
        return false;
    }
    let incomplete: Vec<&'a GateNodeRecord> = snapshot
        .nodes
        .iter()
        .filter(|n| {
            n.parent_id.as_deref() == Some(parent_node.node_id.as_str())
                && n.node_id != exclude_id
                && !is_terminal_eff(snapshot, &plan.node_patches, &n.node_id)
        })
        .collect();
    if incomplete.is_empty()
        || !incomplete.iter().all(|n| {
            effective_node_status(snapshot, &plan.node_patches, &n.node_id)
                == Some(NodeStatus::Pending)
                && is_recovery_gate_sibling(snapshot, profile, n)
        })
    {
        return false;
    }
    for n in incomplete {
        upsert_patch(
            watch_ids,
            plan,
            n.node_id.as_str(),
            NodeStatusPatch::status_only(&n.node_id, NodeStatus::Cancelled),
            Some(NodeStatus::Cancelled),
        );
    }
    true
}

pub(crate) fn find_next_linear_sibling<'a>(
    snapshot: &'a RunGraphSnapshot,
    profile: &MachineProfileInput,
    patches: &[crate::types::NodeStatusPatch],
    cur_node: &GateNodeRecord,
) -> Option<&'a GateNodeRecord> {
    let pick_next = |same: &dyn Fn(&GateNodeRecord) -> bool| {
        snapshot
            .nodes
            .iter()
            .filter(|n| {
                n.node_id != cur_node.node_id
                    && n.seq_order > cur_node.seq_order
                    && same(n)
                    && !is_recovery_gate_sibling(snapshot, profile, n)
                    && (matches!(
                        effective_node_status(snapshot, patches, &n.node_id),
                        Some(NodeStatus::Pending | NodeStatus::Stale)
                    ) || is_precompleted_skip(snapshot, patches, n))
            })
            .min_by_key(|n| n.seq_order)
    };
    if let Some(ref pid) = cur_node.parent_id {
        let parent = find_node(snapshot, pid).ok()?;
        return is_linear_container(snapshot, profile, parent)
            .then(|| pick_next(&|n| n.parent_id.as_deref() == Some(pid.as_str())))
            .flatten();
    }
    if is_pre_task_root_node(snapshot, cur_node) {
        return pick_next(&|n| is_pre_task_root_node(snapshot, n));
    }
    if is_post_task_root_node(snapshot, cur_node) {
        return pick_next(&|n| is_post_task_root_node(snapshot, n));
    }
    (is_root_region_candidate(snapshot, cur_node)
        && !snapshot
            .nodes
            .iter()
            .any(|n| is_swarm_container_node(snapshot, n) || n.task_ref.is_some()))
    .then(|| pick_next(&|n| is_root_region_candidate(snapshot, n)))
    .flatten()
}
