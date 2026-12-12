//! Pure `reopen` planning: counter resets, `claim_revision` increment, downstream gate reset,
//! `satisfied = false`, `DependentTaskCompleted` guard, and `--cascade` stale propagation.

use crate::machine::graph::{
    active_claim_for_node, build_preconditions, collect_descendant_nodes, find_node,
    is_post_task_root_node, is_pre_task_root_node, is_swarm_container_node,
};
use crate::machine::inputs::ReopenInput;
use crate::machine::submit::{resolve_parallel_parent, subtree_activation_limit};
use crate::machine::tree::{collect_shard_root_ancestors, is_precompleted_skip};
use crate::types::{
    ClaimOutcome, ClaimOutcomePatch, DependencySatisfiedPatch, GateNodeRecord, NodeKind,
    NodeStatus, NodeStatusPatch, RunGraphSnapshot, TransitionPlan, ValidatedObservations,
};
use acdd_core::contracts::ids::TaskRef;
use acdd_core::errors::{AcddError, ErrorCode};
use std::collections::{BTreeSet, VecDeque};

fn close_active_claim_at(
    snapshot: &RunGraphSnapshot,
    now_utc: &str,
    node_id: &str,
    claims: &mut Vec<ClaimOutcomePatch>,
) {
    if let Some(active) = active_claim_for_node(snapshot, node_id) {
        claims.push(ClaimOutcomePatch {
            node_id: node_id.to_owned(),
            claim_revision: active.claim_revision,
            outcome: ClaimOutcome::Reopened,
            ended_at: now_utc.to_owned(),
        });
    }
}

fn make_reset_patch(
    n: &GateNodeRecord,
    status: NodeStatus,
    bump_claim_rev: bool,
) -> NodeStatusPatch {
    let mut p = crate::machine::clear_claim_patch(&n.node_id, status, true);
    p.attempt = Some(0);
    p.cycle_count = Some(0);
    if bump_claim_rev {
        p.claim_revision = Some(n.claim_revision + 1);
    }
    p
}

fn reset_container_children<'a>(
    snapshot: &'a RunGraphSnapshot,
    profile: &crate::machine::inputs::MachineProfileInput,
    now_utc: &str,
    container_id: &str,
    force_pending: bool,
    watch_ids: &mut BTreeSet<&'a str>,
    transition: &mut TransitionPlan,
) {
    let limit = find_node(snapshot, container_id).ok().map_or(1, |parent| {
        subtree_activation_limit(snapshot, profile, parent)
    });

    let mut children: Vec<&GateNodeRecord> = snapshot
        .nodes
        .iter()
        .filter(|n| n.parent_id.as_deref() == Some(container_id))
        .collect();
    children.sort_by_key(|n| n.seq_order);

    let mut admitted_ready = 0usize;
    for child in children {
        if is_precompleted_skip(snapshot, &[], child) {
            continue;
        }
        watch_ids.insert(child.node_id.as_str());
        close_active_claim_at(
            snapshot,
            now_utc,
            &child.node_id,
            &mut transition.claim_patches,
        );
        let ready = !force_pending && admitted_ready < limit;
        if ready {
            admitted_ready += 1;
        }
        let child_status = if ready {
            NodeStatus::Ready
        } else {
            NodeStatus::Pending
        };
        transition
            .node_patches
            .push(make_reset_patch(child, child_status, ready));
        if child.kind == NodeKind::Container {
            reset_container_children(
                snapshot,
                profile,
                now_utc,
                &child.node_id,
                !ready,
                watch_ids,
                transition,
            );
        }
    }
}

fn push_unsatisfied_dep(patches: &mut Vec<DependencySatisfiedPatch>, task_ref: &TaskRef) {
    if !patches
        .iter()
        .any(|d| d.depends_on_ref == *task_ref && !d.satisfied)
    {
        patches.push(DependencySatisfiedPatch {
            depends_on_ref: task_ref.clone(),
            dependent_task_ref: None,
            satisfied: false,
        });
    }
}

fn reopen_completed_task_dependents<'a>(
    snapshot: &'a RunGraphSnapshot,
    now_utc: &str,
    task_node: &'a GateNodeRecord,
    cascade: bool,
    watch_ids: &mut BTreeSet<&'a str>,
    transition: &mut TransitionPlan,
) -> Result<(), AcddError> {
    if task_node.status != NodeStatus::Completed {
        return Ok(());
    }
    let Some(ref task_ref) = task_node.task_ref else {
        return Ok(());
    };
    push_unsatisfied_dep(&mut transition.dependency_patches, task_ref);

    let mark_patch = |transition: &mut TransitionPlan,
                      node: &GateNodeRecord,
                      status: NodeStatus,
                      close: bool| {
        if !transition
            .node_patches
            .iter()
            .any(|p| p.node_id == node.node_id)
        {
            if close {
                close_active_claim_at(
                    snapshot,
                    now_utc,
                    &node.node_id,
                    &mut transition.claim_patches,
                );
            }
            let mut p = NodeStatusPatch::status_only(&node.node_id, status);
            if close {
                p.accepted_tree = Some(None);
            }
            transition.node_patches.push(p);
        }
    };

    for dep_ref in collect_transitive_dependents(snapshot, task_ref) {
        let Some(dep_task) = snapshot
            .nodes
            .iter()
            .find(|n| n.is_shard_root() && n.task_ref.as_ref() == Some(&dep_ref))
        else {
            continue;
        };

        let descendants = collect_descendant_nodes(snapshot, &dep_task.node_id);
        let is_active = |s: NodeStatus| matches!(s, NodeStatus::InProgress | NodeStatus::Completed);
        let has_active_or_done = is_active(dep_task.status)
            || descendants
                .iter()
                .any(|c| is_active(c.status) && !is_precompleted_skip(snapshot, &[], c));

        if has_active_or_done && !cascade {
            return Err(AcddError::new(
                ErrorCode::DependentTaskCompleted,
                format!(
                    "cannot reopen completed task '{task_ref}' without --cascade because dependent task '{dep_ref}' is '{}'",
                    dep_task.status
                ),
            )
            .with_hint("re-run reopen with --cascade to mark dependent tasks stale"));
        }

        watch_ids.insert(dep_task.node_id.as_str());
        if has_active_or_done {
            if dep_task.status == NodeStatus::Completed {
                push_unsatisfied_dep(&mut transition.dependency_patches, &dep_ref);
            }
            mark_patch(transition, dep_task, NodeStatus::Stale, true);
            for child in descendants {
                if is_precompleted_skip(snapshot, &[], child) {
                    continue;
                }
                watch_ids.insert(child.node_id.as_str());
                let st = if is_active(child.status) {
                    NodeStatus::Stale
                } else {
                    NodeStatus::Pending
                };
                mark_patch(transition, child, st, true);
            }
        } else if dep_task.status == NodeStatus::Ready {
            mark_patch(transition, dep_task, NodeStatus::Pending, false);
            for child in descendants
                .into_iter()
                .filter(|c| c.status == NodeStatus::Ready)
            {
                watch_ids.insert(child.node_id.as_str());
                mark_patch(transition, child, NodeStatus::Pending, false);
            }
        }
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn reopen_ancestors<'a>(
    snapshot: &'a RunGraphSnapshot,
    profile: &crate::machine::inputs::MachineProfileInput,
    now_utc: &str,
    start: &'a GateNodeRecord,
    watch_ids: &mut BTreeSet<&'a str>,
    transition: &mut TransitionPlan,
) -> Result<(), AcddError> {
    let mut cur = start;
    while let Some(ref parent_id) = cur.parent_id {
        let parent = find_node(snapshot, parent_id)?;
        let parent_is_swarm = is_swarm_container_node(snapshot, parent);
        let parent_is_parallel = resolve_parallel_parent(snapshot, profile, cur).is_some();
        if !parent_is_parallel && !parent_is_swarm {
            for sib in &snapshot.nodes {
                if sib.parent_id == cur.parent_id
                    && sib.seq_order > cur.seq_order
                    && !is_swarm_container_node(snapshot, sib)
                    && !is_precompleted_skip(snapshot, &[], sib)
                    && (cur.parent_id.is_some()
                        || is_pre_task_root_node(snapshot, cur)
                            == is_pre_task_root_node(snapshot, sib))
                {
                    watch_ids.insert(sib.node_id.as_str());
                    close_active_claim_at(
                        snapshot,
                        now_utc,
                        &sib.node_id,
                        &mut transition.claim_patches,
                    );
                    transition
                        .node_patches
                        .push(make_reset_patch(sib, NodeStatus::Pending, false));
                    if sib.kind == NodeKind::Container {
                        reset_container_children(
                            snapshot,
                            profile,
                            now_utc,
                            &sib.node_id,
                            true,
                            watch_ids,
                            transition,
                        );
                    }
                }
            }
        }
        if parent.is_shard_root() {
            if !matches!(parent.status, NodeStatus::InProgress | NodeStatus::Ready) {
                watch_ids.insert(parent.node_id.as_str());
                let has_prior_completed = snapshot.nodes.iter().any(|sib| {
                    sib.parent_id.as_deref() == Some(parent_id.as_str())
                        && sib.seq_order < cur.seq_order
                        && sib.status == NodeStatus::Completed
                });
                let parent_status = if has_prior_completed {
                    NodeStatus::InProgress
                } else {
                    NodeStatus::Ready
                };
                let mut p = NodeStatusPatch::status_only(&parent.node_id, parent_status);
                p.accepted_tree = Some(None);
                transition.node_patches.push(p);
            }
        } else if parent.status != NodeStatus::Ready {
            watch_ids.insert(parent.node_id.as_str());
            let mut p = NodeStatusPatch::status_only(&parent.node_id, NodeStatus::Ready);
            p.accepted_tree = Some(None);
            transition.node_patches.push(p);
        }
        cur = parent;
    }
    Ok(())
}

/// Plan a pure `reopen <NodeCursor>` transition.
pub(crate) fn plan_reopen(
    snapshot: &RunGraphSnapshot,
    profile: &crate::machine::inputs::MachineProfileInput,
    obs: &ValidatedObservations,
    input: &ReopenInput,
) -> Result<TransitionPlan, AcddError> {
    let target = crate::machine::require_active_node(snapshot, &input.node_cursor, "reopen node")?;
    let target_id = target.node_id.as_str();

    if is_swarm_container_node(snapshot, target) {
        return Err(AcddError::new(
            ErrorCode::WorkflowSchemaInvalid,
            format!("cannot reopen structural tasks block '{target_id}' directly"),
        ));
    }

    let mut transition = TransitionPlan {
        preconditions: build_preconditions(snapshot, &[], None),
        bump_run_generation: true,
        new_run_status: None,
        new_root_cycle_count: None,
        completed_at: None,
        node_patches: Vec::new(),
        dependency_patches: Vec::new(),
        claim_patches: Vec::new(),
        new_artifacts: Vec::new(),
        new_blackboard: Vec::new(),
        blackboard_patches: Vec::new(),
        new_subtasks: Vec::new(),
        significant_transition: true,
    };
    let mut watch_ids: BTreeSet<&str> = BTreeSet::new();

    watch_ids.insert(target.node_id.as_str());
    if target.task_ref.is_none() {
        transition.new_root_cycle_count = Some(0);
    }
    close_active_claim_at(
        snapshot,
        &obs.now_utc,
        &target.node_id,
        &mut transition.claim_patches,
    );
    transition
        .node_patches
        .push(make_reset_patch(target, NodeStatus::Ready, true));
    if target.kind == NodeKind::Container {
        reset_container_children(
            snapshot,
            profile,
            &obs.now_utc,
            &target.node_id,
            false,
            &mut watch_ids,
            &mut transition,
        );
    }
    reopen_ancestors(
        snapshot,
        profile,
        &obs.now_utc,
        target,
        &mut watch_ids,
        &mut transition,
    )?;

    // Handle completed task reopening along the full ancestor chain (innermost to outermost shard root).
    let reopened_shards = collect_shard_root_ancestors(snapshot, target);
    for &task_node in &reopened_shards {
        reopen_completed_task_dependents(
            snapshot,
            &obs.now_utc,
            task_node,
            input.cascade,
            &mut watch_ids,
            &mut transition,
        )?;
    }

    if let Some(&task_node) = reopened_shards.first() {
        // Reopening any task (completed or active/pending) invalidates post-task root gates if they advanced.
        for post in &snapshot.nodes {
            if !is_post_task_root_node(snapshot, post) {
                continue;
            }
            match post.status {
                NodeStatus::Ready => {
                    watch_ids.insert(post.node_id.as_str());
                    transition.node_patches.push(NodeStatusPatch::status_only(
                        &post.node_id,
                        NodeStatus::Pending,
                    ));
                }
                NodeStatus::InProgress | NodeStatus::Completed => {
                    if !input.cascade {
                        return Err(AcddError::new(
                            ErrorCode::DependentTaskCompleted,
                            format!(
                                "cannot reopen task '{}' without --cascade because post-task root gate '{}' is '{}'",
                                task_node.node_id, post.node_id, post.status
                            ),
                        ));
                    }
                    watch_ids.insert(post.node_id.as_str());
                    close_active_claim_at(
                        snapshot,
                        &obs.now_utc,
                        &post.node_id,
                        &mut transition.claim_patches,
                    );
                    let mut p = NodeStatusPatch::status_only(&post.node_id, NodeStatus::Stale);
                    p.accepted_tree = Some(None);
                    transition.node_patches.push(p);
                }
                _ => {}
            }
        }
    }

    let watch_vec: Vec<&str> = watch_ids.into_iter().collect();
    transition.preconditions = build_preconditions(snapshot, &watch_vec, None);
    Ok(transition)
}

fn collect_transitive_dependents(snapshot: &RunGraphSnapshot, root_task: &TaskRef) -> Vec<TaskRef> {
    let mut visited: BTreeSet<&TaskRef> = BTreeSet::new();
    let mut queue = VecDeque::new();
    let mut order = Vec::new();
    queue.push_back(root_task);

    while let Some(cur) = queue.pop_front() {
        for dep in &snapshot.dependencies {
            if dep.depends_on_run_id == snapshot.run.run_id
                && dep.depends_on_ref == *cur
                && visited.insert(&dep.task_ref)
            {
                order.push(dep.task_ref.clone());
                queue.push_back(&dep.task_ref);
            }
        }
    }
    order
}
