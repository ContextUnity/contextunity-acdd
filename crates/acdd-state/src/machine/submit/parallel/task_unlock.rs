//! Eligible task unlocking, shard-root closure, and post-pre-barrier activation.

use super::helpers::{activate_node_and_parallel_children, activate_pass_chain};
use crate::machine::graph::{is_swarm_container_node, resolve_gate_def_in_snapshot};
use crate::machine::inputs::{MachineProfileInput, SubmitInput};
use crate::machine::submit::eval_ctx::{EvalCtx, TransitionSink};
use crate::machine::tree::gate_def::validate_shard_subtasks_complete;
use crate::machine::tree::patch::{
    effective_node_status, is_precompleted_skip, is_terminal_eff, upsert_patch,
};
use crate::types::{
    ArtifactKind, GateArtifactRecord, GateNodeRecord, NodeKind, NodeStatus, NodeStatusPatch,
    RunGraphSnapshot, TransitionPlan, ValidatedObservations,
};
use acdd_core::contracts::ids::TreeOid;
use acdd_core::errors::{AcddError, ErrorCode};
use serde_json::json;

fn count_active_shards_by_container<'a>(
    snapshot: &'a RunGraphSnapshot,
    task_statuses: &std::collections::BTreeMap<&acdd_core::contracts::ids::TaskRef, NodeStatus>,
) -> std::collections::BTreeMap<&'a str, usize> {
    let mut active_by_container = std::collections::BTreeMap::new();
    for n in &snapshot.nodes {
        let Some(ref pid) = n.parent_id else {
            continue;
        };
        if !n.is_shard_root() {
            continue;
        }
        let effective = n
            .task_ref
            .as_ref()
            .and_then(|tr| task_statuses.get(tr).copied())
            .unwrap_or(n.status);
        if matches!(effective, NodeStatus::Ready | NodeStatus::InProgress) {
            *active_by_container.entry(pid.as_str()).or_insert(0) += 1;
        }
    }
    active_by_container
}

fn try_reserve_swarm_slot<'a>(
    snapshot: &'a RunGraphSnapshot,
    profile: &MachineProfileInput,
    node_patches: &[NodeStatusPatch],
    task_node: &'a GateNodeRecord,
    active_by_container: &mut std::collections::BTreeMap<&'a str, usize>,
) -> Result<bool, AcddError> {
    let Some(ref pid) = task_node.parent_id else {
        return Ok(true);
    };
    let Some(parent_container) = snapshot.nodes.iter().find(|c| &c.node_id == pid) else {
        return Err(AcddError::new(
            ErrorCode::WorkflowSchemaInvalid,
            format!(
                "missing swarm parent container '{pid}' for task '{}'",
                task_node.node_id
            ),
        ));
    };
    if effective_node_status(snapshot, node_patches, parent_container.node_id.as_str())
        == Some(NodeStatus::Pending)
    {
        return Ok(false);
    }
    let max_conc = resolve_gate_def_in_snapshot(snapshot, profile, parent_container)?
        .swarm
        .as_ref()
        .and_then(|sw| sw.max_concurrency);
    if let Some(limit) = max_conc {
        let active = active_by_container.get(pid.as_str()).copied().unwrap_or(0);
        if active >= limit {
            return Ok(false);
        }
        *active_by_container.entry(pid.as_str()).or_insert(0) += 1;
    }
    Ok(true)
}

fn activate_first_task_gate<'a>(
    snapshot: &'a RunGraphSnapshot,
    profile: &MachineProfileInput,
    task_node: &GateNodeRecord,
    watch_ids: &mut Vec<&'a str>,
    plan: &mut TransitionPlan,
) -> Result<(), AcddError> {
    let Some(first_gate) = snapshot
        .nodes
        .iter()
        .filter(|n| n.parent_id.as_ref().map(|p| p.as_str()) == Some(task_node.node_id.as_str()))
        .min_by_key(|n| n.seq_order)
    else {
        return Ok(());
    };
    let skip = is_precompleted_skip(snapshot, &plan.node_patches, first_gate);
    let need_chain = skip
        || (effective_node_status(snapshot, &plan.node_patches, first_gate.node_id.as_str())
            == Some(NodeStatus::Pending)
            && !activate_node_and_parallel_children(
                snapshot, profile, first_gate, watch_ids, plan,
            )?);
    if need_chain {
        let first_pass = resolve_gate_def_in_snapshot(snapshot, profile, first_gate)?
            .pass
            .as_deref();
        activate_pass_chain(snapshot, profile, first_gate, first_pass, watch_ids, plan)?;
    }
    Ok(())
}

fn unlock_eligible_pending_tasks<'a>(
    snapshot: &'a RunGraphSnapshot,
    profile: &MachineProfileInput,
    task_statuses: &std::collections::BTreeMap<&acdd_core::contracts::ids::TaskRef, NodeStatus>,
    obs: &ValidatedObservations,
    watch_ids: &mut Vec<&'a str>,
    plan: &mut TransitionPlan,
) -> Result<(), AcddError> {
    let mut active_by_container = count_active_shards_by_container(snapshot, task_statuses);

    for task_node in &snapshot.nodes {
        if !task_node.is_shard_root()
            || effective_node_status(snapshot, &plan.node_patches, task_node.node_id.as_str())
                != Some(NodeStatus::Pending)
        {
            continue;
        }
        let Some(ref tref) = task_node.task_ref else {
            continue;
        };
        let all_deps_ok = snapshot
            .dependencies
            .iter()
            .filter(|d| &d.task_ref == tref)
            .all(|dep| {
                crate::machine::schedule::is_dep_satisfied_against_statuses(
                    &snapshot.run.run_id,
                    dep,
                    |ref_id| task_statuses.get(ref_id).copied() == Some(NodeStatus::Completed),
                    obs,
                )
            });
        if !all_deps_ok
            || !try_reserve_swarm_slot(
                snapshot,
                profile,
                &plan.node_patches,
                task_node,
                &mut active_by_container,
            )?
        {
            continue;
        }

        watch_ids.push(task_node.node_id.as_str());
        plan.push_node_patch(NodeStatusPatch::status_only(
            task_node.node_id.as_str(),
            NodeStatus::Ready,
        ));
        activate_first_task_gate(snapshot, profile, task_node, watch_ids, plan)?;
    }
    Ok(())
}

fn collect_task_statuses<'a>(
    snapshot: &'a RunGraphSnapshot,
    node_patches: &[NodeStatusPatch],
    just_completed: Option<&acdd_core::contracts::ids::TaskRef>,
) -> std::collections::BTreeMap<&'a acdd_core::contracts::ids::TaskRef, NodeStatus> {
    snapshot
        .nodes
        .iter()
        .filter(|n| n.is_shard_root())
        .filter_map(|n| {
            n.task_ref.as_ref().map(|tr| {
                let st = if just_completed == Some(tr) {
                    NodeStatus::Completed
                } else {
                    effective_node_status(snapshot, node_patches, n.node_id.as_str())
                        .unwrap_or(n.status)
                };
                (tr, st)
            })
        })
        .collect()
}

pub(crate) fn unblock_newly_ready_tasks<'a>(
    snapshot: &'a RunGraphSnapshot,
    profile: &MachineProfileInput,
    just_completed: Option<&acdd_core::contracts::ids::TaskRef>,
    obs: &ValidatedObservations,
    watch_ids: &mut Vec<&'a str>,
    plan: &mut TransitionPlan,
) -> Result<(), AcddError> {
    let task_statuses = collect_task_statuses(snapshot, &plan.node_patches, just_completed);
    unlock_eligible_pending_tasks(snapshot, profile, &task_statuses, obs, watch_ids, plan)
}

pub(in crate::machine::submit) fn activate_tasks_after_pre_barrier<'a>(
    snapshot: &'a RunGraphSnapshot,
    profile: &MachineProfileInput,
    obs: &ValidatedObservations,
    watch_ids: &mut Vec<&'a str>,
    plan: &mut TransitionPlan,
) -> Result<(), AcddError> {
    if let Some(block) = snapshot
        .nodes
        .iter()
        .filter(|b| {
            b.parent_id.is_none()
                && is_swarm_container_node(snapshot, b)
                && b.status == NodeStatus::Pending
        })
        .min_by_key(|b| b.seq_order)
    {
        watch_ids.push(block.node_id.as_str());
        plan.push_node_patch(NodeStatusPatch::status_only(
            block.node_id.as_str(),
            NodeStatus::Ready,
        ));
    }
    unblock_newly_ready_tasks(snapshot, profile, None, obs, watch_ids, plan)
}

pub(in crate::machine::submit) fn make_gate_artifact<T: serde::Serialize>(
    snapshot: &RunGraphSnapshot,
    node: &GateNodeRecord,
    kind: ArtifactKind,
    payload: &T,
    input: &SubmitInput,
    obs: &ValidatedObservations,
    label: &str,
) -> Result<GateArtifactRecord, AcddError> {
    Ok(GateArtifactRecord {
        run_id: snapshot.run.run_id.clone(),
        node_id: node.node_id.clone(),
        claim_revision: node.claim_revision,
        kind,
        payload_json: serde_json::to_string(payload).map_err(|err| {
            AcddError::new(
                ErrorCode::WorkflowSchemaInvalid,
                format!("failed to serialize {label}: {err}"),
            )
        })?,
        snapshot_commit: input.snapshot_commit.clone(),
        created_at: obs.now_utc.clone(),
    })
}

pub(in crate::machine::submit) fn close_shard_root<'a>(
    ctx: EvalCtx<'a>,
    trigger_node: &'a GateNodeRecord,
    shard_root: &'a GateNodeRecord,
    current_tree: &TreeOid,
    receipt_input: Option<&SubmitInput>,
    sink: &mut TransitionSink<'_, 'a>,
) -> Result<(), AcddError> {
    let EvalCtx {
        snapshot,
        profile,
        obs,
        ..
    } = ctx;
    let (watch_ids, transition) = sink.split();
    if is_terminal_eff(
        snapshot,
        &transition.node_patches,
        shard_root.node_id.as_str(),
    ) {
        return Ok(());
    }
    let task_ref = shard_root.task_ref.as_ref().ok_or_else(|| {
        AcddError::new(
            ErrorCode::WorkflowSchemaInvalid,
            format!("shard container '{}' missing task_ref", shard_root.node_id),
        )
    })?;
    watch_ids.push(shard_root.node_id.as_str());

    validate_shard_subtasks_complete(
        task_ref,
        snapshot
            .subtasks
            .iter()
            .filter(|s| s.node_id == shard_root.node_id),
    )?;

    let mut task_patch =
        NodeStatusPatch::status_only(shard_root.node_id.as_str(), NodeStatus::Completed);
    // Preserve the latest real accepted_tree from the shard root or a completed gate
    // in the shard when the closing gate itself uses `save: none` (`StateOnly`).
    let effective_accepted_tree =
        match crate::types::CandidateTree::from_tree_oid(Some(current_tree)) {
            crate::types::CandidateTree::Tree(t) => t,
            crate::types::CandidateTree::StateOnly => {
                crate::types::CandidateTree::from_tree_oid(shard_root.accepted_tree.as_ref())
                    .as_tree_oid()
                    .cloned()
                    .or_else(|| {
                        snapshot
                            .nodes
                            .iter()
                            .filter(|n| {
                                n.kind == NodeKind::Gate
                                    && n.task_ref.as_ref() == Some(task_ref)
                                    && n.status == NodeStatus::Completed
                            })
                            .filter_map(|n| {
                                crate::types::CandidateTree::from_tree_oid(n.accepted_tree.as_ref())
                                    .as_tree_oid()
                                    .cloned()
                            })
                            .next_back()
                    })
                    .unwrap_or_else(|| current_tree.clone())
            }
        };
    task_patch.accepted_tree = crate::types::PatchField::Set(effective_accepted_tree);
    let mut inv = shard_root.invariants.clone();
    if let Some(input) = receipt_input {
        for v in &input.verified_invariants {
            if !inv.verified.contains(v) {
                inv.verified.push(v.clone());
            }
        }
    }
    task_patch.invariants = Some(inv.clone());
    upsert_patch(
        watch_ids,
        transition,
        shard_root.node_id.as_str(),
        task_patch,
        None,
    );

    for sibling in &snapshot.nodes {
        if sibling.task_ref.as_ref() == Some(task_ref)
            && !sibling.is_shard_root()
            && sibling.node_id != trigger_node.node_id
            && effective_node_status(snapshot, &transition.node_patches, sibling.node_id.as_str())
                == Some(NodeStatus::Pending)
        {
            upsert_patch(
                watch_ids,
                transition,
                sibling.node_id.as_str(),
                NodeStatusPatch::status_only(sibling.node_id.as_str(), NodeStatus::Cancelled),
                Some(NodeStatus::Cancelled),
            );
        }
    }

    transition.set_dependency_satisfied(task_ref, true);

    if let Some(input) = receipt_input {
        let receipt_payload = json!({
            "run_id": snapshot.run.run_id.as_str(),
            "node_cursor": input.node_cursor.to_string(),
            "gate_id": trigger_node.gate_id,
            "worker_id": input.worker_id.as_str(),
            "claim_revision": trigger_node.claim_revision,
            "contract_revision": trigger_node.contract_revision,
            "candidate_tree": current_tree.as_str(),
            "committed_oid": input.snapshot_commit.as_ref().map(|c| c.as_str()),
            "accepted_at": obs.now_utc,
            "rollup": {
                "verified_invariants": inv,
                "review_summary": input.summary,
            }
        });
        transition.push_artifact(make_gate_artifact(
            snapshot,
            trigger_node,
            ArtifactKind::Receipt,
            &receipt_payload,
            input,
            obs,
            "task receipt",
        )?);
    }

    unblock_newly_ready_tasks(
        snapshot,
        profile,
        Some(task_ref),
        obs,
        watch_ids,
        transition,
    )
}
