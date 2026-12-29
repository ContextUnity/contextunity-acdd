//! Container and swarm completion propagation on gate acceptance.

use super::barrier::finalize_parallel_barrier_failure;
use super::findings::has_barrier_pending_siblings;
use super::helpers::{
    activate_node_and_parallel_children, activate_pass_chain, has_in_progress_sibling_branch,
    promote_parallel_window, resolve_parallel_parent, PassChainOutcome,
};
use super::task_unlock::{activate_tasks_after_pre_barrier, close_shard_root};
use crate::machine::graph::{
    find_node, is_post_task_root_node, is_pre_task_root_node, is_swarm_container_node,
    resolve_gate_def_in_snapshot,
};
use crate::machine::inputs::{SubmitEvaluation, SubmitInput};
use crate::machine::submit::eval_ctx::{Attempt, EvalCtx, TransitionSink};
use crate::machine::tree::linear::{
    cancel_pending_recovery_siblings_if_terminal, is_linear_container,
};
use crate::machine::tree::patch::{effective_node_status, is_terminal_eff};
use crate::types::{
    ClaimOutcome, GateNodeRecord, IsolationMode, NodeKind, NodeStatus, NodeStatusPatch,
    RunGraphSnapshot,
};
use acdd_core::contracts::ids::TreeOid;
use acdd_core::errors::AcddError;

pub(in crate::machine::submit) enum PropagationOutcome {
    Early(Box<SubmitEvaluation>),
    Completed,
}

enum SiblingCheckOutcome {
    AllTerminal,
    Advanced,
    Early(Box<SubmitEvaluation>),
}

enum ParentAdvance<'a> {
    Ascend,
    Advanced,
    Stop,
    ContinueFrom(&'a GateNodeRecord),
}

fn try_settle_incomplete_siblings<'a>(
    ctx: EvalCtx<'a>,
    trigger: Attempt<'a>,
    cur_node: &'a GateNodeRecord,
    parent_node: &'a GateNodeRecord,
    completed_parents: &[&str],
    sink: &mut TransitionSink<'_, 'a>,
) -> Result<SiblingCheckOutcome, AcddError> {
    let parent_id = parent_node.node_id.as_str();
    let has_incomplete = |patches: &[NodeStatusPatch]| {
        ctx.snapshot.nodes.iter().any(|n| {
            n.parent_id.as_ref().map(|p| p.as_str()) == Some(parent_id)
                && n.node_id != cur_node.node_id
                && !is_terminal_eff(ctx.snapshot, patches, n.node_id.as_str())
        })
    };
    if !has_incomplete(&sink.plan.node_patches) {
        return Ok(SiblingCheckOutcome::AllTerminal);
    }
    if advance_linear_sibling(ctx, trigger, cur_node, parent_node, sink)? {
        return Ok(SiblingCheckOutcome::Advanced);
    }
    if !has_incomplete(&sink.plan.node_patches) {
        return Ok(SiblingCheckOutcome::AllTerminal);
    }
    if let Some(eval) = settle_parallel_branch(ctx, trigger, cur_node, completed_parents, sink)? {
        return Ok(SiblingCheckOutcome::Early(Box::new(eval)));
    }
    if has_incomplete(&sink.plan.node_patches) {
        return Ok(SiblingCheckOutcome::Advanced);
    }
    Ok(SiblingCheckOutcome::AllTerminal)
}

fn complete_parent_container_node<'a>(
    ctx: EvalCtx<'a>,
    trigger_node: &'a GateNodeRecord,
    parent_node: &'a GateNodeRecord,
    current_tree: &TreeOid,
    input: &SubmitInput,
    sink: &mut TransitionSink<'_, 'a>,
) -> Result<(), AcddError> {
    let parent_id = parent_node.node_id.as_str();
    if is_terminal_eff(ctx.snapshot, &sink.plan.node_patches, parent_id) {
        return Ok(());
    }
    if parent_node.is_shard_root() {
        return close_shard_root(
            ctx,
            trigger_node,
            parent_node,
            current_tree,
            Some(input),
            sink,
        );
    }
    sink.watch(parent_id);
    let mut parent_patch = NodeStatusPatch::status_only(parent_id, NodeStatus::Completed);
    parent_patch.accepted_tree = crate::types::PatchField::Set(current_tree.clone());
    sink.plan.push_node_patch(parent_patch);
    Ok(())
}

fn advance_after_parent_completion<'a>(
    snapshot: &'a RunGraphSnapshot,
    profile: &crate::machine::MachineProfileInput,
    parent_node: &'a GateNodeRecord,
    sink: &mut TransitionSink<'_, 'a>,
) -> Result<ParentAdvance<'a>, AcddError> {
    if parent_node.is_shard_root() {
        return Ok(ParentAdvance::Ascend);
    }
    let parent_gate = resolve_gate_def_in_snapshot(snapshot, profile, parent_node)?;
    let explicit_pass = parent_gate.pass.as_deref();
    let is_root_swarm =
        parent_node.parent_id.is_none() && is_swarm_container_node(snapshot, parent_node);
    if explicit_pass.is_some() || (parent_node.parent_id.is_none() && !is_root_swarm) {
        let (watch_ids, plan) = sink.split();
        match activate_pass_chain(
            snapshot,
            profile,
            parent_node,
            explicit_pass,
            watch_ids,
            plan,
        )? {
            PassChainOutcome::Activated => return Ok(ParentAdvance::Advanced),
            PassChainOutcome::Exhausted(Some(terminal)) => {
                return Ok(ParentAdvance::ContinueFrom(terminal));
            }
            PassChainOutcome::Exhausted(None) if explicit_pass.is_some() => {
                return Ok(ParentAdvance::Stop);
            }
            PassChainOutcome::Exhausted(None) => {}
        }
    }
    if is_root_swarm && activate_next_root_swarm(snapshot, parent_node, sink) {
        return Ok(ParentAdvance::Advanced);
    }
    Ok(ParentAdvance::Ascend)
}

pub(in crate::machine::submit) fn propagate_container_completion<'a>(
    ctx: EvalCtx<'a>,
    start_node: &'a GateNodeRecord,
    trigger: Attempt<'a>,
    current_tree: &TreeOid,
    input: &SubmitInput,
    sink: &mut TransitionSink<'_, 'a>,
) -> Result<PropagationOutcome, AcddError> {
    let (snapshot, profile, obs) = (ctx.snapshot, ctx.profile, ctx.obs);
    let mut completed_parents: Vec<&'a str> = Vec::new();
    let mut advanced = false;
    let mut cur_node = start_node;

    while let Some(ref parent_id) = cur_node.parent_id {
        let parent_node = find_node(snapshot, parent_id.as_str())?;
        match try_settle_incomplete_siblings(
            ctx,
            trigger,
            cur_node,
            parent_node,
            &completed_parents,
            sink,
        )? {
            SiblingCheckOutcome::AllTerminal => {}
            SiblingCheckOutcome::Advanced => {
                advanced = true;
                break;
            }
            SiblingCheckOutcome::Early(eval) => return Ok(PropagationOutcome::Early(eval)),
        }

        complete_parent_container_node(ctx, trigger.node, parent_node, current_tree, input, sink)?;
        completed_parents.push(parent_id.as_str());

        match advance_after_parent_completion(snapshot, profile, parent_node, sink)? {
            ParentAdvance::Advanced => {
                advanced = true;
                break;
            }
            ParentAdvance::ContinueFrom(terminal) => {
                cur_node = terminal;
                continue;
            }
            ParentAdvance::Stop => break,
            ParentAdvance::Ascend => cur_node = parent_node,
        }
    }

    if !advanced && unlock_next_root_phase(ctx, trigger, sink)? {
        return Ok(PropagationOutcome::Completed);
    }

    let any_other_incomplete = snapshot
        .nodes
        .iter()
        .any(|n| !is_terminal_eff(snapshot, &sink.plan.node_patches, n.node_id.as_str()));
    if !any_other_incomplete && sink.plan.new_run_status.is_none() {
        sink.plan.complete_run(&obs.now_utc);
    }

    Ok(PropagationOutcome::Completed)
}

fn advance_linear_sibling<'a>(
    ctx: EvalCtx<'a>,
    trigger: Attempt<'a>,
    cur_node: &'a GateNodeRecord,
    parent_node: &'a GateNodeRecord,
    sink: &mut TransitionSink<'_, 'a>,
) -> Result<bool, AcddError> {
    let (snapshot, profile) = (ctx.snapshot, ctx.profile);
    let has_explicit_pass = if cur_node.node_id == trigger.node.node_id {
        !(cur_node.task_ref.is_some() && trigger.gate.is_leaf_swarm())
            && trigger.gate.pass.is_some()
    } else if cur_node.is_shard_root() {
        false
    } else {
        resolve_gate_def_in_snapshot(snapshot, profile, cur_node)?
            .pass
            .is_some()
    };
    if has_explicit_pass || !is_linear_container(snapshot, profile, parent_node)? {
        return Ok(false);
    }
    let (watch_ids, plan) = sink.split();
    if matches!(
        activate_pass_chain(snapshot, profile, cur_node, None, watch_ids, plan)?,
        PassChainOutcome::Activated
    ) {
        return Ok(true);
    }
    let (watch_ids, plan) = sink.split();
    cancel_pending_recovery_siblings_if_terminal(
        snapshot,
        profile,
        parent_node,
        cur_node.node_id.as_str(),
        watch_ids,
        plan,
    )?;
    Ok(false)
}

pub(in crate::machine::submit) fn settle_parallel_node<'a>(
    ctx: EvalCtx<'a>,
    trigger: Attempt<'a>,
    target_node: &'a GateNodeRecord,
    trailing_completed: &[&str],
    sink: &mut TransitionSink<'_, 'a>,
) -> Result<Option<SubmitEvaluation>, AcddError> {
    let (snapshot, profile) = (ctx.snapshot, ctx.profile);
    let Some((parent_node, parent_gate)) = resolve_parallel_parent(snapshot, profile, target_node)?
    else {
        return Ok(None);
    };
    let parent_id = parent_node.node_id.as_str();
    let newly_activated_sibling = sink.plan.node_patches.iter().any(|p| {
        p.new_status == NodeStatus::Ready
            && p.node_id != target_node.node_id
            && snapshot
                .nodes
                .iter()
                .find(|n| n.node_id == p.node_id)
                .is_some_and(|n| n.parent_id.as_ref().map(|p| p.as_str()) == Some(parent_id))
    });
    if !has_barrier_pending_siblings(snapshot, parent_id, Some(target_node.node_id.as_str())) {
        let (watch_ids, plan) = sink.split();
        promote_parallel_window(
            snapshot,
            profile,
            parent_id,
            parent_gate,
            target_node.node_id.as_str(),
            watch_ids,
            plan,
        )?;
        return Ok(None);
    }
    let any_in_progress = newly_activated_sibling
        || has_in_progress_sibling_branch(
            snapshot,
            parent_id,
            target_node.node_id.as_str(),
            sink.split().0,
        );
    if any_in_progress {
        return Ok(None);
    }
    let mut eval = finalize_parallel_barrier_failure(
        ctx,
        (parent_node, parent_gate),
        trigger,
        ClaimOutcome::Passed,
        None,
        trailing_completed,
    )?;
    if parent_gate.retry == crate::workflow::schema::ParallelRetryPolicy::FailedOnly {
        if let SubmitEvaluation::Apply(ref mut barrier_plan) = eval {
            preserve_passed_acceptance_from_sink(
                trigger.node.node_id.as_str(),
                trailing_completed,
                sink.plan,
                barrier_plan,
            );
        }
    }
    Ok(Some(eval))
}

fn preserve_passed_acceptance_from_sink(
    trigger_node_id: &str,
    trailing_completed: &[&str],
    pass_plan: &crate::types::TransitionPlan,
    barrier_plan: &mut crate::types::TransitionPlan,
) {
    let keep = |nid: &str| nid == trigger_node_id || trailing_completed.contains(&nid);
    for patch in &pass_plan.node_patches {
        if patch.new_status != NodeStatus::Completed || !keep(patch.node_id.as_str()) {
            continue;
        }
        let reset_by_barrier = barrier_plan
            .node_patches
            .iter()
            .any(|p| p.node_id == patch.node_id && p.new_status != NodeStatus::Completed);
        if !reset_by_barrier {
            barrier_plan.merge_node_patch(patch.clone());
        }
    }
    for art in &pass_plan.new_artifacts {
        if keep(art.node_id.as_str()) {
            barrier_plan.push_artifact(art.clone());
        }
    }
}

fn settle_parallel_branch<'a>(
    ctx: EvalCtx<'a>,
    trigger: Attempt<'a>,
    cur_node: &'a GateNodeRecord,
    completed_parents: &[&str],
    sink: &mut TransitionSink<'_, 'a>,
) -> Result<Option<SubmitEvaluation>, AcddError> {
    if cur_node.kind != NodeKind::Container {
        return Ok(None);
    }
    let mut trailing = completed_parents.to_vec();
    trailing.push(trigger.node.node_id.as_str());
    settle_parallel_node(ctx, trigger, cur_node, &trailing, sink)
}

fn activate_next_root_swarm<'a>(
    snapshot: &'a RunGraphSnapshot,
    parent_node: &GateNodeRecord,
    sink: &mut TransitionSink<'_, 'a>,
) -> bool {
    let Some(next_swarm) = snapshot
        .nodes
        .iter()
        .filter(|n| {
            n.parent_id.is_none()
                && is_swarm_container_node(snapshot, n)
                && n.seq_order > parent_node.seq_order
                && effective_node_status(snapshot, &sink.plan.node_patches, n.node_id.as_str())
                    == Some(NodeStatus::Pending)
        })
        .min_by_key(|n| n.seq_order)
    else {
        return false;
    };
    sink.watch(next_swarm.node_id.as_str());
    sink.plan.push_node_patch(NodeStatusPatch::status_only(
        next_swarm.node_id.as_str(),
        NodeStatus::Ready,
    ));
    true
}

fn unlock_next_root_phase<'a>(
    ctx: EvalCtx<'a>,
    trigger: Attempt<'a>,
    sink: &mut TransitionSink<'_, 'a>,
) -> Result<bool, AcddError> {
    let (snapshot, profile, obs) = (ctx.snapshot, ctx.profile, ctx.obs);
    let trigger_node = trigger.node;
    let is_pre_root = is_pre_task_root_node(snapshot, trigger_node);
    if trigger_node.parent_id.is_none()
        && trigger.gate.pass.is_none()
        && (is_pre_root || is_post_task_root_node(snapshot, trigger_node))
    {
        let (watch_ids, plan) = sink.split();
        if matches!(
            activate_pass_chain(snapshot, profile, trigger_node, None, watch_ids, plan)?,
            PassChainOutcome::Activated
        ) {
            return Ok(true);
        }
    }

    if is_pre_root {
        let other_pre_incomplete = snapshot.nodes.iter().any(|n| {
            is_pre_task_root_node(snapshot, n)
                && n.node_id != trigger_node.node_id
                && !is_terminal_eff(snapshot, &sink.plan.node_patches, n.node_id.as_str())
        });
        if !other_pre_incomplete {
            let (watch_ids, plan) = sink.split();
            activate_tasks_after_pre_barrier(snapshot, profile, obs, watch_ids, plan)?;
        }
        return Ok(true);
    }

    let all_shards_done = snapshot.nodes.iter().all(|n| {
        !n.is_shard_root() || is_terminal_eff(snapshot, &sink.plan.node_patches, n.node_id.as_str())
    });
    let integration_blocked =
        snapshot.run.isolation == IsolationMode::Worktree && !obs.unintegrated_tasks.is_empty();
    if !all_shards_done || integration_blocked {
        return Ok(false);
    }
    if let Some(first_post) = snapshot
        .nodes
        .iter()
        .filter(|n| {
            is_post_task_root_node(snapshot, n)
                && effective_node_status(snapshot, &sink.plan.node_patches, n.node_id.as_str())
                    == Some(NodeStatus::Pending)
        })
        .min_by_key(|n| n.seq_order)
    {
        sink.watch(first_post.node_id.as_str());
        let (watch_ids, plan) = sink.split();
        activate_node_and_parallel_children(snapshot, profile, first_post, watch_ids, plan)?;
    }
    Ok(false)
}
