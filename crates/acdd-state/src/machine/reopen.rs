//! Pure `reopen` planning: counter resets, `claim_revision` increment, downstream gate reset,
//! `satisfied = false`, `DependentTaskCompleted` guard, and `--cascade` stale propagation.

use crate::machine::graph::{
    active_claim_for_node, build_preconditions, collect_descendant_nodes, find_node,
    is_post_task_root_node, is_pre_task_root_node, is_swarm_container_node,
};
use crate::machine::inputs::ReopenInput;
use crate::machine::submit::{resolve_parallel_parent, subtree_activation_limit};
use crate::machine::tree::nav::ancestors;
use crate::machine::tree::patch::is_precompleted_skip;
use crate::types::{
    ClaimOutcome, ClaimOutcomePatch, GateNodeRecord, NodeKind, NodeStatus, NodeStatusPatch,
    PatchField, RunGraphSnapshot, TransitionPlan, ValidatedObservations,
};
use acdd_core::contracts::ids::TaskRef;
use acdd_core::errors::{AcddError, ErrorCode};
use std::collections::{BTreeSet, VecDeque};

fn close_active_claim_at(
    snapshot: &RunGraphSnapshot,
    now_utc: &str,
    node_id: &str,
    transition: &mut TransitionPlan,
) {
    if let Some(active) = active_claim_for_node(snapshot, node_id) {
        transition.push_claim_patch(ClaimOutcomePatch {
            node_id: acdd_core::contracts::ids::NodeId::new(node_id)
                .expect("validated node_id from graph snapshot"),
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
    let mut p = crate::machine::clear_claim_patch(n.node_id.as_str(), status, true);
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
) -> Result<(), AcddError> {
    let parent = find_node(snapshot, container_id)?;
    let limit = subtree_activation_limit(snapshot, profile, parent)?;

    let mut children: Vec<&GateNodeRecord> = snapshot
        .nodes
        .iter()
        .filter(|n| n.parent_id.as_ref().map(|p| p.as_str()) == Some(container_id))
        .collect();
    children.sort_by_key(|n| n.seq_order);

    let mut admitted_ready = 0usize;
    for child in children {
        if is_precompleted_skip(snapshot, &[], child) {
            continue;
        }
        watch_ids.insert(child.node_id.as_str());
        close_active_claim_at(snapshot, now_utc, child.node_id.as_str(), transition);
        let ready = !force_pending && admitted_ready < limit;
        if ready {
            admitted_ready += 1;
        }
        let child_status = if ready {
            NodeStatus::Ready
        } else {
            NodeStatus::Pending
        };
        transition.push_node_patch(make_reset_patch(child, child_status, ready));
        if child.kind == NodeKind::Container {
            reset_container_children(
                snapshot,
                profile,
                now_utc,
                child.node_id.as_str(),
                !ready,
                watch_ids,
                transition,
            )?;
        }
    }
    Ok(())
}

fn push_reopen_patch_once(
    snapshot: &RunGraphSnapshot,
    now_utc: &str,
    transition: &mut TransitionPlan,
    node: &GateNodeRecord,
    status: NodeStatus,
    close: bool,
) {
    if transition
        .node_patches
        .iter()
        .any(|p| p.node_id == node.node_id)
    {
        return;
    }
    if close {
        close_active_claim_at(snapshot, now_utc, node.node_id.as_str(), transition);
    }
    let mut p = NodeStatusPatch::status_only(node.node_id.as_str(), status);
    if close {
        p.accepted_tree = PatchField::Clear;
    }
    transition.push_node_patch(p);
}

fn reopen_dependent_task_subtree<'a>(
    snapshot: &'a RunGraphSnapshot,
    now_utc: &str,
    task_ref: &TaskRef,
    dep_task: &'a GateNodeRecord,
    cascade: bool,
    watch_ids: &mut BTreeSet<&'a str>,
    transition: &mut TransitionPlan,
) -> Result<(), AcddError> {
    let Some(ref dep_ref) = dep_task.task_ref else {
        return Ok(());
    };
    let descendants = collect_descendant_nodes(snapshot, dep_task.node_id.as_str());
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
            transition.set_dependency_satisfied(dep_ref, false);
        }
        push_reopen_patch_once(
            snapshot,
            now_utc,
            transition,
            dep_task,
            NodeStatus::Stale,
            true,
        );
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
            push_reopen_patch_once(snapshot, now_utc, transition, child, st, true);
        }
    } else if dep_task.status == NodeStatus::Ready {
        push_reopen_patch_once(
            snapshot,
            now_utc,
            transition,
            dep_task,
            NodeStatus::Pending,
            false,
        );
        for child in descendants
            .into_iter()
            .filter(|c| c.status == NodeStatus::Ready)
        {
            watch_ids.insert(child.node_id.as_str());
            push_reopen_patch_once(
                snapshot,
                now_utc,
                transition,
                child,
                NodeStatus::Pending,
                false,
            );
        }
    }
    Ok(())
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
    transition.set_dependency_satisfied(task_ref, false);

    for dep_ref in collect_transitive_dependents(snapshot, task_ref) {
        let Some(dep_task) = snapshot
            .nodes
            .iter()
            .find(|n| n.is_shard_root() && n.task_ref.as_ref() == Some(&dep_ref))
        else {
            continue;
        };
        reopen_dependent_task_subtree(
            snapshot, now_utc, task_ref, dep_task, cascade, watch_ids, transition,
        )?;
    }
    Ok(())
}

fn reset_following_sequential_siblings<'a>(
    snapshot: &'a RunGraphSnapshot,
    profile: &crate::machine::inputs::MachineProfileInput,
    now_utc: &str,
    cur: &GateNodeRecord,
    watch_ids: &mut BTreeSet<&'a str>,
    transition: &mut TransitionPlan,
) -> Result<(), AcddError> {
    for sib in &snapshot.nodes {
        let same_phase = cur.parent_id.is_some()
            || is_pre_task_root_node(snapshot, cur) == is_pre_task_root_node(snapshot, sib);
        if sib.parent_id != cur.parent_id
            || sib.seq_order <= cur.seq_order
            || is_swarm_container_node(snapshot, sib)
            || is_precompleted_skip(snapshot, &[], sib)
            || !same_phase
        {
            continue;
        }
        watch_ids.insert(sib.node_id.as_str());
        close_active_claim_at(snapshot, now_utc, sib.node_id.as_str(), transition);
        transition.push_node_patch(make_reset_patch(sib, NodeStatus::Pending, false));
        if sib.kind == NodeKind::Container {
            reset_container_children(
                snapshot,
                profile,
                now_utc,
                sib.node_id.as_str(),
                true,
                watch_ids,
                transition,
            )?;
        }
    }
    Ok(())
}

fn reopen_parent_container_node<'a>(
    snapshot: &'a RunGraphSnapshot,
    parent: &'a GateNodeRecord,
    cur: &GateNodeRecord,
    watch_ids: &mut BTreeSet<&'a str>,
    transition: &mut TransitionPlan,
) {
    let target_status = if parent.is_shard_root() {
        if matches!(parent.status, NodeStatus::InProgress | NodeStatus::Ready) {
            return;
        }
        let has_prior_completed = snapshot.nodes.iter().any(|sib| {
            sib.parent_id.as_ref().map(|p| p.as_str()) == Some(parent.node_id.as_str())
                && sib.seq_order < cur.seq_order
                && sib.status == NodeStatus::Completed
        });
        if has_prior_completed {
            NodeStatus::InProgress
        } else {
            NodeStatus::Ready
        }
    } else if parent.status != NodeStatus::Ready {
        NodeStatus::Ready
    } else {
        return;
    };

    watch_ids.insert(parent.node_id.as_str());
    let mut p = NodeStatusPatch::status_only(parent.node_id.as_str(), target_status);
    p.accepted_tree = PatchField::Clear;
    transition.push_node_patch(p);
}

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
        let parent = find_node(snapshot, parent_id.as_str())?;
        let parent_is_swarm = is_swarm_container_node(snapshot, parent);
        let parent_is_parallel = resolve_parallel_parent(snapshot, profile, cur)?.is_some();
        if !parent_is_parallel && !parent_is_swarm {
            reset_following_sequential_siblings(
                snapshot, profile, now_utc, cur, watch_ids, transition,
            )?;
        }
        reopen_parent_container_node(snapshot, parent, cur, watch_ids, transition);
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
        new_root_cycle_count: target.task_ref.is_none().then_some(0),
        ..TransitionPlan::new(build_preconditions(snapshot, &[], None))
    };
    let mut watch_ids: BTreeSet<&str> = BTreeSet::new();

    watch_ids.insert(target.node_id.as_str());
    close_active_claim_at(
        snapshot,
        &obs.now_utc,
        target.node_id.as_str(),
        &mut transition,
    );
    transition.push_node_patch(make_reset_patch(target, NodeStatus::Ready, true));
    if target.kind == NodeKind::Container {
        reset_container_children(
            snapshot,
            profile,
            &obs.now_utc,
            target.node_id.as_str(),
            false,
            &mut watch_ids,
            &mut transition,
        )?;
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
                    transition.push_node_patch(NodeStatusPatch::status_only(
                        post.node_id.as_str(),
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
                        post.node_id.as_str(),
                        &mut transition,
                    );
                    let mut p =
                        NodeStatusPatch::status_only(post.node_id.as_str(), NodeStatus::Stale);
                    p.accepted_tree = PatchField::Clear;
                    transition.push_node_patch(p);
                }
                _ => {}
            }
        }
    }

    let watch_vec: Vec<&str> = watch_ids.into_iter().collect();
    transition
        .preconditions
        .expect_snapshot_versions(snapshot, &watch_vec);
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

/// Collect all shard-root containers (`kind == Container && task_ref.is_some() && gate_id == "__task__"`)
/// along `node`'s `parent_id` ancestor chain (innermost first).
pub(crate) fn collect_shard_root_ancestors<'a>(
    snapshot: &'a RunGraphSnapshot,
    node: &'a GateNodeRecord,
) -> Vec<&'a GateNodeRecord> {
    if node.task_ref.is_none() {
        return Vec::new();
    }
    ancestors(snapshot, node)
        .filter(|n| n.is_shard_root())
        .collect()
}
