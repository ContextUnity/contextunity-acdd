//! Pure `sync` and `sync --rebind-workflow` planning built on canonical [`build_initial_run_graph_with_context`].

mod patch;
mod readiness;
mod tasks;

use patch::{
    cancel_subtree, has_completed_or_cancelled_ancestor, is_deferred_swarm_def,
    is_target_precompleted_skip, rebind_active_subtree_err,
};
use readiness::{compute_reconciled_seq_order, reconcile_root_readiness};
use tasks::SyncPlanBuilder;

use crate::machine::graph::{
    build_initial_run_graph_with_context, build_machine_spec_json, build_preconditions,
    is_pre_task_root_node, is_swarm_container_node, resolve_gate_def_in_snapshot,
};
use crate::machine::inputs::{BuildGraphInput, MachineProfileInput, SyncInput, SyncPlan};
use crate::machine::schedule::pre_task_barrier_satisfied;
use crate::machine::swarm::SwarmEvalContext;
use crate::machine::tree::ancestors;
use crate::types::{
    ArtifactKind, GateNodeRecord, NodeKind, NodeStatus, RunGraphSnapshot, RunStatus,
    TransitionPlan, ValidatedObservations,
};
use acdd_core::contracts::ids::TaskRef;
use acdd_core::errors::{AcddError, ErrorCode};
use acdd_spec::InvariantsState;
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};

/// Plan a pure `sync` or `sync --rebind-workflow` update against `snapshot`.
pub(crate) fn plan_sync(
    snapshot: &RunGraphSnapshot,
    current_profile: &MachineProfileInput,
    obs: &ValidatedObservations,
    input: &SyncInput,
) -> Result<SyncPlan, AcddError> {
    if snapshot.run.status != RunStatus::Active {
        return Err(AcddError::new(
            ErrorCode::WorkflowSchemaInvalid,
            format!(
                "cannot sync non-active run '{}' (status: {})",
                snapshot.run.run_id, snapshot.run.status
            ),
        ));
    }
    let effective_profile = if input.rebind_workflow {
        input.new_profile.as_ref().ok_or_else(|| {
            AcddError::new(
                ErrorCode::WorkflowSchemaInvalid,
                "sync --rebind-workflow requires new_profile",
            )
        })?
    } else {
        current_profile
    };

    let spec_json = build_machine_spec_json(&input.spec);
    let target_swarm_ctx = SwarmEvalContext {
        spec_json: Some(&spec_json),
        spec_tasks: Some(&input.spec.tasks),
        created_at: Some(&obs.now_utc),
        ..SwarmEvalContext::default()
    };
    let (target, _) = build_initial_run_graph_with_context(
        effective_profile,
        &BuildGraphInput {
            run_id: snapshot.run.run_id.clone(),
            run_name: snapshot.run.run_name.clone(),
            collection: snapshot.run.collection.clone(),
            workspace: snapshot.run.workspace.clone(),
            spec_path: snapshot.run.spec_path.clone(),
            is_ephemeral: snapshot.run.is_ephemeral,
            target_base: snapshot.run.target_base.clone(),
            target_base_commit: snapshot.run.target_base_commit.clone(),
            branch: snapshot.run.branch.clone(),
            worktree: snapshot.run.worktree.clone(),
            trace_id: snapshot.run.trace_id.clone(),
            created_at: obs.now_utc.clone(),
            spec: input.spec.clone(),
        },
        &target_swarm_ctx,
    )?;

    let mut existing_tasks: Vec<&GateNodeRecord> = snapshot
        .nodes
        .iter()
        .filter(|n| n.is_shard_root())
        .collect();
    // Process outer shards before nested shards so cancelling a removed outer shard
    // marks its nested subtree Cancelled before child shards are inspected.
    existing_tasks.sort_by_key(|n| ancestors(snapshot, n).count());
    let existing_task_refs: BTreeSet<&TaskRef> = existing_tasks
        .iter()
        .filter_map(|n| n.task_ref.as_ref())
        .collect();
    if input
        .spec
        .tasks
        .iter()
        .any(|t| !existing_task_refs.contains(&t.task_ref))
        && has_pre_task_tasks_fanout_artifact(snapshot)
    {
        return Err(AcddError::new(
            ErrorCode::PreTaskArtifactStale,
            "cannot add new tasks after pre-task root gate already recorded a 'tasks:' fan-out artifact",
        ).with_hint("run 'acdd reopen <pre_task_gate>' before syncing new tasks"));
    }

    let mut sync = SyncPlanBuilder::new(snapshot, &target, input.spec.tasks.is_empty());
    let target_first_tasks_seq = target
        .nodes
        .iter()
        .find(|n| is_swarm_container_node(&target, n))
        .map(|n| n.seq_order);

    let mut pre_task_added_ids = BTreeSet::new();

    // 1. Reconcile root gates/containers and `tasks#N` containers on `rebind_workflow`.
    if input.rebind_workflow {
        for node in &snapshot.nodes {
            if node.task_ref.is_some()
                || matches!(node.status, NodeStatus::Completed | NodeStatus::Cancelled)
            {
                continue;
            }
            let existing_is_swarm = is_swarm_container_node(snapshot, node);
            let semantic_target = || {
                target.nodes.iter().find(|t| {
                    t.task_ref.is_none()
                        && t.parent_id == node.parent_id
                        && t.gate_id == node.gate_id
                })
            };
            let matched_target = if node.node_id.starts_with("tasks#")
                && !node.gate_id.starts_with("tasks#")
            {
                semantic_target()
            } else {
                sync.target_by_id
                    .get(node.node_id.as_str())
                    .copied()
                    .or_else(|| {
                        semantic_target()
                            .filter(|t| existing_is_swarm || is_swarm_container_node(&target, t))
                    })
            };
            if let Some(t_node) = matched_target {
                if t_node.kind != node.kind
                    || is_swarm_container_node(&target, t_node) != existing_is_swarm
                {
                    return Err(AcddError::new(
                        ErrorCode::WorkflowSchemaInvalid,
                        format!(
                            "cannot rebind gate '{}' across node kind change ({} -> {})",
                            node.node_id, node.kind, t_node.kind
                        ),
                    ));
                }
                if is_target_precompleted_skip(t_node) {
                    return Err(rebind_active_subtree_err(format!(
                        "cannot rebind non-terminal node '{}' to pre-completed skip",
                        node.node_id
                    )));
                }
            }
            if existing_is_swarm {
                let zero_children = !snapshot
                    .nodes
                    .iter()
                    .any(|c| c.parent_id.as_deref() == Some(node.node_id.as_str()));
                if zero_children {
                    let old_def =
                        resolve_gate_def_in_snapshot(snapshot, current_profile, node).ok();
                    let new_def =
                        resolve_gate_def_in_snapshot(snapshot, effective_profile, node).ok();
                    let is_deferred = old_def.is_some_and(|g| is_deferred_swarm_def(node, g))
                        || new_def.is_some_and(|g| is_deferred_swarm_def(node, g))
                        || new_def.is_none();
                    if is_deferred && old_def != new_def {
                        return Err(rebind_active_subtree_err(format!(
                            "cannot rebind active 0-child deferred swarm container '{}'",
                            node.node_id
                        )));
                    }
                }
                continue;
            }
            match sync.target_by_id.get(node.node_id.as_str()) {
                Some(t_node) => {
                    if node.kind == NodeKind::Gate {
                        sync.acc.upsert(node, |patch| {
                            patch.scope = Some(t_node.scope.clone());
                            patch.invariants = Some(InvariantsState::default());
                        });
                    }
                }
                None => {
                    if !matches!(
                        sync.acc.effective_status(node),
                        NodeStatus::Completed | NodeStatus::Cancelled
                    ) {
                        cancel_subtree(
                            snapshot,
                            node,
                            &obs.now_utc,
                            &mut sync.acc,
                            &mut sync.claim_patches,
                        );
                    }
                }
            }
        }
        for t_node in &target.nodes {
            if t_node.task_ref.is_none()
                && !sync.existing_by_id.contains_key(t_node.node_id.as_str())
                && !has_completed_or_cancelled_ancestor(
                    snapshot,
                    &sync.target_by_id,
                    &sync.acc,
                    t_node.parent_id.as_deref(),
                )
            {
                if target_first_tasks_seq.is_some_and(|ts| t_node.seq_order < ts)
                    && !is_swarm_container_node(&target, t_node)
                {
                    pre_task_added_ids.insert(t_node.node_id.clone());
                }
                let mut inserted = t_node.clone();
                if !is_target_precompleted_skip(t_node) {
                    inserted.status = NodeStatus::Pending;
                }
                sync.added_nodes.push(inserted);
            }
        }
    }

    let pre_ok = if input.rebind_workflow {
        pre_task_added_ids.is_empty()
            && snapshot
                .nodes
                .iter()
                .filter(|n| is_pre_task_root_node(snapshot, n))
                .all(|n| {
                    matches!(
                        sync.acc.effective_status(n),
                        NodeStatus::Completed | NodeStatus::Cancelled
                    )
                })
    } else {
        pre_task_barrier_satisfied(snapshot)
    };

    // 2. Reconcile existing tasks (`INV-SYNC-COMPLETED-IMMUTABLE`: never mutate Completed/Cancelled).
    for existing_task in existing_tasks {
        sync.reconcile_existing_task(
            snapshot,
            current_profile,
            effective_profile,
            &target,
            obs,
            input.rebind_workflow,
            pre_ok,
            existing_task,
        )?;
    }

    // 3. Instantiate newly added `spec.tasks` shards from `target` (plus missing `tasks#N` containers).
    for t_task in target.nodes.iter().filter(|n| n.is_shard_root()) {
        let Some(ref tref) = t_task.task_ref else {
            continue;
        };
        if existing_task_refs.contains(tref)
            || !input.spec.tasks.iter().any(|t| &t.task_ref == tref)
        {
            continue;
        }
        sync.instantiate_new_task(snapshot, effective_profile, &target, obs, pre_ok, t_task);
    }

    // 4. Reconcile root-level readiness when `rebind_workflow == true`.
    if input.rebind_workflow {
        reconcile_root_readiness(
            snapshot,
            effective_profile,
            &target,
            target_first_tasks_seq,
            &mut sync.acc,
            &mut sync.added_nodes,
            pre_ok,
        );
        for node in &snapshot.nodes {
            if node.task_ref.is_none()
                && node.kind == NodeKind::Container
                && is_swarm_container_node(snapshot, node)
                && node.status == NodeStatus::Pending
                && !snapshot
                    .nodes
                    .iter()
                    .chain(sync.added_nodes.iter())
                    .any(|c| c.parent_id.as_deref() == Some(node.node_id.as_str()))
            {
                let promoted_in_acc = sync.acc.effective_status(node) == NodeStatus::Ready;
                let root_next_ready = node.parent_id.is_none()
                    && pre_ok
                    && !snapshot.nodes.iter().any(|earlier| {
                        earlier.parent_id.is_none()
                            && earlier.seq_order < node.seq_order
                            && !matches!(
                                sync.acc.effective_status(earlier),
                                NodeStatus::Completed | NodeStatus::Cancelled
                            )
                    });
                if promoted_in_acc || root_next_ready {
                    return Err(rebind_active_subtree_err(format!(
                        "cannot promote 0-child deferred swarm container '{}' during rebind",
                        node.node_id
                    )));
                }
            }
        }
    }

    // 5. Maintain canonical `seq_order` whenever workflow rebound or new nodes were added.
    let seq_order_updates = if input.rebind_workflow || !sync.added_nodes.is_empty() {
        compute_reconciled_seq_order(snapshot, &target, &mut sync.added_nodes)
    } else {
        Vec::new()
    };

    let watch_vec: Vec<&str> = sync.acc.watch_ids.iter().copied().collect();
    let preconditions = build_preconditions(snapshot, &watch_vec, None);
    Ok(SyncPlan {
        transition: TransitionPlan {
            preconditions,
            bump_run_generation: true,
            new_run_status: None,
            new_root_cycle_count: None,
            completed_at: None,
            node_patches: sync.acc.patches,
            dependency_patches: Vec::new(),
            claim_patches: sync.claim_patches,
            new_artifacts: Vec::new(),
            new_blackboard: Vec::new(),
            blackboard_patches: Vec::new(),
            new_subtasks: sync.new_subtasks,
            significant_transition: true,
        },
        added_nodes: sync.added_nodes,
        added_dependencies: sync.added_dependencies,
        removed_dependencies: sync.removed_dependencies,
        seq_order_updates,
        spec_digest: input.spec.spec_digest.clone(),
    })
}

fn has_pre_task_tasks_fanout_artifact(snapshot: &RunGraphSnapshot) -> bool {
    let completed_pre: BTreeMap<&str, u32> = snapshot
        .nodes
        .iter()
        .filter(|n| is_pre_task_root_node(snapshot, n) && n.status == NodeStatus::Completed)
        .map(|n| (n.node_id.as_str(), n.claim_revision))
        .collect();
    !completed_pre.is_empty()
        && snapshot.artifacts.iter().any(|art| {
            completed_pre
                .get(art.node_id.as_str())
                .is_some_and(|&node_rev| {
                    matches!(art.kind, ArtifactKind::Proof | ArtifactKind::Receipt)
                        && (node_rev == 0 || art.claim_revision >= node_rev)
                        && serde_json::from_str::<Value>(&art.payload_json)
                            .ok()
                            .as_ref()
                            .and_then(|v| v.as_object())
                            .and_then(|obj| obj.get("tasks"))
                            .and_then(Value::as_object)
                            .is_some_and(|tasks| {
                                !tasks.is_empty() && tasks.keys().all(|k| !k.trim().is_empty())
                            })
                })
        })
}
