//! Pure `sync` and `sync --rebind-workflow` planning built on canonical [`build_initial_run_graph`].

mod patch;
mod readiness;
mod tasks;

use patch::{cancel_node, has_completed_or_cancelled_ancestor};
use readiness::{compute_reconciled_seq_order, reconcile_root_readiness};
use tasks::SyncPlanBuilder;

use crate::machine::graph::{
    build_initial_run_graph, build_preconditions, is_pre_task_root_node, is_swarm_container_node,
};
use crate::machine::inputs::{BuildGraphInput, MachineProfileInput, SyncInput, SyncPlan};
use crate::machine::schedule::pre_task_barrier_satisfied;
use crate::types::{
    ArtifactKind, GateNodeRecord, NodeKind, NodeStatus, RunGraphSnapshot, RunStatus,
    TransitionPlan, ValidatedObservations,
};
use acdd_core::errors::{AcddError, ErrorCode};
use acdd_core::ids::TaskRef;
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

    let target = build_initial_run_graph(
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
    )?;

    let existing_tasks: BTreeMap<TaskRef, &GateNodeRecord> = snapshot
        .nodes
        .iter()
        .filter(|n| n.kind == NodeKind::Task)
        .filter_map(|n| n.task_ref.as_ref().map(|tr| (tr.clone(), n)))
        .collect();
    if input
        .spec
        .tasks
        .iter()
        .any(|t| !existing_tasks.contains_key(&t.task_ref))
        && has_pre_task_tasks_fanout_artifact(snapshot)
    {
        return Err(AcddError::new(
            ErrorCode::PreTaskArtifactStale,
            "cannot add new tasks after pre-task root gate already recorded a 'tasks:' fan-out artifact",
        ).with_hint("run 'acdd reopen <pre_task_gate>' before syncing new tasks"));
    }

    let mut sync = SyncPlanBuilder::new(snapshot, &target);
    let target_first_tasks_seq = target
        .nodes
        .iter()
        .find(|n| is_swarm_container_node(&target, n))
        .map(|n| n.seq_order);

    let mut pre_task_added_ids = BTreeSet::new();

    // 1. Reconcile root gates/containers and `tasks#N` containers on `rebind_workflow`.
    if input.rebind_workflow {
        for node in &snapshot.nodes {
            if !matches!(node.kind, NodeKind::RootGate | NodeKind::Container)
                || is_swarm_container_node(snapshot, node)
                || matches!(node.status, NodeStatus::Completed | NodeStatus::Cancelled)
            {
                continue;
            }
            match sync.target_by_id.get(node.node_id.as_str()) {
                Some(t_node) if t_node.kind == node.kind => {
                    if node.kind == NodeKind::RootGate {
                        sync.acc.upsert(node, |patch| {
                            patch.scope = Some(t_node.scope.clone());
                            patch.invariants = Some(InvariantsState::default());
                        });
                    }
                }
                Some(t_node) => {
                    return Err(AcddError::new(
                        ErrorCode::WorkflowSchemaInvalid,
                        format!(
                            "cannot rebind gate '{}' across node kind change ({} -> {})",
                            node.node_id, node.kind, t_node.kind
                        ),
                    ))
                }
                None => cancel_node(
                    snapshot,
                    node,
                    &obs.now_utc,
                    &mut sync.acc,
                    &mut sync.claim_patches,
                    None,
                ),
            }
        }
        for t_node in &target.nodes {
            if matches!(t_node.kind, NodeKind::RootGate | NodeKind::Container)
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
                inserted.status = NodeStatus::Pending;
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
    {
        for (task_ref, existing_task) in &existing_tasks {
            let _ = task_ref;
            sync.reconcile_existing_task(
                snapshot,
                &target,
                obs,
                input.rebind_workflow,
                pre_ok,
                existing_task,
            );
        }

        // 3. Instantiate newly added tasks from `target` (plus missing `tasks#N` containers).
        for t_task in target.nodes.iter().filter(|n| n.kind == NodeKind::Task) {
            let Some(ref tref) = t_task.task_ref else {
                continue;
            };
            if existing_tasks.contains_key(tref) {
                continue;
            }
            let _ = tref;
            sync.instantiate_new_task(snapshot, &target, obs, pre_ok, t_task);
        }
    }

    // 4. Reconcile root-level readiness when `rebind_workflow == true`.
    if input.rebind_workflow {
        reconcile_root_readiness(
            snapshot,
            input.new_profile.as_ref().unwrap_or(current_profile),
            &target,
            target_first_tasks_seq,
            &mut sync.acc,
            &mut sync.added_nodes,
            pre_ok,
        );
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
