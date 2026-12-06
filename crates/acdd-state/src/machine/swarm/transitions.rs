//! Post-submit `swarm:` transitions: container materialization, `seq_order` slot
//! insertion, `when:` activation/skipping, and lazy `swarm.supervisor` evaluation.

use super::ctx::{
    collect_gate_outputs_with_plan, collect_known_gate_ids, coordinator_mentions, matches_when_ctx,
    resolve_top_or_root_gate, SwarmEvalContext,
};
use super::materialize::materialize_swarm_container;
use crate::machine::inputs::{MachineGateDef, MachineProfileInput};
use crate::types::{
    BlackboardRecord, BlackboardStatus, BlackboardTopic, GateNodeRecord, IsolationMode, NodeKind,
    NodeStatus, NodeStatusPatch, NodeVersionExpectation, RunGraphSnapshot, RunStatus, SubmitAction,
    TaskDependencyRecord, TransitionPlan, ValidatedObservations,
};
use crate::workflow::when::WhenEvalContext;
use acdd_core::errors::AcddError;
use acdd_core::swarm::SwarmSupervisorDef;
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet, VecDeque};

/// Lazy `swarm.supervisor` evaluation state (0 tokens when `Dormant` or `Settled`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum SwarmSupervisorStatus {
    /// Healthy/no trigger matched or `max_interventions` reached.
    Dormant,
    /// All shards in the container have reached terminal status.
    Settled,
    /// Wake the configured supervisor agent.
    Wake {
        /// Configured supervisor agent name.
        agent: String,
        /// Trigger reason (`reject`, `escalated`, `stalled`, etc.).
        reason: String,
        /// Updated cumulative intervention count.
        interventions: u32,
    },
}

/// Output produced by [`apply_post_submit_swarm_transitions`].
#[derive(Debug, Clone, Default)]
pub(crate) struct PostSubmitSwarmAdditions {
    /// Newly materialized `Task` and `TaskGate` nodes.
    pub added_nodes: Vec<GateNodeRecord>,
    /// Newly materialized intra-swarm `depends_on` edges.
    pub added_dependencies: Vec<TaskDependencyRecord>,
    /// Per-shard `inputs` payloads keyed by `node_id`.
    pub shard_inputs: Vec<(String, Value)>,
    /// Atomic `seq_order` updates for existing nodes shifted past newly materialized shards.
    pub seq_order_updates: Vec<(String, u32)>,
    /// Updated `supervisor_interventions` counts keyed by container `node_id`.
    pub supervisor_interventions: Vec<(String, u32)>,
}

fn upsert_node_status_patch(patches: &mut Vec<NodeStatusPatch>, node_id: &str, status: NodeStatus) {
    if let Some(existing) = patches.iter_mut().find(|p| p.node_id == node_id) {
        existing.new_status = status;
    } else {
        patches.push(NodeStatusPatch::status_only(node_id, status));
    }
}

pub(crate) fn effective_node_status(
    snapshot: &RunGraphSnapshot,
    patches: &[NodeStatusPatch],
    node_id: &str,
) -> Option<NodeStatus> {
    if let Some(patch) = patches.iter().rev().find(|p| p.node_id == node_id) {
        return Some(patch.new_status);
    }
    snapshot
        .nodes
        .iter()
        .find(|n| n.node_id == node_id)
        .map(|n| n.status)
}

/// Evaluate lazy `swarm.supervisor` state for `container_node_id` using effective
/// post-transition node statuses (`patches`).
pub(crate) fn evaluate_swarm_supervisor(
    snapshot: &RunGraphSnapshot,
    patches: &[NodeStatusPatch],
    container_node_id: &str,
    sup: &SwarmSupervisorDef,
    prior_interventions: u32,
    rejected_node_id: Option<&str>,
    settled_override: bool,
) -> SwarmSupervisorStatus {
    let children: Vec<&GateNodeRecord> = snapshot
        .nodes
        .iter()
        .filter(|n| n.parent_id.as_deref() == Some(container_node_id))
        .collect();
    let eff_status = |n: &GateNodeRecord| {
        effective_node_status(snapshot, patches, &n.node_id).unwrap_or(n.status)
    };
    if settled_override
        || children.is_empty()
        || (rejected_node_id.is_none()
            && children
                .iter()
                .all(|n| matches!(eff_status(n), NodeStatus::Completed | NodeStatus::Cancelled)))
    {
        return SwarmSupervisorStatus::Settled;
    }

    let child_matches = |pred: &dyn Fn(&GateNodeRecord) -> bool| {
        children.iter().any(|n| {
            pred(n)
                || snapshot
                    .nodes
                    .iter()
                    .any(|g| g.parent_id.as_deref() == Some(n.node_id.as_str()) && pred(g))
        })
    };

    let triggered_reason = sup.wake_on.iter().find(|cond| match cond.as_str() {
        "escalated" | "stuck" => child_matches(&|n| eff_status(n) == NodeStatus::Escalated),
        "reject" | "failed" => rejected_node_id.is_some(),
        "stalled" => child_matches(&|n| eff_status(n) == NodeStatus::Stale),
        _ => false,
    });

    if let Some(reason) = triggered_reason {
        if sup
            .max_interventions
            .is_none_or(|max| prior_interventions < max)
        {
            return SwarmSupervisorStatus::Wake {
                agent: sup.agent.clone(),
                reason: reason.clone(),
                interventions: prior_interventions + 1,
            };
        }
    }
    SwarmSupervisorStatus::Dormant
}

fn find_next_activation_target<'a>(
    snapshot: &'a RunGraphSnapshot,
    patches: &[NodeStatusPatch],
    live_seqs: &BTreeMap<String, u32>,
    obs: &ValidatedObservations,
    current_node: &GateNodeRecord,
    current_gate: &MachineGateDef,
    is_post_task_root: fn(&RunGraphSnapshot, &GateNodeRecord) -> bool,
) -> Option<&'a GateNodeRecord> {
    if let Some(ref pass_id) = current_gate.pass {
        return snapshot
            .nodes
            .iter()
            .find(|n| n.parent_id == current_node.parent_id && n.gate_id == *pass_id);
    }
    if current_node.parent_id.is_some() {
        return None;
    }

    let cur_seq = live_seqs
        .get(&current_node.node_id)
        .copied()
        .unwrap_or(current_node.seq_order);

    if crate::machine::graph::is_pre_task_root_node(snapshot, current_node) {
        let other_pre_incomplete = snapshot.nodes.iter().any(|n| {
            crate::machine::graph::is_pre_task_root_node(snapshot, n)
                && n.node_id != current_node.node_id
                && !matches!(
                    effective_node_status(snapshot, patches, &n.node_id),
                    Some(NodeStatus::Completed | NodeStatus::Cancelled)
                )
        });
        if other_pre_incomplete {
            return None;
        }
        if let Some(first_swarm) = snapshot
            .nodes
            .iter()
            .filter(|n| {
                n.parent_id.is_none()
                    && crate::machine::graph::is_swarm_container_node(snapshot, n)
                    && effective_node_status(snapshot, patches, &n.node_id)
                        == Some(NodeStatus::Pending)
            })
            .min_by_key(|n| live_seqs.get(&n.node_id).copied().unwrap_or(n.seq_order))
        {
            return Some(first_swarm);
        }
    } else if crate::machine::graph::is_swarm_container_node(snapshot, current_node) {
        if let Some(next_swarm) = snapshot
            .nodes
            .iter()
            .filter(|n| {
                n.parent_id.is_none()
                    && crate::machine::graph::is_swarm_container_node(snapshot, n)
                    && live_seqs.get(&n.node_id).copied().unwrap_or(n.seq_order) > cur_seq
                    && effective_node_status(snapshot, patches, &n.node_id)
                        == Some(NodeStatus::Pending)
            })
            .min_by_key(|n| live_seqs.get(&n.node_id).copied().unwrap_or(n.seq_order))
        {
            return Some(next_swarm);
        }
    }

    let others_tasks_done = snapshot.nodes.iter().all(|n| {
        (!matches!(n.kind, NodeKind::Task)
            && !crate::machine::graph::is_swarm_container_node(snapshot, n))
            || n.node_id == current_node.node_id
            || matches!(
                effective_node_status(snapshot, patches, &n.node_id),
                Some(NodeStatus::Completed | NodeStatus::Cancelled)
            )
    });
    if others_tasks_done
        && (snapshot.run.isolation != IsolationMode::Worktree || obs.unintegrated_tasks.is_empty())
    {
        return snapshot
            .nodes
            .iter()
            .filter(|n| {
                is_post_task_root(snapshot, n)
                    && effective_node_status(snapshot, patches, &n.node_id)
                        == Some(NodeStatus::Pending)
            })
            .min_by_key(|n| live_seqs.get(&n.node_id).copied().unwrap_or(n.seq_order));
    }
    None
}

/// Evaluate `gate_def.when` for `node`; if false, optionally mark all descendants `Completed`
/// and cascade activation to the next sibling. Returns `Ok(true)` when skipped.
#[allow(clippy::too_many_arguments)]
fn try_skip_node_via_when(
    snapshot: &RunGraphSnapshot,
    profile: &MachineProfileInput,
    live_seqs: &BTreeMap<String, u32>,
    obs: &ValidatedObservations,
    submitted_node: &GateNodeRecord,
    action: SubmitAction,
    node: &GateNodeRecord,
    gate_def: &MachineGateDef,
    swarm_ctx: &SwarmEvalContext<'_>,
    known_gates: &BTreeSet<String>,
    gate_outputs: &BTreeMap<String, Value>,
    complete_descendants: bool,
    plan: &mut TransitionPlan,
    queue: &mut VecDeque<String>,
    is_post_task_root: fn(&RunGraphSnapshot, &GateNodeRecord) -> bool,
) -> Result<bool, AcddError> {
    if gate_def.when.is_none() {
        return Ok(false);
    }
    let ctx = WhenEvalContext {
        tags: &node.tags,
        spec: swarm_ctx.spec_json,
        input: swarm_ctx.run_inputs,
        item: None,
        event: swarm_ctx.run_event,
        diff: swarm_ctx.diff_json,
        gates: Some(gate_outputs),
    };
    if matches_when_ctx(gate_def.when.as_deref(), &ctx, &profile.tags, known_gates)? {
        return Ok(false);
    }
    if complete_descendants {
        let mut desc_queue: VecDeque<&str> = VecDeque::from([node.node_id.as_str()]);
        while let Some(pid) = desc_queue.pop_front() {
            for child in &snapshot.nodes {
                if child.parent_id.as_deref() == Some(pid) {
                    if !matches!(
                        effective_node_status(snapshot, &plan.node_patches, &child.node_id),
                        Some(NodeStatus::Completed | NodeStatus::Cancelled)
                    ) {
                        upsert_node_status_patch(
                            &mut plan.node_patches,
                            &child.node_id,
                            NodeStatus::Completed,
                        );
                    }
                    desc_queue.push_back(child.node_id.as_str());
                }
            }
        }
    }
    cascade_next_activation(
        snapshot,
        profile,
        live_seqs,
        obs,
        submitted_node,
        action,
        node,
        gate_def,
        NodeStatus::Completed,
        plan,
        queue,
        is_post_task_root,
    )?;
    Ok(true)
}

#[allow(clippy::too_many_arguments)]
fn cascade_next_activation(
    snapshot: &RunGraphSnapshot,
    profile: &MachineProfileInput,
    live_seqs: &BTreeMap<String, u32>,
    obs: &ValidatedObservations,
    submitted_node: &GateNodeRecord,
    action: SubmitAction,
    node: &GateNodeRecord,
    gate_def: &MachineGateDef,
    terminal_status: NodeStatus,
    plan: &mut TransitionPlan,
    queue: &mut VecDeque<String>,
    is_post_task_root: fn(&RunGraphSnapshot, &GateNodeRecord) -> bool,
) -> Result<(), AcddError> {
    upsert_node_status_patch(&mut plan.node_patches, &node.node_id, terminal_status);
    if let Some(next) = find_next_activation_target(
        snapshot,
        &plan.node_patches,
        live_seqs,
        obs,
        node,
        gate_def,
        is_post_task_root,
    ) {
        if effective_node_status(snapshot, &plan.node_patches, &next.node_id)
            == Some(NodeStatus::Pending)
        {
            upsert_node_status_patch(&mut plan.node_patches, &next.node_id, NodeStatus::Ready);
            queue.push_back(next.node_id.clone());
        }
        return Ok(());
    }

    if let Some(ref parent_id) = node.parent_id {
        if let Some((parent_node, parent_gate)) =
            crate::machine::submit::resolve_parallel_parent(snapshot, profile, node)
        {
            let has_barrier_pending = crate::machine::submit::has_barrier_pending_siblings_pub(
                snapshot,
                &parent_node.node_id,
                Some(&node.node_id),
            );
            if !has_barrier_pending {
                let before_len = plan.node_patches.len();
                let mut watch_ids = Vec::new();
                crate::machine::submit::promote_parallel_window(
                    snapshot,
                    profile,
                    &parent_node.node_id,
                    parent_gate,
                    &node.node_id,
                    &mut watch_ids,
                    &mut plan.node_patches,
                );
                for patch in &plan.node_patches[before_len..] {
                    if patch.new_status == NodeStatus::Ready {
                        queue.push_back(patch.node_id.clone());
                    }
                }
            } else {
                let any_active_sibling = snapshot.nodes.iter().any(|n| {
                    n.parent_id.as_deref() == Some(parent_node.node_id.as_str())
                        && n.node_id != node.node_id
                        && matches!(
                            effective_node_status(snapshot, &plan.node_patches, &n.node_id),
                            Some(NodeStatus::Ready | NodeStatus::InProgress)
                        )
                });
                if !any_active_sibling {
                    if let Ok(submitted_gate) = crate::machine::graph::resolve_gate_def_in_snapshot(
                        snapshot,
                        profile,
                        submitted_node,
                    ) {
                        let claim_rev = crate::machine::graph::active_claim_for_node(
                            snapshot,
                            &submitted_node.node_id,
                        )
                        .map_or(submitted_node.claim_revision, |c| c.claim_revision);
                        let outcome = match action {
                            SubmitAction::Pass => crate::types::ClaimOutcome::Passed,
                            SubmitAction::Reject => crate::types::ClaimOutcome::Rejected,
                        };
                        let mut completed_trailing: Vec<&str> = plan
                            .node_patches
                            .iter()
                            .filter(|p| {
                                p.new_status == NodeStatus::Completed
                                    && p.node_id != submitted_node.node_id
                            })
                            .map(|p| p.node_id.as_str())
                            .collect();
                        if !completed_trailing.contains(&node.node_id.as_str())
                            && node.node_id != submitted_node.node_id
                        {
                            completed_trailing.push(node.node_id.as_str());
                        }
                        if let crate::machine::inputs::SubmitEvaluation::Apply(barrier_plan) =
                            crate::machine::submit::finalize_parallel_barrier_failure(
                                snapshot,
                                profile,
                                parent_node,
                                parent_gate,
                                submitted_node,
                                submitted_gate,
                                claim_rev,
                                outcome,
                                None,
                                obs,
                                profile.max_review_cycles,
                                &completed_trailing,
                            )?
                        {
                            for exp in barrier_plan.preconditions.expected_node_versions {
                                if !plan
                                    .preconditions
                                    .expected_node_versions
                                    .iter()
                                    .any(|e| e.node_id == exp.node_id)
                                {
                                    plan.preconditions.expected_node_versions.push(exp);
                                }
                            }
                            for bp in barrier_plan.node_patches {
                                if bp.new_status == NodeStatus::Ready {
                                    queue.push_back(bp.node_id.clone());
                                }
                                if let Some(existing) = plan
                                    .node_patches
                                    .iter_mut()
                                    .find(|p| p.node_id == bp.node_id)
                                {
                                    *existing = bp;
                                } else {
                                    plan.node_patches.push(bp);
                                }
                            }
                            plan.claim_patches = barrier_plan.claim_patches;
                            plan.new_artifacts.extend(barrier_plan.new_artifacts);
                            plan.new_run_status = barrier_plan.new_run_status;
                            plan.completed_at = barrier_plan.completed_at;
                            return Ok(());
                        }
                    }
                }
            }
        }
        if let Some(parent_node) = snapshot.nodes.iter().find(|n| n.node_id == *parent_id) {
            let all_children_done = snapshot
                .nodes
                .iter()
                .filter(|n| n.parent_id.as_deref() == Some(parent_id.as_str()))
                .all(|n| {
                    matches!(
                        effective_node_status(snapshot, &plan.node_patches, &n.node_id),
                        Some(NodeStatus::Completed | NodeStatus::Cancelled)
                    )
                });
            if all_children_done {
                if let Some(parent_def) = resolve_top_or_root_gate(profile, parent_node) {
                    cascade_next_activation(
                        snapshot,
                        profile,
                        live_seqs,
                        obs,
                        submitted_node,
                        action,
                        parent_node,
                        parent_def,
                        NodeStatus::Completed,
                        plan,
                        queue,
                        is_post_task_root,
                    )?;
                    return Ok(());
                }
            }
        }
    }

    let all_top_done = snapshot.nodes.iter().all(|n| {
        n.parent_id.is_some()
            || matches!(
                effective_node_status(snapshot, &plan.node_patches, &n.node_id),
                Some(NodeStatus::Completed | NodeStatus::Cancelled)
            )
    });
    if all_top_done && plan.new_run_status.is_none() {
        plan.new_run_status = Some(RunStatus::Completed);
        plan.completed_at = Some(obs.now_utc.clone());
    }
    Ok(())
}

/// Atomically materialize newly activated `swarm:` containers, evaluate `when:` on
/// newly activated root gates, and evaluate `swarm.supervisor` on Pass or Reject.
#[allow(clippy::too_many_arguments)]
pub(crate) fn apply_post_submit_swarm_transitions(
    snapshot: &RunGraphSnapshot,
    profile: &MachineProfileInput,
    obs: &ValidatedObservations,
    submitted_node: &GateNodeRecord,
    action: SubmitAction,
    plan: &mut TransitionPlan,
    swarm_ctx: &SwarmEvalContext<'_>,
    is_post_task_root: fn(&RunGraphSnapshot, &GateNodeRecord) -> bool,
) -> Result<PostSubmitSwarmAdditions, AcddError> {
    let mut additions = PostSubmitSwarmAdditions::default();
    let gate_outputs = collect_gate_outputs_with_plan(snapshot, &plan.new_artifacts, profile);
    let known_gates = collect_known_gate_ids(profile);

    let mut existing_task_refs: BTreeSet<String> = snapshot
        .nodes
        .iter()
        .filter_map(|n| n.task_ref.as_ref().map(|tr| tr.as_str().to_owned()))
        .collect();
    let mut live_seqs: BTreeMap<String, u32> = snapshot
        .nodes
        .iter()
        .map(|n| (n.node_id.clone(), n.seq_order))
        .collect();

    let mut queue: VecDeque<String> = plan
        .node_patches
        .iter()
        .filter(|p| p.new_status == NodeStatus::Ready)
        .map(|p| p.node_id.clone())
        .collect();
    let mut visited: BTreeSet<String> = BTreeSet::new();

    while let Some(ready_id) = queue.pop_front() {
        if !visited.insert(ready_id.clone()) {
            continue;
        }
        if effective_node_status(snapshot, &plan.node_patches, &ready_id) != Some(NodeStatus::Ready)
        {
            continue;
        }
        let Some(node) = snapshot.nodes.iter().find(|n| n.node_id == ready_id) else {
            continue;
        };
        let Some(gate_def) = resolve_top_or_root_gate(profile, node) else {
            continue;
        };

        if let Some(ref sw) = gate_def.swarm {
            let has_children = snapshot
                .nodes
                .iter()
                .any(|c| c.parent_id.as_deref() == Some(node.node_id.as_str()));
            if has_children {
                let deferred_skip = try_skip_node_via_when(
                    snapshot,
                    profile,
                    &live_seqs,
                    obs,
                    submitted_node,
                    action,
                    node,
                    gate_def,
                    swarm_ctx,
                    &known_gates,
                    &gate_outputs,
                    true,
                    plan,
                    &mut queue,
                    is_post_task_root,
                )?;
                if !deferred_skip {
                    let mut watch_ids = Vec::new();
                    crate::machine::submit::unlock_eligible_pending_tasks_for_patches(
                        snapshot,
                        profile,
                        obs,
                        &mut watch_ids,
                        &mut plan.node_patches,
                    );
                }
                continue;
            }
            let container_seq = live_seqs
                .get(&node.node_id)
                .copied()
                .unwrap_or(node.seq_order);
            let mut local_seq = container_seq + 1;
            let mat = materialize_swarm_container(
                &snapshot.run.run_id,
                &mut existing_task_refs,
                profile,
                node,
                true,
                gate_def,
                sw,
                swarm_ctx,
                &gate_outputs,
                &mut local_seq,
            )?;
            let added_count = mat.added_nodes.len() as u32;
            if added_count > 0 {
                for seq in live_seqs.values_mut() {
                    if *seq > container_seq {
                        *seq += added_count;
                    }
                }
                for added in &mat.added_nodes {
                    live_seqs.insert(added.node_id.clone(), added.seq_order);
                }
                additions.added_nodes.extend(mat.added_nodes);
                additions.added_dependencies.extend(mat.added_dependencies);
                additions.shard_inputs.extend(mat.shard_inputs);
                plan.new_subtasks.extend(mat.added_subtasks);
            }
            if mat.empty_container {
                cascade_next_activation(
                    snapshot,
                    profile,
                    &live_seqs,
                    obs,
                    submitted_node,
                    action,
                    node,
                    gate_def,
                    NodeStatus::Completed,
                    plan,
                    &mut queue,
                    is_post_task_root,
                )?;
            }
        } else if matches!(node.kind, NodeKind::RootGate | NodeKind::Container) {
            let skipped = try_skip_node_via_when(
                snapshot,
                profile,
                &live_seqs,
                obs,
                submitted_node,
                action,
                node,
                gate_def,
                swarm_ctx,
                &known_gates,
                &gate_outputs,
                node.kind == NodeKind::Container,
                plan,
                &mut queue,
                is_post_task_root,
            )?;
            if !skipped && node.kind == NodeKind::Container {
                let all_children_pending = snapshot
                    .nodes
                    .iter()
                    .filter(|c| c.parent_id.as_deref() == Some(node.node_id.as_str()))
                    .all(|c| {
                        effective_node_status(snapshot, &plan.node_patches, &c.node_id)
                            == Some(NodeStatus::Pending)
                    });
                if all_children_pending {
                    let limit = match gate_def.mode {
                        acdd_core::GateMode::Parallel => {
                            gate_def.max_concurrency.unwrap_or(usize::MAX).max(1)
                        }
                        acdd_core::GateMode::Linear => 1,
                    };
                    let mut children: Vec<&GateNodeRecord> = snapshot
                        .nodes
                        .iter()
                        .filter(|c| c.parent_id.as_deref() == Some(node.node_id.as_str()))
                        .collect();
                    children.sort_by_key(|c| c.seq_order);
                    let before_len = plan.node_patches.len();
                    let mut watch_ids = Vec::new();
                    for child in children.into_iter().take(limit) {
                        crate::machine::submit::activate_node_and_parallel_children(
                            snapshot,
                            profile,
                            child,
                            &mut watch_ids,
                            &mut plan.node_patches,
                        );
                    }
                    for patch in &plan.node_patches[before_len..] {
                        if patch.new_status == NodeStatus::Ready {
                            queue.push_back(patch.node_id.clone());
                        }
                    }
                }
            }
        }
    }

    for n in &snapshot.nodes {
        if let Some(&new_seq) = live_seqs.get(&n.node_id) {
            if new_seq != n.seq_order {
                additions
                    .seq_order_updates
                    .push((n.node_id.clone(), new_seq));
            }
        }
    }

    // Evaluate lazy `swarm.supervisor` on Pass, Reject, Escalation, and Settlement.
    let container_node = match submitted_node.kind {
        NodeKind::TaskGate => submitted_node
            .parent_id
            .as_deref()
            .and_then(|tid| snapshot.nodes.iter().find(|n| n.node_id == tid))
            .and_then(|task| task.parent_id.as_deref())
            .and_then(|cid| snapshot.nodes.iter().find(|n| n.node_id == cid)),
        NodeKind::Task => submitted_node
            .parent_id
            .as_deref()
            .and_then(|cid| snapshot.nodes.iter().find(|n| n.node_id == cid)),
        _ => None,
    };
    if let Some(container) = container_node {
        if let Some(container_def) = resolve_top_or_root_gate(profile, container) {
            if let Some(sup) = container_def
                .swarm
                .as_ref()
                .and_then(|sw| sw.supervisor.as_ref())
            {
                let prior = swarm_ctx
                    .supervisor_interventions
                    .and_then(|m| m.get(&container.node_id))
                    .copied()
                    .unwrap_or(0);
                let settled_override = matches!(
                    effective_node_status(snapshot, &plan.node_patches, &container.node_id),
                    Some(NodeStatus::Completed | NodeStatus::Cancelled)
                );
                let rejected_id =
                    (action == SubmitAction::Reject).then_some(submitted_node.node_id.as_str());
                if let SwarmSupervisorStatus::Wake {
                    agent,
                    reason,
                    interventions,
                } = evaluate_swarm_supervisor(
                    snapshot,
                    &plan.node_patches,
                    &container.node_id,
                    sup,
                    prior,
                    rejected_id,
                    settled_override,
                ) {
                    plan.new_blackboard.push(BlackboardRecord {
                        id: None,
                        run_id: snapshot.run.run_id.clone(),
                        node_id: Some(container.node_id.clone()),
                        recipient_node_id: None,
                        subtask_ref: None,
                        gate: Some(container.gate_id.clone()),
                        author: "swarm-supervisor".to_owned(),
                        topic: BlackboardTopic::Findings,
                        status: BlackboardStatus::Open,
                        payload: format!(
                            "swarm.supervisor waking @agent:{agent}: reason={reason}, intervention={interventions}"
                        ),
                        created_at: obs.now_utc.clone(),
                        mentions: coordinator_mentions(&agent, Some(&container.node_id)),
                        thread_id: Some(container.node_id.clone()),
                        seq: 0,
                    });
                    additions
                        .supervisor_interventions
                        .push((container.node_id.clone(), interventions));
                }
            }
        }
    }

    // Append CAS `expected_node_versions` for any newly patched existing nodes without
    // clobbering `expected_claim_revision` or `expected_worker_id` set by `evaluate_submit`.
    let mut covered: BTreeSet<String> = plan
        .preconditions
        .expected_node_versions
        .iter()
        .map(|e| e.node_id.clone())
        .collect();
    for patch in &plan.node_patches {
        if covered.insert(patch.node_id.clone()) {
            if let Some(n) = snapshot.nodes.iter().find(|n| n.node_id == patch.node_id) {
                plan.preconditions
                    .expected_node_versions
                    .push(NodeVersionExpectation {
                        node_id: n.node_id.clone(),
                        expected_version: n.node_version,
                    });
            }
        }
    }

    Ok(additions)
}
