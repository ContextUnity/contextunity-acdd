//! Post-submit `swarm:` transitions: container materialization, `seq_order` slot
//! insertion, `when:` activation/skipping, and lazy `swarm.supervisor` evaluation.

use super::parallel::{
    activate_node_and_parallel_children, activate_pass_chain, close_shard_root,
    finalize_parallel_barrier_failure, has_barrier_pending_siblings, promote_parallel_window,
    resolve_parallel_parent, unblock_newly_ready_tasks, PassChainOutcome,
};
use crate::machine::inputs::{MachineGateDef, MachineProfileInput, SubmitEvaluation};
use crate::machine::swarm::{
    collect_known_gate_ids, coordinator_mentions, materialize_swarm_container, SwarmEvalContext,
};
use crate::machine::tree::{
    active_claim_for_node, cancel_pending_recovery_siblings_if_terminal, collect_descendant_nodes,
    effective_node_status, enclosing_swarm_containers, find_shard_root, is_pre_task_root_node,
    is_swarm_container_node, is_terminal_eff, resolve_gate_def_in_snapshot,
};
use crate::types::{
    BlackboardRecord, BlackboardStatus, BlackboardTopic, GateNodeRecord, IsolationMode, NodeKind,
    NodeStatus, NodeStatusPatch, NodeVersionExpectation, RunGraphSnapshot, RunStatus, SubmitAction,
    TaskDependencyRecord, TransitionPlan, ValidatedObservations,
};
use crate::workflow::when::{WhenEvalContext, WhenExpr};
use acdd_core::errors::AcddError;
use acdd_core::ids::TreeOid;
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

fn all_children_terminal(
    snapshot: &RunGraphSnapshot,
    patches: &[NodeStatusPatch],
    parent_id: &str,
) -> bool {
    snapshot
        .nodes
        .iter()
        .filter(|n| n.parent_id.as_deref() == Some(parent_id))
        .all(|n| is_terminal_eff(snapshot, patches, &n.node_id))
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

    let descendants = collect_descendant_nodes(snapshot, container_node_id);
    let child_matches =
        |pred: &dyn Fn(&GateNodeRecord) -> bool| descendants.iter().copied().any(pred);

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

struct CascadeCtx<'a, 'b> {
    snapshot: &'a RunGraphSnapshot,
    profile: &'a MachineProfileInput,
    live_seqs: &'b mut BTreeMap<String, u32>,
    obs: &'a ValidatedObservations,
    submitted_node: &'a GateNodeRecord,
    action: SubmitAction,
    swarm_ctx: &'b SwarmEvalContext<'b>,
    known_gates: &'b BTreeSet<String>,
    gate_outputs: &'b BTreeMap<String, Value>,
    plan: &'b mut TransitionPlan,
    queue: &'b mut VecDeque<String>,
    is_post_task_root: fn(&RunGraphSnapshot, &GateNodeRecord) -> bool,
}

fn enqueue_ready_from(ctx: &mut CascadeCtx<'_, '_>, start: usize) {
    for patch in &ctx.plan.node_patches[start..] {
        if patch.new_status == NodeStatus::Ready {
            ctx.queue.push_back(patch.node_id.clone());
        }
    }
}

fn unblock_and_enqueue(ctx: &mut CascadeCtx<'_, '_>) {
    let before = ctx.plan.node_patches.len();
    let mut watch_ids = Vec::new();
    unblock_newly_ready_tasks(
        ctx.snapshot,
        ctx.profile,
        None,
        ctx.obs,
        &mut watch_ids,
        &mut ctx.plan.node_patches,
    );
    enqueue_ready_from(ctx, before);
}

fn enqueue_ready_watches(ctx: &mut CascadeCtx<'_, '_>, watch_ids: &[&str]) {
    for &wid in watch_ids {
        if effective_node_status(ctx.snapshot, &ctx.plan.node_patches, wid)
            == Some(NodeStatus::Ready)
            && !ctx.queue.iter().any(|q| q == wid)
        {
            ctx.queue.push_back(wid.to_owned());
        }
    }
}

fn find_next_root_activation_target<'a>(
    ctx: &CascadeCtx<'a, '_>,
    current_node: &GateNodeRecord,
) -> Option<&'a GateNodeRecord> {
    if current_node.parent_id.is_some() {
        return None;
    }
    let (snapshot, patches) = (ctx.snapshot, &ctx.plan.node_patches);

    let seq_of = |n: &GateNodeRecord| {
        ctx.live_seqs
            .get(&n.node_id)
            .copied()
            .unwrap_or(n.seq_order)
    };
    let cur_seq = seq_of(current_node);

    let pre = is_pre_task_root_node(snapshot, current_node);
    if pre || is_swarm_container_node(snapshot, current_node) {
        let other_pre_incomplete = pre
            && snapshot.nodes.iter().any(|n| {
                is_pre_task_root_node(snapshot, n)
                    && n.node_id != current_node.node_id
                    && !is_terminal_eff(snapshot, patches, &n.node_id)
            });
        if other_pre_incomplete {
            return None;
        }
        if let Some(next_swarm) = snapshot
            .nodes
            .iter()
            .filter(|n| {
                n.parent_id.is_none()
                    && is_swarm_container_node(snapshot, n)
                    && (pre || seq_of(n) > cur_seq)
                    && effective_node_status(snapshot, patches, &n.node_id)
                        == Some(NodeStatus::Pending)
            })
            .min_by_key(|n| seq_of(n))
        {
            return Some(next_swarm);
        }
    }

    let others_tasks_done = snapshot.nodes.iter().all(|n| {
        (!n.is_shard_root() && !is_swarm_container_node(snapshot, n))
            || n.node_id == current_node.node_id
            || is_terminal_eff(snapshot, patches, &n.node_id)
    });
    if others_tasks_done
        && (snapshot.run.isolation != IsolationMode::Worktree
            || ctx.obs.unintegrated_tasks.is_empty())
    {
        return snapshot
            .nodes
            .iter()
            .filter(|n| {
                (ctx.is_post_task_root)(snapshot, n)
                    && effective_node_status(snapshot, patches, &n.node_id)
                        == Some(NodeStatus::Pending)
            })
            .min_by_key(|n| seq_of(n));
    }
    None
}

/// Evaluate `gate_def.when` for `node`; if false, optionally mark all descendants `Completed`
/// and cascade activation to the next sibling. Returns `Ok(true)` when skipped.
fn try_skip_node_via_when(
    ctx: &mut CascadeCtx<'_, '_>,
    node: &GateNodeRecord,
    gate_def: &MachineGateDef,
    complete_descendants: bool,
) -> Result<bool, AcddError> {
    let Some(ref raw_when) = gate_def.when else {
        return Ok(false);
    };
    let expr = WhenExpr::parse(raw_when)?;
    expr.validate_with_gates(&ctx.profile.tags, ctx.known_gates, "when")?;
    if ctx.swarm_ctx.node_inputs.is_none() && node.task_ref.is_some() && expr.references_item() {
        return Ok(false);
    }
    let item_val = ctx.swarm_ctx.node_inputs.and_then(|inputs| {
        inputs
            .get(&node.node_id)
            .or_else(|| find_shard_root(ctx.snapshot, node).and_then(|sr| inputs.get(&sr.node_id)))
            .and_then(|v| v.get("item"))
    });
    let wctx = WhenEvalContext {
        tags: &node.tags,
        spec: ctx.swarm_ctx.spec_json,
        input: ctx.swarm_ctx.run_inputs,
        item: item_val,
        event: ctx.swarm_ctx.run_event,
        diff: ctx.swarm_ctx.diff_json,
        gates: Some(ctx.gate_outputs),
    };
    if expr.eval_with(&wctx) {
        return Ok(false);
    }
    if complete_descendants {
        for child in collect_descendant_nodes(ctx.snapshot, &node.node_id) {
            if !is_terminal_eff(ctx.snapshot, &ctx.plan.node_patches, &child.node_id) {
                upsert_node_status_patch(
                    &mut ctx.plan.node_patches,
                    &child.node_id,
                    NodeStatus::Completed,
                );
            }
        }
    }
    cascade_next_activation(ctx, node, gate_def, NodeStatus::Completed)?;
    Ok(true)
}

fn cascade_next_activation(
    ctx: &mut CascadeCtx<'_, '_>,
    node: &GateNodeRecord,
    gate_def: &MachineGateDef,
    terminal_status: NodeStatus,
) -> Result<(), AcddError> {
    let (snapshot, profile) = (ctx.snapshot, ctx.profile);
    upsert_node_status_patch(&mut ctx.plan.node_patches, &node.node_id, terminal_status);
    let mut end_node = node;
    let mut skip_root_fallback = false;
    if gate_def.pass.is_some()
        || node.parent_id.is_some()
        || is_pre_task_root_node(snapshot, node)
        || (ctx.is_post_task_root)(snapshot, node)
    {
        let mut watch_ids = Vec::new();
        match activate_pass_chain(
            snapshot,
            profile,
            node,
            gate_def.pass.as_deref(),
            &mut watch_ids,
            &mut ctx.plan.node_patches,
        )? {
            PassChainOutcome::Activated => {
                enqueue_ready_watches(ctx, &watch_ids);
                return Ok(());
            }
            PassChainOutcome::Exhausted(Some(terminal)) => {
                end_node = terminal;
            }
            PassChainOutcome::Exhausted(None) => {
                if gate_def.pass.is_some() {
                    skip_root_fallback = true;
                }
            }
        }
    }
    if !skip_root_fallback {
        if let Some(next) = find_next_root_activation_target(ctx, end_node) {
            if effective_node_status(snapshot, &ctx.plan.node_patches, &next.node_id)
                == Some(NodeStatus::Pending)
            {
                upsert_node_status_patch(
                    &mut ctx.plan.node_patches,
                    &next.node_id,
                    NodeStatus::Ready,
                );
                ctx.queue.push_back(next.node_id.clone());
            }
            return Ok(());
        }
    }

    if let Some(ref parent_id) = node.parent_id {
        if let Some((parent_node, parent_gate)) = resolve_parallel_parent(snapshot, profile, node) {
            if !has_barrier_pending_siblings(snapshot, &parent_node.node_id, Some(&node.node_id)) {
                let before_len = ctx.plan.node_patches.len();
                let mut watch_ids = Vec::new();
                promote_parallel_window(
                    snapshot,
                    profile,
                    &parent_node.node_id,
                    parent_gate,
                    &node.node_id,
                    &mut watch_ids,
                    &mut ctx.plan.node_patches,
                );
                enqueue_ready_from(ctx, before_len);
            } else {
                let any_active_sibling = snapshot.nodes.iter().any(|n| {
                    n.parent_id.as_deref() == Some(parent_node.node_id.as_str())
                        && n.node_id != node.node_id
                        && matches!(
                            effective_node_status(snapshot, &ctx.plan.node_patches, &n.node_id),
                            Some(NodeStatus::Ready | NodeStatus::InProgress)
                        )
                });
                if !any_active_sibling {
                    if let Ok(submitted_gate) =
                        resolve_gate_def_in_snapshot(snapshot, profile, ctx.submitted_node)
                    {
                        let claim_rev =
                            active_claim_for_node(snapshot, &ctx.submitted_node.node_id)
                                .map_or(ctx.submitted_node.claim_revision, |c| c.claim_revision);
                        let outcome = match ctx.action {
                            SubmitAction::Pass => crate::types::ClaimOutcome::Passed,
                            SubmitAction::Reject => crate::types::ClaimOutcome::Rejected,
                        };
                        let mut completed_trailing: Vec<&str> = ctx
                            .plan
                            .node_patches
                            .iter()
                            .filter(|p| {
                                p.new_status == NodeStatus::Completed
                                    && p.node_id != ctx.submitted_node.node_id
                            })
                            .map(|p| p.node_id.as_str())
                            .collect();
                        if !completed_trailing.contains(&node.node_id.as_str())
                            && node.node_id != ctx.submitted_node.node_id
                        {
                            completed_trailing.push(node.node_id.as_str());
                        }
                        if let SubmitEvaluation::Apply(barrier_plan) =
                            finalize_parallel_barrier_failure(
                                snapshot,
                                profile,
                                parent_node,
                                parent_gate,
                                ctx.submitted_node,
                                submitted_gate,
                                claim_rev,
                                outcome,
                                None,
                                ctx.obs,
                                profile.max_review_cycles,
                                &completed_trailing,
                            )?
                        {
                            for exp in barrier_plan.preconditions.expected_node_versions {
                                if !ctx
                                    .plan
                                    .preconditions
                                    .expected_node_versions
                                    .iter()
                                    .any(|e| e.node_id == exp.node_id)
                                {
                                    ctx.plan.preconditions.expected_node_versions.push(exp);
                                }
                            }
                            for bp in barrier_plan.node_patches {
                                if bp.new_status == NodeStatus::Ready {
                                    ctx.queue.push_back(bp.node_id.clone());
                                }
                                if let Some(existing) = ctx
                                    .plan
                                    .node_patches
                                    .iter_mut()
                                    .find(|p| p.node_id == bp.node_id)
                                {
                                    *existing = bp;
                                } else {
                                    ctx.plan.node_patches.push(bp);
                                }
                            }
                            ctx.plan.claim_patches = barrier_plan.claim_patches;
                            ctx.plan.new_artifacts.extend(barrier_plan.new_artifacts);
                            ctx.plan.new_run_status = barrier_plan.new_run_status;
                            ctx.plan.completed_at = barrier_plan.completed_at;
                            return Ok(());
                        }
                    }
                }
            }
        }
        if let Some(parent_node) = snapshot.nodes.iter().find(|n| n.node_id == *parent_id) {
            let mut recovery_watches = Vec::new();
            let _ = cancel_pending_recovery_siblings_if_terminal(
                snapshot,
                profile,
                parent_node,
                &node.node_id,
                &mut recovery_watches,
                &mut ctx.plan.node_patches,
            );
            if all_children_terminal(snapshot, &ctx.plan.node_patches, parent_id) {
                if parent_node.is_shard_root() {
                    let mut watch_ids = Vec::new();
                    let zero_tree = TreeOid::new("0".repeat(40))?;
                    let current_tree = ctx.obs.current_tree.as_ref().unwrap_or(&zero_tree);
                    close_shard_root(
                        snapshot,
                        profile,
                        ctx.obs,
                        node,
                        parent_node,
                        current_tree,
                        None,
                        &mut watch_ids,
                        ctx.plan,
                    )?;
                    enqueue_ready_watches(ctx, &watch_ids);
                    if let Some(swarm_node) = parent_node
                        .parent_id
                        .as_deref()
                        .and_then(|cid| snapshot.nodes.iter().find(|n| n.node_id == cid))
                    {
                        if all_children_terminal(
                            snapshot,
                            &ctx.plan.node_patches,
                            &swarm_node.node_id,
                        ) {
                            if let Ok(swarm_def) =
                                resolve_gate_def_in_snapshot(snapshot, profile, swarm_node)
                            {
                                cascade_next_activation(
                                    ctx,
                                    swarm_node,
                                    swarm_def,
                                    NodeStatus::Completed,
                                )?;
                                return Ok(());
                            }
                        }
                    }
                    return Ok(());
                } else if let Ok(parent_def) =
                    resolve_gate_def_in_snapshot(snapshot, profile, parent_node)
                {
                    cascade_next_activation(ctx, parent_node, parent_def, NodeStatus::Completed)?;
                    return Ok(());
                }
            }
        }
    }

    let all_top_done = snapshot.nodes.iter().all(|n| {
        n.parent_id.is_some() || is_terminal_eff(snapshot, &ctx.plan.node_patches, &n.node_id)
    });
    if all_top_done && ctx.plan.new_run_status.is_none() {
        ctx.plan.new_run_status = Some(RunStatus::Completed);
        ctx.plan.completed_at = Some(ctx.obs.now_utc.clone());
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
    let gate_outputs = crate::machine::swarm::collect_gate_outputs_with_plan(
        snapshot,
        &plan.new_artifacts,
        profile,
    );
    let known_gates = collect_known_gate_ids(profile);

    let mut existing_task_refs: BTreeSet<String> = snapshot
        .nodes
        .iter()
        .filter_map(|n| n.task_ref.as_ref().map(|tr| tr.as_str().to_owned()))
        .collect();
    let live_seqs: BTreeMap<String, u32> = snapshot
        .nodes
        .iter()
        .map(|n| (n.node_id.clone(), n.seq_order))
        .collect();

    let queue: VecDeque<String> = plan
        .node_patches
        .iter()
        .filter(|p| p.new_status == NodeStatus::Ready)
        .map(|p| p.node_id.clone())
        .collect();
    let mut visited: BTreeSet<String> = BTreeSet::new();
    let mut live_seqs_owned = live_seqs;
    let mut queue_owned = queue;
    let mut ctx = CascadeCtx {
        snapshot,
        profile,
        live_seqs: &mut live_seqs_owned,
        obs,
        submitted_node,
        action,
        swarm_ctx,
        known_gates: &known_gates,
        gate_outputs: &gate_outputs,
        plan,
        queue: &mut queue_owned,
        is_post_task_root,
    };

    while let Some(ready_id) = ctx.queue.pop_front() {
        if !visited.insert(ready_id.clone())
            || effective_node_status(snapshot, &ctx.plan.node_patches, &ready_id)
                != Some(NodeStatus::Ready)
        {
            continue;
        }
        let Some(node) = snapshot.nodes.iter().find(|n| n.node_id == ready_id) else {
            continue;
        };
        let Ok(gate_def) = resolve_gate_def_in_snapshot(snapshot, profile, node) else {
            continue;
        };

        if let Some(sw) = gate_def
            .swarm
            .as_ref()
            .filter(|_| node.kind == NodeKind::Container)
        {
            if snapshot
                .nodes
                .iter()
                .any(|c| c.parent_id.as_deref() == Some(node.node_id.as_str()))
            {
                if !try_skip_node_via_when(&mut ctx, node, gate_def, true)? {
                    unblock_and_enqueue(&mut ctx);
                    if all_children_terminal(snapshot, &ctx.plan.node_patches, &node.node_id) {
                        cascade_next_activation(&mut ctx, node, gate_def, NodeStatus::Completed)?;
                    }
                }
                continue;
            }
            let container_seq = ctx
                .live_seqs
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
                for seq in ctx.live_seqs.values_mut() {
                    if *seq > container_seq {
                        *seq += added_count;
                    }
                }
                for added in &mat.added_nodes {
                    ctx.live_seqs.insert(added.node_id.clone(), added.seq_order);
                }
                additions.added_nodes.extend(mat.added_nodes);
                additions.added_dependencies.extend(mat.added_dependencies);
                additions.shard_inputs.extend(mat.shard_inputs);
                ctx.plan.new_subtasks.extend(mat.added_subtasks);
            }
            if mat.empty_container {
                cascade_next_activation(&mut ctx, node, gate_def, NodeStatus::Completed)?;
            }
        } else if !node.is_shard_root()
            && !try_skip_node_via_when(&mut ctx, node, gate_def, node.kind == NodeKind::Container)?
            && node.kind == NodeKind::Container
        {
            let has_active_child = snapshot
                .nodes
                .iter()
                .filter(|c| c.parent_id.as_deref() == Some(node.node_id.as_str()))
                .any(|c| {
                    c.claim_revision > 0
                        || matches!(
                            effective_node_status(snapshot, &ctx.plan.node_patches, &c.node_id),
                            Some(
                                NodeStatus::Ready
                                    | NodeStatus::InProgress
                                    | NodeStatus::Stale
                                    | NodeStatus::Escalated
                            )
                        )
                });
            if !has_active_child {
                let before = ctx.plan.node_patches.len();
                let mut watch_ids = Vec::new();
                let kept_open = activate_node_and_parallel_children(
                    snapshot,
                    profile,
                    node,
                    &mut watch_ids,
                    &mut ctx.plan.node_patches,
                );
                enqueue_ready_from(&mut ctx, before);
                if !kept_open
                    && all_children_terminal(snapshot, &ctx.plan.node_patches, &node.node_id)
                {
                    cascade_next_activation(&mut ctx, node, gate_def, NodeStatus::Completed)?;
                }
            }
        }
    }

    for n in &snapshot.nodes {
        if let Some(&new_seq) = live_seqs_owned.get(&n.node_id) {
            if new_seq != n.seq_order {
                additions
                    .seq_order_updates
                    .push((n.node_id.clone(), new_seq));
            }
        }
    }

    for container in enclosing_swarm_containers(snapshot, submitted_node) {
        let Ok(cdef) = resolve_gate_def_in_snapshot(snapshot, profile, container) else {
            continue;
        };
        let Some(sup) = cdef.swarm.as_ref().and_then(|sw| sw.supervisor.as_ref()) else {
            continue;
        };
        let prior = swarm_ctx
            .supervisor_interventions
            .and_then(|m| m.get(&container.node_id))
            .copied()
            .unwrap_or(0);
        let settled = is_terminal_eff(snapshot, &plan.node_patches, &container.node_id);
        let rej_id = (action == SubmitAction::Reject).then_some(submitted_node.node_id.as_str());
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
            rej_id,
            settled,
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
