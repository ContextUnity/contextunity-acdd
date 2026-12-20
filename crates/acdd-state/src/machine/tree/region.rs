//! Swarm-container and root-region node classification.

use super::gate_def::resolve_gate_def_in_snapshot;
use super::nav::ancestors;
use crate::machine::inputs::MachineProfileInput;
use crate::types::{GateNodeRecord, NodeKind, RunGraphSnapshot};
use acdd_core::errors::AcddError;

/// Return `true` when `node` is a `swarm:` (or legacy `tasks#<idx>`) container.
pub(crate) fn is_swarm_container_node(snapshot: &RunGraphSnapshot, node: &GateNodeRecord) -> bool {
    if node.kind != NodeKind::Container || node.is_shard_root() {
        return false;
    }
    if node.node_id.as_str().starts_with("tasks#") {
        return true;
    }
    !snapshot.nodes.iter().any(|c| {
        c.parent_id.as_ref().map(|p| p.as_str()) == Some(node.node_id.as_str())
            && !c.is_shard_root()
    })
}

pub(super) fn is_root_region_candidate(snapshot: &RunGraphSnapshot, node: &GateNodeRecord) -> bool {
    let swarm_ancs: Vec<&str> = snapshot
        .nodes
        .iter()
        .filter(|n| is_swarm_container_node(snapshot, n))
        .flat_map(|n| ancestors(snapshot, n).skip(1))
        .map(|a| a.node_id.as_str())
        .collect();
    node.task_ref.is_none()
        && !is_swarm_container_node(snapshot, node)
        && !ancestors(snapshot, node).any(|a| swarm_ancs.contains(&a.node_id.as_str()))
}

/// Return `true` if `node` is a post-task root gate.
pub fn is_post_task_root_node(snapshot: &RunGraphSnapshot, node: &GateNodeRecord) -> bool {
    let max_seq = snapshot
        .nodes
        .iter()
        .filter(|n| is_swarm_container_node(snapshot, n) || n.task_ref.is_some())
        .map(|n| n.seq_order)
        .max();
    is_root_region_candidate(snapshot, node) && max_seq.is_some_and(|m| node.seq_order > m)
}

/// Return `true` if `node` is a pre-task root gate or container.
pub fn is_pre_task_root_node(snapshot: &RunGraphSnapshot, node: &GateNodeRecord) -> bool {
    let min_seq = snapshot
        .nodes
        .iter()
        .filter(|n| n.task_ref.is_none() && is_swarm_container_node(snapshot, n))
        .map(|n| n.seq_order)
        .min();
    is_root_region_candidate(snapshot, node) && min_seq.is_some_and(|m| node.seq_order < m)
}

pub(crate) fn shares_parallel_ancestor(
    snapshot: &RunGraphSnapshot,
    profile: &MachineProfileInput,
    a: &GateNodeRecord,
    b: &GateNodeRecord,
) -> Result<bool, AcddError> {
    for p in ancestors(snapshot, a).skip(1) {
        if p.is_shard_root() {
            continue;
        }
        let g = resolve_gate_def_in_snapshot(snapshot, profile, p)?;
        if (g.mode == acdd_core::GateMode::Parallel || g.swarm.is_some())
            && ancestors(snapshot, b)
                .skip(1)
                .any(|bp| bp.node_id == p.node_id)
        {
            return Ok(true);
        }
    }
    Ok(false)
}
