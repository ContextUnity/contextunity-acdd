//! Pure DAG readiness, pre/post-task barriers, `in_place` single-active constraints,
//! non-overlapping scope checks, and topological wave scheduling.

use crate::machine::gate::membrane::claimed_unfinished_mutating_scopes;
use crate::machine::graph::{
    container_scope, has_settled_ancestor, is_post_task_root_node, is_pre_task_root_node,
    resolve_gate_def_in_snapshot, shares_parallel_ancestor,
};
use crate::machine::inputs::{decode_machine_profile_from_run_with_specs, MachineProfileInput};
use crate::types::{
    GateNodeRecord, IsolationMode, NodeKind, NodeStatus, RunGraphSnapshot, ValidatedObservations,
};
use acdd_core::contracts::ids::TaskRef;
use acdd_core::errors::{AcddError, ErrorCode};
use acdd_core::path_policy::scopes_overlap;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

/// Pure scheduling report produced for a `RunGraphSnapshot`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ScheduleReport {
    /// Whether all pre-task root gates/containers are `Completed` or `Cancelled`.
    pub pre_task_satisfied: bool,
    /// Whether every non-cancelled task in the run has reached `Completed`.
    pub all_tasks_completed: bool,
    /// Reason post-task root gates cannot yet run (`TASK_NOT_INTEGRATED`), if any.
    pub post_task_blocked_reason: Option<ErrorCode>,
    /// Root gate node IDs currently ready to claim/execute.
    pub ready_root_nodes: Vec<String>,
    /// Task references immediately eligible to start without scope or dependency conflicts.
    pub ready_tasks: Vec<TaskRef>,
    /// Topological execution waves for remaining unfinished tasks.
    pub waves: Vec<Vec<TaskRef>>,
}

/// Return `true` if any node in the run is currently `InProgress`.
pub(crate) fn has_any_in_progress_node(snapshot: &RunGraphSnapshot) -> bool {
    snapshot.nodes.iter().any(|n| {
        (n.kind != NodeKind::Container || n.is_shard_root()) && n.status == NodeStatus::InProgress
    })
}

/// Return `true` if `dep` is satisfied given live in-run completion status and external observations.
///
/// For intra-run dependencies, the live in-run task status is authoritative so stale `dep.satisfied`
/// rows never make a downstream task claimable while its producer is non-`Completed`.
pub(crate) fn is_dep_satisfied_against_statuses(
    run_id: &acdd_core::contracts::ids::RunId,
    dep: &crate::types::TaskDependencyRecord,
    is_intra_run_completed: impl FnOnce(&TaskRef) -> bool,
    obs: &ValidatedObservations,
) -> bool {
    if &dep.depends_on_run_id == run_id {
        dep.depends_on_ref
            .task_ref()
            .is_some_and(is_intra_run_completed)
    } else {
        (dep.satisfied && !obs.external_deps_authoritative)
            || obs.external_satisfied_deps.iter().any(|(ws, rid, tref)| {
                ws == &dep.depends_on_workspace
                    && rid == &dep.depends_on_run_id
                    && tref == &dep.depends_on_ref
            })
    }
}

/// Return `true` if all dependencies for `task_ref` are satisfied.
pub fn task_dependencies_satisfied(
    snapshot: &RunGraphSnapshot,
    task_ref: &TaskRef,
    obs: &ValidatedObservations,
) -> bool {
    let task_status_map: BTreeMap<&TaskRef, NodeStatus> = snapshot
        .nodes
        .iter()
        .filter(|n| n.is_shard_root())
        .filter_map(|n| n.task_ref.as_ref().map(|r| (r, n.status)))
        .collect();

    snapshot
        .dependencies
        .iter()
        .filter(|d| &d.task_ref == task_ref)
        .all(|dep| {
            is_dep_satisfied_against_statuses(
                &snapshot.run.run_id,
                dep,
                |ref_id| task_status_map.get(ref_id).copied() == Some(NodeStatus::Completed),
                obs,
            )
        })
}

/// Return `true` if all pre-task root gates/containers are `Completed` or `Cancelled`.
pub(crate) fn pre_task_barrier_satisfied(snapshot: &RunGraphSnapshot) -> bool {
    snapshot
        .nodes
        .iter()
        .filter(|n| is_pre_task_root_node(snapshot, n))
        .all(|n| matches!(n.status, NodeStatus::Completed | NodeStatus::Cancelled))
}

/// Return `true` if every non-cancelled task in the run has `status == Completed`.
pub(crate) fn all_non_cancelled_tasks_completed(snapshot: &RunGraphSnapshot) -> bool {
    snapshot
        .nodes
        .iter()
        .filter(|n| n.is_shard_root() && n.status != NodeStatus::Cancelled)
        .all(|n| n.status == NodeStatus::Completed)
}

/// Enforce the post-task integration completeness barrier (`TASK_NOT_INTEGRATED`).
pub fn check_post_task_integration_barrier(
    snapshot: &RunGraphSnapshot,
    obs: &ValidatedObservations,
) -> Result<(), AcddError> {
    if !all_non_cancelled_tasks_completed(snapshot) {
        return Err(AcddError::new(
            ErrorCode::GateVerificationFailed,
            "cannot run post-task root gates before all non-cancelled tasks are completed",
        ));
    }
    if snapshot.run.isolation == IsolationMode::Worktree && !obs.unintegrated_tasks.is_empty() {
        let missing: Vec<&str> = obs.unintegrated_tasks.iter().map(TaskRef::as_str).collect();
        return Err(AcddError::new(
            ErrorCode::TaskNotIntegrated,
            format!(
                "completed task deltas missing from run worktree: {}",
                missing.join(", ")
            ),
        ));
    }
    Ok(())
}

/// Compute ready nodes, post-task barrier status, and topological execution waves using live
/// `spec_collections` to expand `specs.<name>` references in persisted `runs.profile_json`.
pub fn compute_schedule_with_specs(
    snapshot: &RunGraphSnapshot,
    obs: &ValidatedObservations,
    spec_collections: Option<&BTreeMap<String, acdd_core::config::SpecConfig>>,
) -> Result<ScheduleReport, AcddError> {
    let decoded = decode_machine_profile_from_run_with_specs(&snapshot.run, spec_collections)?;
    compute_schedule_with_profile(snapshot, decoded.as_ref(), obs)
}

fn has_parallel_active_in_place(
    snapshot: &RunGraphSnapshot,
    profile: Option<&MachineProfileInput>,
    node: &GateNodeRecord,
    block_on_missing: bool,
) -> Result<bool, AcddError> {
    let mut saw_blocker = false;
    for other in &snapshot.nodes {
        if other.node_id == node.node_id
            || other.status != NodeStatus::InProgress
            || (block_on_missing && other.kind == NodeKind::Container && !other.is_shard_root())
        {
            continue;
        }
        let shared = match profile {
            Some(p) => shares_parallel_ancestor(snapshot, p, node, other)?,
            None => false,
        };
        if !block_on_missing && shared {
            return Ok(true);
        }
        if block_on_missing && !shared {
            saw_blocker = true;
            break;
        }
    }
    Ok(saw_blocker)
}

fn collect_ready_root_nodes(
    snapshot: &RunGraphSnapshot,
    profile: Option<&MachineProfileInput>,
    post_task_ready: bool,
    any_active_in_place: bool,
) -> Result<Vec<String>, AcddError> {
    let mut ready_root_nodes = Vec::new();
    for node in &snapshot.nodes {
        if node.kind != NodeKind::Gate
            || node.task_ref.is_some()
            || node.status != NodeStatus::Ready
            || has_settled_ancestor(snapshot, node)
        {
            continue;
        }
        if is_post_task_root_node(snapshot, node) && !post_task_ready {
            continue;
        }
        if !any_active_in_place || has_parallel_active_in_place(snapshot, profile, node, false)? {
            ready_root_nodes.push(node.node_id.as_str().to_owned());
        }
    }
    Ok(ready_root_nodes)
}

/// Compute ready nodes, post-task barrier status, and topological execution waves
/// using an already-decoded [`MachineProfileInput`] when available.
pub(crate) fn compute_schedule_with_profile(
    snapshot: &RunGraphSnapshot,
    profile: Option<&MachineProfileInput>,
    obs: &ValidatedObservations,
) -> Result<ScheduleReport, AcddError> {
    let pre_task_satisfied = pre_task_barrier_satisfied(snapshot);
    let all_tasks_completed = all_non_cancelled_tasks_completed(snapshot);
    let post_task_blocked_reason = if all_tasks_completed
        && snapshot.run.isolation == IsolationMode::Worktree
        && !obs.unintegrated_tasks.is_empty()
    {
        Some(ErrorCode::TaskNotIntegrated)
    } else {
        None
    };

    let any_active_in_place =
        snapshot.run.isolation == IsolationMode::InPlace && has_any_in_progress_node(snapshot);
    let post_task_ready = all_tasks_completed && post_task_blocked_reason.is_none();
    let ready_root_nodes =
        collect_ready_root_nodes(snapshot, profile, post_task_ready, any_active_in_place)?;

    let task_nodes: Vec<&GateNodeRecord> = snapshot
        .nodes
        .iter()
        .filter(|n| n.is_shard_root())
        .collect();

    let claimed_scopes = claimed_unfinished_mutating_scopes(snapshot, profile)?;

    let mut ready_tasks = Vec::new();
    for task_node in &task_nodes {
        let Some(ref task_ref) = task_node.task_ref else {
            continue;
        };
        let deps_satisfied = task_dependencies_satisfied(snapshot, task_ref, obs);
        if is_task_schedule_eligible(
            snapshot,
            profile,
            task_node,
            &claimed_scopes,
            deps_satisfied,
        )? {
            ready_tasks.push(task_ref.clone());
        }
    }

    let waves = compute_task_waves(snapshot, &task_nodes, obs, &claimed_scopes)?;

    Ok(ScheduleReport {
        pre_task_satisfied,
        all_tasks_completed,
        post_task_blocked_reason,
        ready_root_nodes,
        ready_tasks,
        waves,
    })
}

/// Canonical schedule-eligibility check for a task node in an active run graph.
pub(crate) fn is_task_schedule_eligible(
    snapshot: &RunGraphSnapshot,
    profile: Option<&MachineProfileInput>,
    task_node: &GateNodeRecord,
    claimed_unfinished: &[(TaskRef, Vec<String>)],
    deps_satisfied: bool,
) -> Result<bool, AcddError> {
    if !pre_task_barrier_satisfied(snapshot) {
        return Ok(false);
    }
    if snapshot.run.isolation == IsolationMode::InPlace
        && has_parallel_active_in_place(snapshot, profile, task_node, true)?
    {
        return Ok(false);
    }
    if !matches!(task_node.status, NodeStatus::Ready | NodeStatus::Pending) {
        return Ok(false);
    }
    let Some(ref task_ref) = task_node.task_ref else {
        return Ok(false);
    };
    if !deps_satisfied {
        return Ok(false);
    }
    if !task_next_ready_gate_is_mutating(snapshot, profile, task_node)? {
        return Ok(true);
    }
    let my_scope = container_scope(snapshot, task_node);
    Ok(!claimed_unfinished.iter().any(|(other_ref, other_scope)| {
        if other_ref == task_ref {
            return false;
        }
        let distinct_worktree = snapshot
            .nodes
            .iter()
            .find(|n| n.is_shard_root() && n.task_ref.as_ref() == Some(other_ref))
            .is_some_and(|other_node| {
                crate::machine::gate::membrane::tasks_have_distinct_worktrees(
                    snapshot, task_node, None, other_node,
                )
            });
        !distinct_worktree && scopes_overlap(&my_scope, other_scope)
    }))
}

fn task_next_ready_gate_is_mutating(
    snapshot: &RunGraphSnapshot,
    profile: Option<&MachineProfileInput>,
    task_node: &GateNodeRecord,
) -> Result<bool, AcddError> {
    let Some(profile) = profile else {
        return Ok(true);
    };
    let mut ready_gates = snapshot
        .nodes
        .iter()
        .filter(|n| {
            n.kind == NodeKind::Gate
                && n.task_ref == task_node.task_ref
                && n.status == NodeStatus::Ready
        })
        .peekable();
    let iter: Box<dyn Iterator<Item = &GateNodeRecord>> = if ready_gates.peek().is_some() {
        Box::new(ready_gates)
    } else {
        Box::new(snapshot.nodes.iter().filter(|n| {
            n.kind == NodeKind::Gate
                && n.task_ref == task_node.task_ref
                && n.status != NodeStatus::Cancelled
        }))
    };
    for gate_node in iter {
        if resolve_gate_def_in_snapshot(snapshot, profile, gate_node)?.save
            != crate::workflow::SavePolicy::None
        {
            return Ok(true);
        }
    }
    Ok(false)
}

fn collect_wave_eligible_tasks(
    snapshot: &RunGraphSnapshot,
    remaining: &BTreeMap<TaskRef, &GateNodeRecord>,
    completed: &BTreeSet<TaskRef>,
    obs: &ValidatedObservations,
) -> Vec<TaskRef> {
    remaining
        .keys()
        .filter(|tref| {
            snapshot
                .dependencies
                .iter()
                .filter(|d| &d.task_ref == *tref)
                .all(|dep| {
                    is_dep_satisfied_against_statuses(
                        &snapshot.run.run_id,
                        dep,
                        |ref_id| completed.contains(ref_id),
                        obs,
                    )
                })
        })
        .cloned()
        .collect()
}

fn has_blocked_external_dep(
    snapshot: &RunGraphSnapshot,
    remaining: &BTreeMap<TaskRef, &GateNodeRecord>,
    completed: &BTreeSet<TaskRef>,
    obs: &ValidatedObservations,
) -> bool {
    remaining.keys().any(|tref| {
        snapshot.dependencies.iter().any(|dep| {
            &dep.task_ref == tref
                && dep.depends_on_run_id != snapshot.run.run_id
                && !is_dep_satisfied_against_statuses(
                    &snapshot.run.run_id,
                    dep,
                    |ref_id| completed.contains(ref_id),
                    obs,
                )
        })
    })
}

fn select_conflict_free_wave(
    isolation: IsolationMode,
    eligible: Vec<TaskRef>,
    scope_map: &BTreeMap<TaskRef, Vec<String>>,
    claimed_unfinished_scopes: &[(TaskRef, Vec<String>)],
    wave_index: usize,
) -> Vec<TaskRef> {
    let mut wave: Vec<TaskRef> = Vec::new();
    let mut wave_scopes: Vec<Vec<String>> = Vec::new();

    for tref in eligible {
        if isolation == IsolationMode::InPlace && !wave.is_empty() {
            break;
        }
        let my_scope = scope_map.get(&tref).cloned().unwrap_or_default();
        if wave_index == 0
            && claimed_unfinished_scopes
                .iter()
                .any(|(ct, cscope)| ct != &tref && scopes_overlap(&my_scope, cscope))
        {
            continue;
        }
        if !wave_scopes.iter().any(|ws| scopes_overlap(&my_scope, ws)) {
            wave.push(tref);
            wave_scopes.push(my_scope);
        }
    }
    wave
}

fn compute_task_waves(
    snapshot: &RunGraphSnapshot,
    task_nodes: &[&GateNodeRecord],
    obs: &ValidatedObservations,
    claimed_unfinished_scopes: &[(TaskRef, Vec<String>)],
) -> Result<Vec<Vec<TaskRef>>, AcddError> {
    let mut remaining: BTreeMap<TaskRef, &GateNodeRecord> = BTreeMap::new();
    let mut completed: BTreeSet<TaskRef> = BTreeSet::new();

    for &node in task_nodes {
        let Some(ref tref) = node.task_ref else {
            continue;
        };
        match node.status {
            NodeStatus::Completed => {
                completed.insert(tref.clone());
            }
            NodeStatus::Cancelled => {}
            _ => {
                remaining.insert(tref.clone(), node);
            }
        }
    }

    let scope_map: BTreeMap<TaskRef, Vec<String>> = remaining
        .iter()
        .map(|(tref, node)| (tref.clone(), container_scope(snapshot, node)))
        .collect();

    let mut waves: Vec<Vec<TaskRef>> = Vec::new();
    let mut wave_index = 0usize;

    while !remaining.is_empty() {
        let mut eligible = collect_wave_eligible_tasks(snapshot, &remaining, &completed, obs);
        if eligible.is_empty() {
            if has_blocked_external_dep(snapshot, &remaining, &completed, obs) {
                break;
            }
            return Err(AcddError::new(
                ErrorCode::WorkflowSchemaInvalid,
                "remaining tasks have unsatisfied or cyclic dependencies",
            ));
        }

        // Prioritize already-claimed unfinished tasks in the first wave so scope barriers
        // do not starve active work.
        eligible.sort_by_key(|tref| {
            let is_claimed = claimed_unfinished_scopes.iter().any(|(ct, _)| ct == tref);
            (!is_claimed, tref.clone())
        });

        let wave = select_conflict_free_wave(
            snapshot.run.isolation,
            eligible,
            &scope_map,
            claimed_unfinished_scopes,
            wave_index,
        );
        if wave.is_empty() {
            return Err(AcddError::new(
                ErrorCode::TaskScopeConflict,
                "eligible tasks are all blocked by overlapping active task scopes",
            ));
        }

        for tref in &wave {
            remaining.remove(tref);
            completed.insert(tref.clone());
        }
        waves.push(wave);
        wave_index += 1;
    }

    Ok(waves)
}
