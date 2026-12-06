//! Eligible task unlocking and post-pre-barrier activation.

use crate::machine::graph::resolve_gate_def_in_snapshot;
use crate::machine::inputs::MachineProfileInput;
use crate::types::{
    NodeKind, NodeStatus, NodeStatusPatch, RunGraphSnapshot, ValidatedObservations,
};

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

pub(in crate::machine::submit) fn unblock_newly_ready_tasks<'a>(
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

    unlock_eligible_pending_tasks(
        snapshot,
        profile,
        &task_statuses,
        obs,
        watch_ids,
        node_patches,
    );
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
    unlock_eligible_pending_tasks(
        snapshot,
        profile,
        &task_statuses,
        obs,
        watch_ids,
        node_patches,
    );
}

pub(in crate::machine::submit) fn activate_tasks_after_pre_barrier<'a>(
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

    unlock_eligible_pending_tasks(
        snapshot,
        profile,
        &task_statuses,
        obs,
        watch_ids,
        node_patches,
    );
}
