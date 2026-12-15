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
use crate::machine::tree::{
    cancel_pending_recovery_siblings_if_terminal, effective_node_status, is_linear_container,
    is_terminal_eff,
};
use crate::types::{
    ClaimOutcome, GateNodeRecord, IsolationMode, NodeKind, NodeStatus, NodeStatusPatch,
};
use acdd_core::contracts::ids::TreeOid;
use acdd_core::errors::AcddError;

pub(in crate::machine::submit) enum PropagationOutcome {
    Early(Box<SubmitEvaluation>),
    Completed,
}

pub(in crate::machine::submit) fn propagate_container_completion<'a>(
    ctx: EvalCtx<'a>,
    start_node: &'a GateNodeRecord,
    trigger: Attempt<'a>,
    current_tree: &TreeOid,
    input: &SubmitInput,
    sink: &mut TransitionSink<'_, 'a>,
) -> Result<PropagationOutcome, AcddError> {
    let EvalCtx {
        snapshot,
        profile,
        obs,
        ..
    } = ctx;
    let Attempt {
        node: trigger_node,
        gate: trigger_gate,
        ..
    } = trigger;
    let mut completed_parents: Vec<&'a str> = Vec::new();
    let mut activated_next = false;
    let mut stopped_at_incomplete_sibling = false;
    let mut cur_node = start_node;

    while let Some(ref parent_id) = cur_node.parent_id {
        let has_incomplete_sibling = |node_patches: &[NodeStatusPatch], exclude_id: &str| {
            snapshot.nodes.iter().any(|n| {
                n.parent_id.as_deref() == Some(parent_id.as_str())
                    && n.node_id != exclude_id
                    && !is_terminal_eff(snapshot, node_patches, &n.node_id)
            })
        };
        let mut sibling_incomplete =
            has_incomplete_sibling(&sink.plan.node_patches, &cur_node.node_id);
        let Ok(parent_node) = find_node(snapshot, parent_id) else {
            break;
        };
        if sibling_incomplete {
            let cur_has_explicit_pass = if cur_node.node_id == trigger_node.node_id {
                !(cur_node.task_ref.is_some() && trigger_gate.is_leaf_swarm())
                    && trigger_gate.pass.is_some()
            } else {
                resolve_gate_def_in_snapshot(snapshot, profile, cur_node)
                    .ok()
                    .and_then(|g| g.pass.as_ref())
                    .is_some()
            };
            if !cur_has_explicit_pass && is_linear_container(snapshot, profile, parent_node) {
                let (watch_ids, plan) = sink.split();
                match activate_pass_chain(snapshot, profile, cur_node, None, watch_ids, plan)? {
                    PassChainOutcome::Activated => {
                        activated_next = true;
                        stopped_at_incomplete_sibling = true;
                        break;
                    }
                    PassChainOutcome::Exhausted(_) => {
                        let (watch_ids, plan) = sink.split();
                        let _ = cancel_pending_recovery_siblings_if_terminal(
                            snapshot,
                            profile,
                            parent_node,
                            &cur_node.node_id,
                            watch_ids,
                            plan,
                        );
                        sibling_incomplete =
                            has_incomplete_sibling(&sink.plan.node_patches, &cur_node.node_id);
                    }
                }
            }
        }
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
                        let mut trailing: Vec<&str> = completed_parents.clone();
                        trailing.push(trigger_node.node_id.as_str());
                        let eval = finalize_parallel_barrier_failure(
                            ctx,
                            (grandparent_node, grandparent_gate),
                            trigger,
                            ClaimOutcome::Passed,
                            None,
                            &trailing,
                        )?;
                        return Ok(PropagationOutcome::Early(Box::new(eval)));
                    }
                    if !has_pending_barrier {
                        let (watch_ids, plan) = sink.split();
                        promote_parallel_window(
                            snapshot,
                            profile,
                            grandparent_node.node_id.as_str(),
                            grandparent_gate,
                            &cur_node.node_id,
                            watch_ids,
                            plan,
                        );
                        sibling_incomplete =
                            has_incomplete_sibling(&sink.plan.node_patches, &cur_node.node_id);
                    }
                }
            }
            if sibling_incomplete {
                stopped_at_incomplete_sibling = true;
                break;
            }
        }
        if !is_terminal_eff(snapshot, &sink.plan.node_patches, parent_id) {
            if parent_node.is_shard_root() {
                close_shard_root(
                    ctx,
                    trigger_node,
                    parent_node,
                    current_tree,
                    Some(input),
                    sink,
                )?;
            } else {
                sink.watch(parent_id.as_str());
                let mut parent_patch =
                    NodeStatusPatch::status_only(parent_id, NodeStatus::Completed);
                parent_patch.accepted_tree = Some(Some(current_tree.clone()));
                sink.plan.push_node_patch(parent_patch);
            }
        }
        completed_parents.push(parent_id.as_str());

        if let Ok(parent_gate) = resolve_gate_def_in_snapshot(snapshot, profile, parent_node) {
            let explicit_pass = parent_gate.pass.as_deref();
            if explicit_pass.is_some()
                || (parent_node.parent_id.is_none()
                    && !is_swarm_container_node(snapshot, parent_node))
            {
                let (watch_ids, plan) = sink.split();
                match activate_pass_chain(
                    snapshot,
                    profile,
                    parent_node,
                    explicit_pass,
                    watch_ids,
                    plan,
                )? {
                    PassChainOutcome::Activated => {
                        activated_next = true;
                        break;
                    }
                    PassChainOutcome::Exhausted(Some(terminal)) => {
                        cur_node = terminal;
                        continue;
                    }
                    PassChainOutcome::Exhausted(None) if explicit_pass.is_some() => break,
                    PassChainOutcome::Exhausted(None) => {}
                }
            }
            if parent_node.parent_id.is_none() && is_swarm_container_node(snapshot, parent_node) {
                if let Some(next_swarm) = snapshot
                    .nodes
                    .iter()
                    .filter(|n| {
                        n.parent_id.is_none()
                            && is_swarm_container_node(snapshot, n)
                            && n.seq_order > parent_node.seq_order
                            && effective_node_status(snapshot, &sink.plan.node_patches, &n.node_id)
                                == Some(NodeStatus::Pending)
                    })
                    .min_by_key(|n| n.seq_order)
                {
                    sink.watch(next_swarm.node_id.as_str());
                    sink.plan.push_node_patch(NodeStatusPatch::status_only(
                        &next_swarm.node_id,
                        NodeStatus::Ready,
                    ));
                    activated_next = true;
                    break;
                }
            }
        }
        cur_node = parent_node;
    }

    if !stopped_at_incomplete_sibling && !activated_next {
        let (watch_ids, plan) = sink.split();
        if trigger_node.parent_id.is_none()
            && trigger_gate.pass.is_none()
            && (is_pre_task_root_node(snapshot, trigger_node)
                || is_post_task_root_node(snapshot, trigger_node))
            && matches!(
                activate_pass_chain(snapshot, profile, trigger_node, None, watch_ids, plan,)?,
                PassChainOutcome::Activated
            )
        {
            return Ok(PropagationOutcome::Completed);
        }

        if is_pre_task_root_node(snapshot, trigger_node) {
            let other_pre_incomplete = snapshot.nodes.iter().any(|n| {
                is_pre_task_root_node(snapshot, n)
                    && n.node_id != trigger_node.node_id
                    && !is_terminal_eff(snapshot, &sink.plan.node_patches, &n.node_id)
            });
            if !other_pre_incomplete {
                let (watch_ids, plan) = sink.split();
                activate_tasks_after_pre_barrier(snapshot, profile, obs, watch_ids, plan)?;
            }
            return Ok(PropagationOutcome::Completed);
        }

        let all_shards_done = snapshot.nodes.iter().all(|n| {
            !n.is_shard_root() || is_terminal_eff(snapshot, &sink.plan.node_patches, &n.node_id)
        });
        if all_shards_done
            && (snapshot.run.isolation != IsolationMode::Worktree
                || obs.unintegrated_tasks.is_empty())
        {
            if let Some(first_post) = snapshot
                .nodes
                .iter()
                .filter(|n| {
                    is_post_task_root_node(snapshot, n)
                        && effective_node_status(snapshot, &sink.plan.node_patches, &n.node_id)
                            == Some(NodeStatus::Pending)
                })
                .min_by_key(|n| n.seq_order)
            {
                sink.watch(first_post.node_id.as_str());
                let (watch_ids, plan) = sink.split();
                activate_node_and_parallel_children(snapshot, profile, first_post, watch_ids, plan);
            }
        }
    }

    let any_other_incomplete = snapshot
        .nodes
        .iter()
        .any(|n| !is_terminal_eff(snapshot, &sink.plan.node_patches, &n.node_id));
    if !any_other_incomplete && sink.plan.new_run_status.is_none() {
        sink.plan.complete_run(&obs.now_utc);
    }

    Ok(PropagationOutcome::Completed)
}
