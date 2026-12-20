//! Post-submit `swarm:` transitions: container materialization, `seq_order` slot
//! insertion, `when:` activation/skipping, and lazy `swarm.supervisor` evaluation.

use super::eval_ctx::{Attempt, EvalCtx, TransitionSink};
use super::parallel::{
    activate_node_and_parallel_children, activate_pass_chain, close_shard_root,
    finalize_parallel_barrier_failure, has_barrier_pending_siblings, promote_parallel_window,
    resolve_parallel_parent, unblock_newly_ready_tasks, PassChainOutcome,
};
use crate::machine::graph::is_post_task_root_node;
use crate::machine::inputs::{MachineGateDef, SubmitEvaluation};
use crate::machine::swarm::{
    collect_known_gate_ids, coordinator_mentions, materialize_swarm_container, SwarmEnv,
};
use crate::machine::tree::gate_def::resolve_gate_def_in_snapshot;
use crate::machine::tree::linear::cancel_pending_recovery_siblings_if_terminal;
use crate::machine::tree::nav::{
    active_claim_for_node, ancestors, collect_descendant_nodes, find_node,
};
use crate::machine::tree::patch::{effective_node_status, is_terminal_eff};
use crate::machine::tree::region::{is_pre_task_root_node, is_swarm_container_node};
use crate::types::{
    BlackboardRecord, BlackboardStatus, BlackboardTopic, GateNodeRecord, IsolationMode, NodeKind,
    NodeStatus, NodeStatusPatch, RunGraphSnapshot, SubmitAction, TaskDependencyRecord,
    TransitionPlan,
};
use acdd_core::contracts::ids::TreeOid;
use acdd_core::contracts::swarm::SwarmSupervisorDef;
use acdd_core::errors::{AcddError, ErrorCode};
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

impl PostSubmitSwarmAdditions {
    /// Moves the nodes, edges, and shard inputs out of `mat`, leaving its subtasks in place.
    fn absorb(&mut self, mat: &mut crate::machine::swarm::SwarmMaterialization) {
        self.added_nodes.append(&mut mat.added_nodes);
        self.added_dependencies.append(&mut mat.added_dependencies);
        self.shard_inputs.append(&mut mat.shard_inputs);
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
        .filter(|n| n.parent_id.as_ref().map(|p| p.as_str()) == Some(parent_id))
        .all(|n| is_terminal_eff(snapshot, patches, n.node_id.as_str()))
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
        .filter(|n| n.parent_id.as_ref().map(|p| p.as_str()) == Some(container_node_id))
        .collect();
    let eff_status = |n: &GateNodeRecord| {
        effective_node_status(snapshot, patches, n.node_id.as_str()).unwrap_or(n.status)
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
    eval: EvalCtx<'a>,
    env: &'b SwarmEnv<'b>,
    live_seqs: &'b mut BTreeMap<String, u32>,
    submitted_node: &'a GateNodeRecord,
    action: SubmitAction,
    plan: &'b mut TransitionPlan,
    queue: &'b mut VecDeque<String>,
}

fn enqueue_ready_from(ctx: &mut CascadeCtx<'_, '_>, start: usize) {
    for patch in &ctx.plan.node_patches[start..] {
        if patch.new_status == NodeStatus::Ready {
            ctx.queue.push_back(patch.node_id.as_str().to_owned());
        }
    }
}

fn unblock_and_enqueue(ctx: &mut CascadeCtx<'_, '_>) -> Result<(), AcddError> {
    let before = ctx.plan.node_patches.len();
    let mut watch_ids = Vec::new();
    unblock_newly_ready_tasks(
        ctx.eval.snapshot,
        ctx.eval.profile,
        None,
        ctx.eval.obs,
        &mut watch_ids,
        ctx.plan,
    )?;
    enqueue_ready_from(ctx, before);
    Ok(())
}

fn enqueue_ready_watches(ctx: &mut CascadeCtx<'_, '_>, watch_ids: &[&str]) {
    for &wid in watch_ids {
        if effective_node_status(ctx.eval.snapshot, &ctx.plan.node_patches, wid)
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
    let (snapshot, patches) = (ctx.eval.snapshot, &ctx.plan.node_patches);

    let seq_of = |n: &GateNodeRecord| {
        ctx.live_seqs
            .get(n.node_id.as_str())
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
                    && !is_terminal_eff(snapshot, patches, n.node_id.as_str())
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
                    && effective_node_status(snapshot, patches, n.node_id.as_str())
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
            || is_terminal_eff(snapshot, patches, n.node_id.as_str())
    });
    if others_tasks_done
        && (snapshot.run.isolation != IsolationMode::Worktree
            || ctx.eval.obs.unintegrated_tasks.is_empty())
    {
        return snapshot
            .nodes
            .iter()
            .filter(|n| {
                is_post_task_root_node(snapshot, n)
                    && effective_node_status(snapshot, patches, n.node_id.as_str())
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
    if crate::machine::swarm::eval_node_when(
        ctx.eval.snapshot,
        ctx.eval.profile,
        node,
        gate_def,
        ctx.env.ctx,
        Some(ctx.env.known_gates),
        Some(ctx.env.gate_outputs),
    )? {
        return Ok(false);
    }
    if complete_descendants {
        for child in collect_descendant_nodes(ctx.eval.snapshot, node.node_id.as_str()) {
            if !is_terminal_eff(
                ctx.eval.snapshot,
                &ctx.plan.node_patches,
                child.node_id.as_str(),
            ) {
                ctx.plan
                    .set_node_status(child.node_id.as_str(), NodeStatus::Completed);
            }
        }
    }
    cascade_next_activation(ctx, node, gate_def, NodeStatus::Completed)?;
    Ok(true)
}

fn try_cascade_pass_or_root(
    ctx: &mut CascadeCtx<'_, '_>,
    node: &GateNodeRecord,
    gate_def: &MachineGateDef,
) -> Result<bool, AcddError> {
    let (snapshot, profile) = (ctx.eval.snapshot, ctx.eval.profile);
    let mut end_node = node;
    let mut skip_root_fallback = false;
    if gate_def.pass.is_some()
        || node.parent_id.is_some()
        || is_pre_task_root_node(snapshot, node)
        || is_post_task_root_node(snapshot, node)
    {
        let mut watch_ids = Vec::new();
        match activate_pass_chain(
            snapshot,
            profile,
            node,
            gate_def.pass.as_deref(),
            &mut watch_ids,
            ctx.plan,
        )? {
            PassChainOutcome::Activated => {
                enqueue_ready_watches(ctx, &watch_ids);
                return Ok(true);
            }
            PassChainOutcome::Exhausted(Some(terminal)) => end_node = terminal,
            PassChainOutcome::Exhausted(None) if gate_def.pass.is_some() => {
                skip_root_fallback = true;
            }
            PassChainOutcome::Exhausted(None) => {}
        }
    }
    if skip_root_fallback {
        return Ok(false);
    }
    let Some(next) = find_next_root_activation_target(ctx, end_node) else {
        return Ok(false);
    };
    if effective_node_status(snapshot, &ctx.plan.node_patches, next.node_id.as_str())
        == Some(NodeStatus::Pending)
    {
        ctx.plan
            .set_node_status(next.node_id.as_str(), NodeStatus::Ready);
        ctx.queue.push_back(next.node_id.as_str().to_owned());
    }
    Ok(true)
}

fn cascade_parent_container(
    ctx: &mut CascadeCtx<'_, '_>,
    node: &GateNodeRecord,
    parent_id: &str,
) -> Result<bool, AcddError> {
    let (snapshot, profile) = (ctx.eval.snapshot, ctx.eval.profile);
    if let Some((parent_node, parent_gate)) = resolve_parallel_parent(snapshot, profile, node)? {
        if !has_barrier_pending_siblings(
            snapshot,
            parent_node.node_id.as_str(),
            Some(node.node_id.as_str()),
        ) {
            let before_len = ctx.plan.node_patches.len();
            let mut watch_ids = Vec::new();
            promote_parallel_window(
                snapshot,
                profile,
                parent_node.node_id.as_str(),
                parent_gate,
                node.node_id.as_str(),
                &mut watch_ids,
                ctx.plan,
            )?;
            enqueue_ready_from(ctx, before_len);
        } else if fail_cascaded_parallel_barrier(ctx, node, parent_node, parent_gate)? {
            return Ok(true);
        }
    }
    let Some(parent_node) = snapshot
        .nodes
        .iter()
        .find(|n| n.node_id.as_str() == parent_id)
    else {
        return Ok(false);
    };
    let mut recovery_watches = Vec::new();
    cancel_pending_recovery_siblings_if_terminal(
        snapshot,
        profile,
        parent_node,
        node.node_id.as_str(),
        &mut recovery_watches,
        ctx.plan,
    )?;
    if !all_children_terminal(snapshot, &ctx.plan.node_patches, parent_id) {
        return Ok(false);
    }
    if parent_node.is_shard_root() {
        close_cascaded_shard_root(ctx, node, parent_node)?;
        return Ok(true);
    }
    // allow-discard: non-gate parent stops cascade
    if let Ok(parent_def) = resolve_gate_def_in_snapshot(snapshot, profile, parent_node) {
        cascade_next_activation(ctx, parent_node, parent_def, NodeStatus::Completed)?;
        return Ok(true);
    }
    Ok(false)
}

fn cascade_next_activation(
    ctx: &mut CascadeCtx<'_, '_>,
    node: &GateNodeRecord,
    gate_def: &MachineGateDef,
    terminal_status: NodeStatus,
) -> Result<(), AcddError> {
    ctx.plan
        .set_node_status(node.node_id.as_str(), terminal_status);
    if try_cascade_pass_or_root(ctx, node, gate_def)? {
        return Ok(());
    }
    if let Some(ref parent_id) = node.parent_id {
        if cascade_parent_container(ctx, node, parent_id.as_str())? {
            return Ok(());
        }
    }

    let snapshot = ctx.eval.snapshot;
    let all_top_done = snapshot.nodes.iter().all(|n| {
        n.parent_id.is_some()
            || is_terminal_eff(snapshot, &ctx.plan.node_patches, n.node_id.as_str())
    });
    if all_top_done && ctx.plan.new_run_status.is_none() {
        ctx.plan.complete_run(&ctx.eval.obs.now_utc);
    }
    Ok(())
}

fn fail_cascaded_parallel_barrier(
    ctx: &mut CascadeCtx<'_, '_>,
    node: &GateNodeRecord,
    parent_node: &GateNodeRecord,
    parent_gate: &MachineGateDef,
) -> Result<bool, AcddError> {
    let (snapshot, profile) = (ctx.eval.snapshot, ctx.eval.profile);
    let any_active_sibling = snapshot.nodes.iter().any(|n| {
        n.parent_id.as_ref().map(|p| p.as_str()) == Some(parent_node.node_id.as_str())
            && n.node_id != node.node_id
            && matches!(
                effective_node_status(snapshot, &ctx.plan.node_patches, n.node_id.as_str()),
                Some(NodeStatus::Ready | NodeStatus::InProgress)
            )
    });
    if any_active_sibling {
        return Ok(false);
    }
    let submitted_gate = resolve_gate_def_in_snapshot(snapshot, profile, ctx.submitted_node)?;
    let claim_rev = active_claim_for_node(snapshot, ctx.submitted_node.node_id.as_str())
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
            p.new_status == NodeStatus::Completed && p.node_id != ctx.submitted_node.node_id
        })
        .map(|p| p.node_id.as_str())
        .collect();
    if !completed_trailing.contains(&node.node_id.as_str())
        && node.node_id != ctx.submitted_node.node_id
    {
        completed_trailing.push(node.node_id.as_str());
    }
    let SubmitEvaluation::Apply(barrier_plan) = finalize_parallel_barrier_failure(
        ctx.eval,
        (parent_node, parent_gate),
        Attempt {
            node: ctx.submitted_node,
            gate: submitted_gate,
            claim_revision: claim_rev,
        },
        outcome,
        None,
        &completed_trailing,
    )?
    else {
        return Ok(false);
    };
    ctx.plan.absorb_barrier(barrier_plan, |id| {
        ctx.queue.push_back(id.to_owned());
    });
    Ok(true)
}

fn close_cascaded_shard_root(
    ctx: &mut CascadeCtx<'_, '_>,
    node: &GateNodeRecord,
    shard_root: &GateNodeRecord,
) -> Result<(), AcddError> {
    let (snapshot, profile) = (ctx.eval.snapshot, ctx.eval.profile);
    let zero_tree = TreeOid::new("0".repeat(40))?;
    let current_tree = ctx.eval.obs.current_tree.as_ref().unwrap_or(&zero_tree);
    let mut sink = TransitionSink {
        watch_ids: Vec::new(),
        plan: &mut *ctx.plan,
    };
    close_shard_root(ctx.eval, node, shard_root, current_tree, None, &mut sink)?;
    let watch_ids = sink.watch_ids;
    enqueue_ready_watches(ctx, &watch_ids);
    let Some(parent_id) = shard_root.parent_id.as_ref().map(|p| p.as_str()) else {
        return Ok(());
    };
    let swarm_node = find_node(snapshot, parent_id)?;
    if !all_children_terminal(
        snapshot,
        &ctx.plan.node_patches,
        swarm_node.node_id.as_str(),
    ) {
        return Ok(());
    }
    let swarm_def = resolve_gate_def_in_snapshot(snapshot, profile, swarm_node)?;
    cascade_next_activation(ctx, swarm_node, swarm_def, NodeStatus::Completed)
}

fn activate_ready_non_swarm_container(
    ctx: &mut CascadeCtx<'_, '_>,
    node: &GateNodeRecord,
    gate_def: &MachineGateDef,
) -> Result<(), AcddError> {
    let (snapshot, profile) = (ctx.eval.snapshot, ctx.eval.profile);
    let has_active_child = snapshot
        .nodes
        .iter()
        .filter(|c| c.parent_id.as_ref().map(|p| p.as_str()) == Some(node.node_id.as_str()))
        .any(|c| {
            c.claim_revision > 0
                || matches!(
                    effective_node_status(snapshot, &ctx.plan.node_patches, c.node_id.as_str()),
                    Some(
                        NodeStatus::Ready
                            | NodeStatus::InProgress
                            | NodeStatus::Stale
                            | NodeStatus::Escalated
                    )
                )
        });
    if has_active_child {
        return Ok(());
    }
    let before = ctx.plan.node_patches.len();
    let mut watch_ids = Vec::new();
    let kept_open =
        activate_node_and_parallel_children(snapshot, profile, node, &mut watch_ids, ctx.plan)?;
    enqueue_ready_from(ctx, before);
    if !kept_open && all_children_terminal(snapshot, &ctx.plan.node_patches, node.node_id.as_str())
    {
        cascade_next_activation(ctx, node, gate_def, NodeStatus::Completed)?;
    }
    Ok(())
}

/// Atomically materialize newly activated `swarm:` containers, evaluate `when:` on
/// newly activated root gates, and evaluate `swarm.supervisor` on Pass or Reject.
pub(crate) fn apply_post_submit_swarm_transitions(
    eval: EvalCtx<'_>,
    submitted_node: &GateNodeRecord,
    action: SubmitAction,
    plan: &mut TransitionPlan,
) -> Result<PostSubmitSwarmAdditions, AcddError> {
    let mut additions = PostSubmitSwarmAdditions::default();
    let EvalCtx {
        snapshot,
        profile,
        obs,
        swarm_ctx: Some(swarm_ctx),
    } = eval
    else {
        return Ok(additions);
    };
    let gate_outputs = crate::machine::swarm::collect_gate_outputs_with_plan(
        snapshot,
        &plan.new_artifacts,
        profile,
    );
    let known_gates = collect_known_gate_ids(profile);
    let env = SwarmEnv {
        profile,
        ctx: swarm_ctx,
        gate_outputs: &gate_outputs,
        known_gates: &known_gates,
    };

    let mut existing_task_refs: BTreeSet<String> = snapshot
        .nodes
        .iter()
        .filter_map(|n| n.task_ref.as_ref().map(|tr| tr.as_str().to_owned()))
        .collect();
    let mut live_seqs_owned: BTreeMap<String, u32> = snapshot
        .nodes
        .iter()
        .map(|n| (n.node_id.as_str().to_owned(), n.seq_order))
        .collect();
    let mut queue_owned: VecDeque<String> = plan
        .node_patches
        .iter()
        .filter(|p| p.new_status == NodeStatus::Ready)
        .map(|p| p.node_id.as_str().to_owned())
        .collect();
    let mut visited: BTreeSet<String> = BTreeSet::new();
    let mut ctx = CascadeCtx {
        eval,
        env: &env,
        live_seqs: &mut live_seqs_owned,
        submitted_node,
        action,
        plan,
        queue: &mut queue_owned,
    };

    while let Some(ready_id) = ctx.queue.pop_front() {
        if !visited.insert(ready_id.clone())
            || effective_node_status(snapshot, &ctx.plan.node_patches, &ready_id)
                != Some(NodeStatus::Ready)
        {
            continue;
        }
        let Some(node) = snapshot
            .nodes
            .iter()
            .find(|n| n.node_id.as_str() == ready_id.as_str())
        else {
            continue;
        };
        if node.is_shard_root() {
            continue;
        }
        let gate_def = resolve_gate_def_in_snapshot(snapshot, profile, node)?;

        if let (Some(_), NodeKind::Container) = (&gate_def.swarm, node.kind) {
            activate_ready_swarm(
                &mut ctx,
                node,
                gate_def,
                &mut existing_task_refs,
                &mut additions,
            )?;
        } else if !node.is_shard_root()
            && !try_skip_node_via_when(&mut ctx, node, gate_def, node.kind == NodeKind::Container)?
            && node.kind == NodeKind::Container
        {
            activate_ready_non_swarm_container(&mut ctx, node, gate_def)?;
        }
    }

    additions
        .seq_order_updates
        .extend(snapshot.nodes.iter().filter_map(|n| {
            let &new_seq = live_seqs_owned.get(n.node_id.as_str())?;
            (new_seq != n.seq_order).then(|| (n.node_id.as_str().to_owned(), new_seq))
        }));

    for container in enclosing_swarm_containers(snapshot, submitted_node) {
        let cdef = resolve_gate_def_in_snapshot(snapshot, profile, container)?;
        let Some(sup) = cdef.swarm.as_ref().and_then(|sw| sw.supervisor.as_ref()) else {
            continue;
        };
        let prior = swarm_ctx
            .supervisor_interventions
            .and_then(|m| m.get(container.node_id.as_str()))
            .copied()
            .unwrap_or(0);
        let settled = is_terminal_eff(snapshot, &plan.node_patches, container.node_id.as_str());
        let rej_id = (action == SubmitAction::Reject).then_some(submitted_node.node_id.as_str());
        if let SwarmSupervisorStatus::Wake {
            agent,
            reason,
            interventions,
        } = evaluate_swarm_supervisor(
            snapshot,
            &plan.node_patches,
            container.node_id.as_str(),
            sup,
            prior,
            rej_id,
            settled,
        ) {
            plan.push_blackboard(BlackboardRecord {
                id: None,
                run_id: snapshot.run.run_id.clone(),
                node_id: Some(container.node_id.clone()),
                recipient_node_id: None,
                subtask_ref: None,
                gate: Some(container.gate_id.as_str().to_owned()),
                author: "swarm-supervisor".to_owned(),
                topic: BlackboardTopic::Findings,
                status: BlackboardStatus::Open,
                payload: format!(
                    "swarm.supervisor waking @agent:{agent}: reason={reason}, intervention={interventions}"
                ),
                created_at: obs.now_utc.clone(),
                mentions: coordinator_mentions(&agent, Some(container.node_id.as_str())),
                thread_id: Some(acdd_core::contracts::ids::ThreadId::from(
                    container.node_id.clone(),
                )),
                seq: 0,
            });
            additions
                .supervisor_interventions
                .push((container.node_id.as_str().to_owned(), interventions));
        }
    }

    // Append CAS `expected_node_versions` for any newly patched existing nodes without
    // clobbering `expected_claim_revision` or `expected_worker_id` set by `evaluate_submit`.
    let patched: Vec<&str> = plan
        .node_patches
        .iter()
        .map(|p| p.node_id.as_str())
        .collect();
    plan.preconditions
        .expect_snapshot_versions(snapshot, &patched);

    Ok(additions)
}

fn activate_ready_swarm(
    ctx: &mut CascadeCtx<'_, '_>,
    node: &GateNodeRecord,
    gate_def: &MachineGateDef,
    existing_task_refs: &mut BTreeSet<String>,
    additions: &mut PostSubmitSwarmAdditions,
) -> Result<(), AcddError> {
    let snapshot = ctx.eval.snapshot;
    if snapshot
        .nodes
        .iter()
        .any(|c| c.parent_id.as_ref().map(|p| p.as_str()) == Some(node.node_id.as_str()))
    {
        if !try_skip_node_via_when(ctx, node, gate_def, true)? {
            unblock_and_enqueue(ctx)?;
            if all_children_terminal(snapshot, &ctx.plan.node_patches, node.node_id.as_str()) {
                cascade_next_activation(ctx, node, gate_def, NodeStatus::Completed)?;
            }
        }
        return Ok(());
    }
    let container_seq = ctx
        .live_seqs
        .get(node.node_id.as_str())
        .copied()
        .unwrap_or(node.seq_order);
    let mut local_seq = container_seq + 1;
    let mut mat = materialize_swarm_container(
        ctx.env,
        &snapshot.run.run_id,
        existing_task_refs,
        node,
        true,
        gate_def,
        &mut local_seq,
    )?;
    let added_count = u32::try_from(mat.added_nodes.len()).map_err(|_| {
        AcddError::new(
            ErrorCode::WorkflowSchemaInvalid,
            "swarm materialization exceeds the u32 sequence space",
        )
    })?;
    if added_count > 0 {
        for seq in ctx.live_seqs.values_mut() {
            if *seq > container_seq {
                *seq += added_count;
            }
        }
        for added in &mat.added_nodes {
            ctx.live_seqs
                .insert(added.node_id.as_str().to_owned(), added.seq_order);
        }
        additions.absorb(&mut mat);
        ctx.plan.extend_subtasks(mat.added_subtasks);
    }
    if mat.empty_container {
        cascade_next_activation(ctx, node, gate_def, NodeStatus::Completed)?;
    }
    Ok(())
}

/// Return all enclosing `swarm:` containers from `node` outward to root (nearest first).
pub(crate) fn enclosing_swarm_containers<'a>(
    snapshot: &'a RunGraphSnapshot,
    node: &'a GateNodeRecord,
) -> Vec<&'a GateNodeRecord> {
    ancestors(snapshot, node)
        .filter(|n| is_swarm_container_node(snapshot, n))
        .collect()
}
