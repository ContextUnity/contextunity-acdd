//! Task worktree binding and scope contention between claimed or reserved tasks.

use crate::machine::graph::{container_scope, resolve_gate_def_in_snapshot};
use crate::machine::inputs::MachineProfileInput;
use crate::types::{GateNodeRecord, IsolationMode, NodeKind, NodeStatus, RunGraphSnapshot};
use acdd_core::contracts::ids::TaskRef;
use acdd_core::errors::{AcddError, ErrorCode};
use acdd_core::path_policy::scopes_overlap;

/// Resolve the concrete bound canonical worktree string for a task container from `snapshot`.
///
/// Prefers `task_node.worktree`, then any descendant gate's `worktree`, then any active claim's
/// `worktree` for the task or its descendant gates. Returns `None` when unresolved or blank.
pub(crate) fn task_bound_worktree<'a>(
    snapshot: &'a RunGraphSnapshot,
    task_node: &'a GateNodeRecord,
) -> Option<&'a str> {
    let non_empty = |s: &'a str| {
        let trimmed = s.trim();
        (!trimmed.is_empty()).then_some(trimmed)
    };
    if let Some(wt) = task_node.worktree.as_deref().and_then(non_empty) {
        return Some(wt);
    }
    if let Some(wt) = snapshot
        .nodes
        .iter()
        .filter(|n| !n.is_shard_root() && n.task_ref == task_node.task_ref)
        .find_map(|n| n.worktree.as_deref().and_then(non_empty))
    {
        return Some(wt);
    }
    snapshot
        .claims
        .iter()
        .filter(|c| {
            c.outcome == crate::types::ClaimOutcome::Active
                && (c.node_id == task_node.node_id
                    || snapshot.nodes.iter().any(|n| {
                        n.node_id == c.node_id
                            && n.task_ref == task_node.task_ref
                            && !n.is_shard_root()
                    }))
        })
        .find_map(|c| non_empty(&c.worktree))
}

/// Return `true` iff both tasks are `Worktree`-isolated and resolve to concrete, distinct
/// canonical worktree paths.
pub(crate) fn tasks_have_distinct_worktrees(
    snapshot: &RunGraphSnapshot,
    task_a: &GateNodeRecord,
    task_a_worktree_override: Option<&str>,
    task_b: &GateNodeRecord,
) -> bool {
    if snapshot.run.isolation != IsolationMode::Worktree
        || task_a.isolation != IsolationMode::Worktree
        || task_b.isolation != IsolationMode::Worktree
    {
        return false;
    }
    let wt_a = task_a_worktree_override
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .or_else(|| task_bound_worktree(snapshot, task_a));
    let wt_b = task_bound_worktree(snapshot, task_b);
    match (wt_a, wt_b) {
        (Some(a), Some(b)) => a != b,
        _ => false,
    }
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
        n.parent_id.as_ref().map(|p| p.as_str()) == Some(task_node.node_id.as_str())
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

/// Return shard roots contended by `excluding` under `contention`.
pub(crate) fn contended_task_nodes<'a>(
    snapshot: &'a RunGraphSnapshot,
    profile: Option<&'a MachineProfileInput>,
    excluding: &'a str,
    worktree: Option<&'a str>,
    contention: ScopeContention,
) -> Result<Vec<&'a GateNodeRecord>, AcddError> {
    let mine = super::graph::find_node(snapshot, excluding).ok(); // allow-discard: missing node yields no task_ref exclusion
    let my_task_ref = mine.and_then(|m| m.task_ref.as_ref());
    let mut out = Vec::new();
    for o in &snapshot.nodes {
        if !o.is_shard_root()
            || o.node_id.as_str() == excluding
            || (my_task_ref.is_some() && o.task_ref.as_ref() == my_task_ref)
        {
            continue;
        }
        let contended = match contention {
            ScopeContention::ClaimedUnfinished => {
                is_task_mutating_claimed_unfinished(snapshot, profile, o)?
                    && !mine.is_some_and(|m| {
                        super::contention::tasks_have_distinct_worktrees(snapshot, m, worktree, o)
                    })
            }
            ScopeContention::Reserved => {
                !matches!(o.status, NodeStatus::Completed | NodeStatus::Cancelled)
            }
        };
        if contended {
            out.push(o);
        }
    }
    Ok(out)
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
    for other in contended_task_nodes(snapshot, profile, excluding, candidate_worktree, contention)?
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

/// Returns `(task_ref, effective_scope)` for every task that is currently claimed, unfinished, and mutating.
pub(crate) fn claimed_unfinished_mutating_scopes(
    snapshot: &RunGraphSnapshot,
    profile: Option<&MachineProfileInput>,
) -> Result<Vec<(TaskRef, Vec<String>)>, AcddError> {
    let mut out = Vec::new();
    for n in &snapshot.nodes {
        if n.is_shard_root() && is_task_mutating_claimed_unfinished(snapshot, profile, n)? {
            if let Some(tr) = n.task_ref.clone() {
                out.push((tr, container_scope(snapshot, n)));
            }
        }
    }
    Ok(out)
}

fn is_task_mutating_claimed_unfinished(
    snapshot: &RunGraphSnapshot,
    profile: Option<&MachineProfileInput>,
    task_node: &GateNodeRecord,
) -> Result<bool, AcddError> {
    if !is_task_claimed_unfinished(snapshot, task_node) {
        return Ok(false);
    }
    let Some(profile) = profile else {
        return Ok(true);
    };
    for n in &snapshot.nodes {
        if n.kind == NodeKind::Gate
            && n.task_ref == task_node.task_ref
            && n.status != NodeStatus::Cancelled
            && (n.claim_revision >= 1
                || matches!(n.status, NodeStatus::InProgress | NodeStatus::Completed))
            && resolve_gate_def_in_snapshot(snapshot, profile, n)?.save
                != crate::workflow::SavePolicy::None
        {
            return Ok(true);
        }
    }
    Ok(false)
}
