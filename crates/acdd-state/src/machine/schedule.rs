//! Pure DAG readiness, pre/post-task barriers, `in_place` single-active constraints,
//! non-overlapping scope checks, and topological wave scheduling.

use crate::machine::graph::{
    container_scope, is_post_task_root_node, is_pre_task_root_node, resolve_gate_def_in_snapshot,
    shares_parallel_ancestor,
};
use crate::machine::inputs::{to_machine_profile, MachineProfileInput};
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

/// Return `true` if a task has already been claimed (`claim_revision >= 1` on task or any child gate)
/// and has not yet reached a terminal or cascade-stale state (`Completed`, `Cancelled`, or `Stale`).
pub(crate) fn is_task_claimed_unfinished(
    snapshot: &RunGraphSnapshot,
    task_node: &GateNodeRecord,
) -> bool {
    if matches!(
        task_node.status,
        NodeStatus::Completed | NodeStatus::Cancelled | NodeStatus::Stale
    ) {
        return false;
    }
    if task_node.claim_revision >= 1 || task_node.status == NodeStatus::InProgress {
        return true;
    }
    snapshot.nodes.iter().any(|n| {
        n.parent_id.as_deref() == Some(task_node.node_id.as_str())
            && (n.claim_revision >= 1 || n.status == NodeStatus::InProgress)
    })
}

/// Which other tasks a candidate scope is checked against.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ScopeContention {
    /// Claim-time scheduling: already-claimed unfinished tasks, bypassed when both tasks are
    /// `Worktree`-isolated and resolve to concrete, distinct canonical worktree paths.
    ClaimedUnfinished,
    /// `extend_scope` reservation: every non-terminal (not `Completed`/`Cancelled`) task's
    /// declared `scope ∪ extended_scope`, regardless of worktree isolation.
    Reserved,
}

/// Yield shard roots contended by `excluding` under `contention`.
pub(crate) fn contended_task_nodes<'a>(
    snapshot: &'a RunGraphSnapshot,
    profile: Option<&'a MachineProfileInput>,
    excluding: &'a str,
    worktree: Option<&'a str>,
    contention: ScopeContention,
) -> impl Iterator<Item = &'a GateNodeRecord> + 'a {
    let mine = super::graph::find_node(snapshot, excluding).ok();
    let my_task_ref = mine.and_then(|m| m.task_ref.as_ref());
    snapshot.nodes.iter().filter(move |o| {
        o.is_shard_root()
            && o.node_id != excluding
            && !(my_task_ref.is_some() && o.task_ref.as_ref() == my_task_ref)
            && match contention {
                ScopeContention::ClaimedUnfinished => {
                    is_task_mutating_claimed_unfinished(snapshot, profile, o)
                        && !mine.is_some_and(|m| {
                            super::scope::tasks_have_distinct_worktrees(snapshot, m, worktree, o)
                        })
                }
                ScopeContention::Reserved => {
                    !matches!(o.status, NodeStatus::Completed | NodeStatus::Cancelled)
                }
            }
    })
}

/// Reject `candidate_scope` if it overlaps another task selected by `contention`.
pub(crate) fn check_task_scope_overlap(
    snapshot: &RunGraphSnapshot,
    profile: Option<&MachineProfileInput>,
    excluding: &str,
    candidate_worktree: Option<&str>,
    candidate_scope: &[String],
    conflict_prefix: &str,
    contention: ScopeContention,
) -> Result<(), AcddError> {
    let hint = matches!(contention, ScopeContention::Reserved).then_some(
        "extend only into paths no other open task declares, or escalate the task boundary",
    );
    let label = if hint.is_some() {
        "the reserved scope of non-terminal"
    } else {
        "already-claimed unfinished"
    };
    for other in contended_task_nodes(snapshot, profile, excluding, candidate_worktree, contention)
    {
        if scopes_overlap(candidate_scope, &container_scope(snapshot, other)) {
            let err = AcddError::new(
                ErrorCode::TaskScopeConflict,
                format!("{conflict_prefix} {label} task '{}'", other.node_id),
            );
            return Err(hint.map_or(err.clone(), |h| err.with_hint(h)));
        }
    }
    Ok(())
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
        is_intra_run_completed(&dep.depends_on_ref)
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
pub fn pre_task_barrier_satisfied(snapshot: &RunGraphSnapshot) -> bool {
    snapshot
        .nodes
        .iter()
        .filter(|n| is_pre_task_root_node(snapshot, n))
        .all(|n| matches!(n.status, NodeStatus::Completed | NodeStatus::Cancelled))
}

/// Return `true` if every non-cancelled task in the run has `status == Completed`.
pub fn all_non_cancelled_tasks_completed(snapshot: &RunGraphSnapshot) -> bool {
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

pub(crate) fn has_settled_ancestor(snapshot: &RunGraphSnapshot, node: &GateNodeRecord) -> bool {
    let mut pid = node.parent_id.as_deref();
    while let Some(id) = pid {
        let Some(parent) = snapshot.nodes.iter().find(|n| n.node_id == id) else {
            break;
        };
        if matches!(
            parent.status,
            NodeStatus::Cancelled | NodeStatus::Escalated | NodeStatus::Completed
        ) {
            return true;
        }
        pid = parent.parent_id.as_deref();
    }
    false
}

/// Return the first active non-container node blocking `node` under `in_place` single-active
/// constraints (i.e. `InProgress` and not sharing a `mode: parallel` / `swarm` ancestor).
pub(crate) fn find_in_place_blocking_node<'a>(
    snapshot: &'a RunGraphSnapshot,
    profile: Option<&MachineProfileInput>,
    node: &GateNodeRecord,
) -> Option<&'a GateNodeRecord> {
    if snapshot.run.isolation != IsolationMode::InPlace && node.isolation != IsolationMode::InPlace
    {
        return None;
    }
    snapshot.nodes.iter().find(|n| {
        n.node_id != node.node_id
            && Some(n.node_id.as_str()) != node.parent_id.as_deref()
            && n.kind != NodeKind::Container
            && n.status == NodeStatus::InProgress
            && !profile.is_some_and(|p| {
                crate::machine::submit::shares_parallel_ancestor(snapshot, p, node, n)
            })
    })
}

/// Decode [`MachineProfileInput`] once from `run.profile_json` for scheduling/overlay queries.
pub(crate) fn decode_machine_profile_from_run(
    run: &crate::types::RunRecord,
) -> Option<MachineProfileInput> {
    if run.profile_json.is_empty() {
        return None;
    }
    let workflow =
        serde_json::from_str::<crate::workflow::ResolvedWorkflow>(&run.profile_json).ok()?;
    to_machine_profile(&workflow, None).ok()
}

/// Compute ready nodes, post-task barrier status, and topological execution waves.
pub fn compute_schedule(
    snapshot: &RunGraphSnapshot,
    obs: &ValidatedObservations,
) -> Result<ScheduleReport, AcddError> {
    let decoded = decode_machine_profile_from_run(&snapshot.run);
    compute_schedule_with_profile(snapshot, decoded.as_ref(), obs)
}

fn collect_ready_root_nodes(
    snapshot: &RunGraphSnapshot,
    profile: Option<&MachineProfileInput>,
    post_task_ready: bool,
    any_active_in_place: bool,
) -> Vec<String> {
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
        let blocked_by_in_place = any_active_in_place
            && !snapshot.nodes.iter().any(|other| {
                other.node_id != node.node_id
                    && other.status == NodeStatus::InProgress
                    && profile.is_some_and(|p| shares_parallel_ancestor(snapshot, p, node, other))
            });
        if !blocked_by_in_place {
            ready_root_nodes.push(node.node_id.clone());
        }
    }
    ready_root_nodes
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
        collect_ready_root_nodes(snapshot, profile, post_task_ready, any_active_in_place);

    let task_nodes: Vec<&GateNodeRecord> = snapshot
        .nodes
        .iter()
        .filter(|n| n.is_shard_root())
        .collect();

    let claimed_scopes = claimed_unfinished_mutating_scopes(snapshot, profile);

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
        ) {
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

/// Returns `(task_ref, effective_scope)` for every task that is currently claimed, unfinished, and mutating.
pub(crate) fn claimed_unfinished_mutating_scopes(
    snapshot: &RunGraphSnapshot,
    profile: Option<&MachineProfileInput>,
) -> Vec<(TaskRef, Vec<String>)> {
    snapshot
        .nodes
        .iter()
        .filter(|n| n.is_shard_root() && is_task_mutating_claimed_unfinished(snapshot, profile, n))
        .filter_map(|n| {
            n.task_ref
                .clone()
                .map(|tr| (tr, container_scope(snapshot, n)))
        })
        .collect()
}

/// Canonical schedule-eligibility check for a task node in an active run graph.
pub(crate) fn is_task_schedule_eligible(
    snapshot: &RunGraphSnapshot,
    profile: Option<&MachineProfileInput>,
    task_node: &GateNodeRecord,
    claimed_unfinished: &[(TaskRef, Vec<String>)],
    deps_satisfied: bool,
) -> bool {
    if !pre_task_barrier_satisfied(snapshot) {
        return false;
    }
    if snapshot.run.isolation == IsolationMode::InPlace
        && snapshot.nodes.iter().any(|other| {
            other.node_id != task_node.node_id
                && (other.kind != NodeKind::Container || other.is_shard_root())
                && other.status == NodeStatus::InProgress
                && !profile.is_some_and(|p| shares_parallel_ancestor(snapshot, p, task_node, other))
        })
    {
        return false;
    }
    if !matches!(task_node.status, NodeStatus::Ready | NodeStatus::Pending) {
        return false;
    }
    let Some(ref task_ref) = task_node.task_ref else {
        return false;
    };
    if !deps_satisfied {
        return false;
    }
    if !task_next_ready_gate_is_mutating(snapshot, profile, task_node) {
        return true;
    }
    let my_scope = container_scope(snapshot, task_node);
    !claimed_unfinished.iter().any(|(other_ref, other_scope)| {
        if other_ref == task_ref {
            return false;
        }
        let distinct_worktree = snapshot
            .nodes
            .iter()
            .find(|n| n.is_shard_root() && n.task_ref.as_ref() == Some(other_ref))
            .is_some_and(|other_node| {
                crate::machine::scope::tasks_have_distinct_worktrees(
                    snapshot, task_node, None, other_node,
                )
            });
        !distinct_worktree && scopes_overlap(&my_scope, other_scope)
    })
}

pub(crate) fn is_task_mutating_claimed_unfinished(
    snapshot: &RunGraphSnapshot,
    profile: Option<&MachineProfileInput>,
    task_node: &GateNodeRecord,
) -> bool {
    if !is_task_claimed_unfinished(snapshot, task_node) {
        return false;
    }
    let Some(profile) = profile else {
        return true;
    };
    snapshot.nodes.iter().any(|n| {
        n.kind == NodeKind::Gate
            && n.task_ref == task_node.task_ref
            && (n.claim_revision >= 1
                || matches!(n.status, NodeStatus::InProgress | NodeStatus::Completed))
            && resolve_gate_def_in_snapshot(snapshot, profile, n)
                .is_ok_and(|g| g.save != crate::workflow::SavePolicy::None)
    })
}

fn task_next_ready_gate_is_mutating(
    snapshot: &RunGraphSnapshot,
    profile: Option<&MachineProfileInput>,
    task_node: &GateNodeRecord,
) -> bool {
    let Some(profile) = profile else {
        return true;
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
    if ready_gates.peek().is_some() {
        return ready_gates.any(|gate_node| {
            resolve_gate_def_in_snapshot(snapshot, profile, gate_node)
                .is_ok_and(|g| g.save != crate::workflow::SavePolicy::None)
        });
    }
    snapshot.nodes.iter().any(|gate_node| {
        gate_node.kind == NodeKind::Gate
            && gate_node.task_ref == task_node.task_ref
            && resolve_gate_def_in_snapshot(snapshot, profile, gate_node)
                .is_ok_and(|g| g.save != crate::workflow::SavePolicy::None)
    })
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
