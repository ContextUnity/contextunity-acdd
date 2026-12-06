//! Container and swarm completion propagation on gate acceptance.

use super::barrier::finalize_parallel_barrier_failure;
use super::helpers::{
    activate_node_and_parallel_children, has_barrier_pending_siblings,
    has_in_progress_sibling_branch, promote_parallel_window, resolve_parallel_parent,
};
use super::task_unlock::activate_tasks_after_pre_barrier;
use crate::machine::graph::{find_node, is_pre_task_root_node, resolve_gate_def_in_snapshot};
use crate::machine::inputs::{MachineGateDef, MachineProfileInput, SubmitEvaluation};
use crate::types::{
    ClaimOutcome, GateNodeRecord, NodeKind, NodeStatus, NodeStatusPatch, RunGraphSnapshot,
    RunStatus, TransitionPlan, ValidatedObservations,
};
use acdd_core::errors::AcddError;
use acdd_core::ids::TreeOid;

pub(super) enum PropagationOutcome<'a> {
    Early(Box<SubmitEvaluation>),
    StoppedAtIncompleteSibling,
    Completed {
        completed_parents: Vec<&'a str>,
        activated_next: bool,
    },
}

#[allow(clippy::too_many_arguments)]
pub(in crate::machine::submit) fn propagate_container_completion<'a>(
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
pub(in crate::machine::submit) fn handle_root_container_completion<'a>(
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
pub(in crate::machine::submit) fn complete_swarm_container_and_advance<'a>(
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
                        let extra = [
                            parent_task.node_id.as_str(),
                            container_node.node_id.as_str(),
                        ];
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
