//! Pure claim admission, idempotent session re-claim, `--force` takeover rules,
//! `in_place` single-active enforcement, and non-overlapping scope checks.

use crate::machine::gate::membrane::{check_task_scope_overlap, ScopeContention};
use crate::machine::graph::{
    active_claim_for_node, build_preconditions, container_scope, find_node, is_post_task_root_node,
    is_pre_task_root_node,
};
use crate::machine::inputs::{ClaimDecision, ClaimInput, MachineGateDef, MachineProfileInput};
use crate::machine::schedule::{
    check_post_task_integration_barrier, pre_task_barrier_satisfied, task_dependencies_satisfied,
};
use crate::types::{
    ClaimInsertInput, ClaimOutcome, ClaimOutcomePatch, GateNodeRecord, IsolationMode, NodeKind,
    NodeStatus, NodeStatusPatch, RunGraphSnapshot, TransitionPlan, ValidatedObservations,
};
use acdd_core::errors::{AcddError, ErrorCode};

fn build_claim_admission(
    node: &crate::types::GateNodeRecord,
    new_claim_rev: u32,
    input: &ClaimInput,
    claimed_at: &str,
) -> (ClaimInsertInput, NodeStatusPatch) {
    let claim_insert = ClaimInsertInput {
        node_id: node.node_id.clone(),
        claim_revision: new_claim_rev,
        worker_id: input.worker_id.clone(),
        session_fingerprint: input.session_fingerprint.clone(),
        worktree: input.worktree.clone(),
        branch: input.branch.clone(),
        baseline_commit: input.baseline_commit.clone(),
        span_id: input.span_id,
        claim_tree: input.claim_tree.clone(),
        claimed_at: claimed_at.to_owned(),
    };

    let mut patch = NodeStatusPatch::status_only(node.node_id.as_str(), NodeStatus::InProgress);
    patch.claim_revision = Some(new_claim_rev);
    patch.worker_id = crate::types::PatchField::Set(input.worker_id.clone());
    patch.session_fingerprint =
        crate::types::PatchField::from_option(input.session_fingerprint.clone());
    patch.worktree = crate::types::PatchField::Set(input.worktree.clone());
    patch.branch = crate::types::PatchField::from_option(input.branch.clone());
    patch.baseline_commit = crate::types::PatchField::from_option(input.baseline_commit.clone());
    patch.claim_tree = crate::types::PatchField::Set(input.claim_tree.clone());
    patch.active_span_id = crate::types::PatchField::Set(input.span_id);
    (claim_insert, patch)
}

fn reduce_admit_decision(
    snapshot: &RunGraphSnapshot,
    node: &crate::types::GateNodeRecord,
    claim_insert: crate::types::ClaimInsertInput,
    transition: TransitionPlan,
) -> (ClaimDecision, Option<Vec<crate::types::TransitionEvent>>) {
    let scope = crate::machine::container_scope(snapshot, node);
    let impulse = crate::machine::impulse::reduce_claim(
        snapshot,
        &node.node_id,
        claim_insert.claim_revision,
        &claim_insert.worker_id,
        &scope,
        transition,
    );
    (
        ClaimDecision::Admit {
            claim: claim_insert,
            transition: Box::new(impulse.plan),
        },
        Some(impulse.events),
    )
}

fn admit_reclaim_in_progress(
    snapshot: &RunGraphSnapshot,
    obs: &ValidatedObservations,
    input: &ClaimInput,
    node: &crate::types::GateNodeRecord,
) -> Result<(ClaimDecision, Option<Vec<crate::types::TransitionEvent>>), AcddError> {
    let node_id = node.node_id.as_str();
    let active = active_claim_for_node(snapshot, node_id).ok_or_else(|| {
        AcddError::new(
            ErrorCode::BackendConflict,
            format!("node '{node_id}' is in_progress without an active gate_claims row"),
        )
    })?;

    if active.worker_id == input.worker_id
        && active.session_fingerprint == input.session_fingerprint
        && active.worktree == input.worktree
    {
        return Ok((ClaimDecision::Idempotent(active.clone()), None));
    }

    if !input.force {
        return Err(AcddError::new(
            ErrorCode::TaskAlreadyClaimed,
            format!(
                "node '{node_id}' is already claimed by worker '{}'",
                active.worker_id
            ),
        )
        .with_hint(
            "pass --force only to recover your own session, dead local PID, or with --steal-remote",
        ));
    }

    let same_worker = active.worker_id == input.worker_id;
    let dead_local_pid = input.previous_local_pid_alive == Some(false);
    if !same_worker && !dead_local_pid && !input.steal_remote {
        return Err(AcddError::new(
            ErrorCode::TaskAlreadyClaimed,
            format!(
                "refusing --force claim on '{node_id}' held by active worker '{}' without dead local PID or --steal-remote",
                active.worker_id
            ),
        ));
    }

    let new_claim_rev = node.claim_revision + 1;
    let mut watch_ids = vec![node.node_id.as_str()];
    if let Some(ref parent_id) = node.parent_id {
        watch_ids.push(parent_id.as_str());
    }
    let preconditions = build_preconditions(snapshot, &watch_ids, Some(node));

    let (claim_insert, patch) = build_claim_admission(node, new_claim_rev, input, &obs.now_utc);

    let mut node_patches = vec![patch];
    if let Some(parent_task) = crate::machine::graph::find_shard_root(snapshot, node).filter(|p| {
        p.worktree.as_deref() != Some(input.worktree.as_str()) || p.branch != input.branch
    }) {
        let mut parent_patch =
            NodeStatusPatch::status_only(parent_task.node_id.as_str(), parent_task.status);
        parent_patch.worktree = crate::types::PatchField::Set(input.worktree.clone());
        parent_patch.branch = crate::types::PatchField::from_option(input.branch.clone());
        node_patches.push(parent_patch);
    }

    let transition = TransitionPlan {
        preconditions,
        bump_run_generation: true,
        new_run_status: None,
        new_root_cycle_count: None,
        completed_at: None,
        node_patches,
        dependency_patches: Vec::new(),
        claim_patches: vec![ClaimOutcomePatch {
            node_id: node.node_id.clone(),
            claim_revision: active.claim_revision,
            outcome: ClaimOutcome::Superseded,
            ended_at: obs.now_utc.clone(),
        }],
        new_artifacts: Vec::new(),
        new_blackboard: Vec::new(),
        blackboard_patches: Vec::new(),
        new_subtasks: Vec::new(),
    };

    Ok(reduce_admit_decision(
        snapshot,
        node,
        claim_insert,
        transition,
    ))
}

fn collect_active_mutating_leaves<'a>(
    snapshot: &'a RunGraphSnapshot,
    profile: &MachineProfileInput,
    branch: &'a crate::types::GateNodeRecord,
    out: &mut Vec<&'a crate::types::GateNodeRecord>,
) -> Result<(), AcddError> {
    if branch.kind == NodeKind::Container {
        for child in &snapshot.nodes {
            if child.parent_id.as_ref().map(|p| p.as_str()) == Some(branch.node_id.as_str())
                && crate::machine::submit::is_branch_in_progress(snapshot, child)
            {
                collect_active_mutating_leaves(snapshot, profile, child, out)?;
            }
        }
        return Ok(());
    }
    if branch.status == NodeStatus::InProgress
        && crate::machine::graph::resolve_gate_def_in_snapshot(snapshot, profile, branch)?
            .is_workspace_mutating()
    {
        out.push(branch);
    }
    Ok(())
}

fn pre_task_barrier_error(snapshot: &RunGraphSnapshot, node_id: &str) -> AcddError {
    let pending_cursor = snapshot
        .nodes
        .iter()
        .filter(|n| {
            is_pre_task_root_node(snapshot, n)
                && !matches!(n.status, NodeStatus::Completed | NodeStatus::Cancelled)
        })
        .min_by_key(|n| {
            (
                n.kind != NodeKind::Gate,
                !matches!(n.status, NodeStatus::Ready | NodeStatus::InProgress),
                n.seq_order,
            )
        })
        .map(|n| {
            acdd_core::contracts::ids::NodeCursor::from_node_id(n.node_id.as_str())
                .map(|c| c.to_string())
                .unwrap_or_else(|_| n.node_id.as_str().to_owned())
        });
    match pending_cursor {
        Some(cursor) => AcddError::new(
            ErrorCode::GateVerificationFailed,
            format!(
                "Pre-task gate '{cursor}' must complete before claiming task gate '{node_id}'; claim '{cursor}' next"
            ),
        )
        .with_hint(format!("claim '{cursor}' next")),
        None => AcddError::new(
            ErrorCode::GateVerificationFailed,
            format!("cannot claim task gate '{node_id}' before pre-task root gates complete"),
        ),
    }
}

fn active_sibling_branches<'a>(
    snapshot: &'a RunGraphSnapshot,
    parent_id: &'a str,
    branch_id: &'a str,
) -> impl Iterator<Item = &'a GateNodeRecord> + 'a {
    snapshot.nodes.iter().filter(move |n| {
        n.parent_id.as_ref().map(|p| p.as_str()) == Some(parent_id)
            && n.node_id.as_str() != branch_id
            && crate::machine::submit::is_branch_in_progress(snapshot, n)
    })
}

fn check_parallel_branch_scope_isolation(
    snapshot: &RunGraphSnapshot,
    profile: &MachineProfileInput,
    input: &ClaimInput,
    node: &GateNodeRecord,
    parallel_ancestors: &[(&str, &GateNodeRecord, &MachineGateDef)],
) -> Result<(), AcddError> {
    if parallel_ancestors.is_empty() {
        return Ok(());
    }
    let my_gate = crate::machine::graph::resolve_gate_def_in_snapshot(snapshot, profile, node)?;
    if !my_gate.is_workspace_mutating() {
        return Ok(());
    }
    let mut active_leaves = Vec::new();
    for &(branch_id, parent_node, _) in parallel_ancestors {
        for other_branch in
            active_sibling_branches(snapshot, parent_node.node_id.as_str(), branch_id)
        {
            collect_active_mutating_leaves(snapshot, profile, other_branch, &mut active_leaves)?;
        }
    }
    let my_scope = container_scope(snapshot, node);
    let my_wt = input.worktree.trim();
    let conflicting = active_leaves.into_iter().find(|other| {
        let distinct_wt = other
            .worktree
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .is_some_and(|other_wt| !my_wt.is_empty() && my_wt != other_wt);
        let other_scope = container_scope(snapshot, other);
        !distinct_wt
            && (my_scope.is_empty()
                || other_scope.is_empty()
                || acdd_core::path_policy::scopes_overlap(&my_scope, &other_scope))
    });
    match conflicting {
        Some(other) => Err(AcddError::new(
            ErrorCode::TaskScopeConflict,
            format!(
                "parallel branch '{}' (save: {:?}) scope overlaps active branch '{}' without worktree isolation",
                node.node_id, my_gate.save, other.node_id
            ),
        )),
        None => Ok(()),
    }
}

fn check_parallel_claim_constraints(
    snapshot: &RunGraphSnapshot,
    profile: &MachineProfileInput,
    input: &ClaimInput,
    node: &GateNodeRecord,
) -> Result<(), AcddError> {
    let mut ancestors = Vec::new();
    let mut cur = node;
    while let Some(ref pid) = cur.parent_id {
        let parent_node = find_node(snapshot, pid.as_str())?;
        if !parent_node.is_shard_root() {
            let parent_gate = crate::machine::graph::resolve_gate_def_in_snapshot(
                snapshot,
                profile,
                parent_node,
            )?;
            if parent_gate.mode == acdd_core::GateMode::Parallel || parent_gate.swarm.is_some() {
                ancestors.push((cur.node_id.as_str(), parent_node, parent_gate));
            }
        }
        cur = parent_node;
    }

    for &(branch_id, parent_node, parent_gate) in &ancestors {
        let Some(limit) = parent_gate
            .max_concurrency
            .or_else(|| parent_gate.swarm.as_ref().and_then(|s| s.max_concurrency))
        else {
            continue;
        };
        if active_sibling_branches(snapshot, parent_node.node_id.as_str(), branch_id).count()
            >= limit.max(1)
        {
            return Err(AcddError::new(
                ErrorCode::TaskAlreadyClaimed,
                format!(
                    "parallel container '{}' reached max_concurrency ({limit})",
                    parent_node.node_id
                ),
            ));
        }
    }

    check_parallel_branch_scope_isolation(snapshot, profile, input, node, &ancestors)
}

fn prepare_task_claim_patch<'a>(
    snapshot: &'a RunGraphSnapshot,
    profile: &MachineProfileInput,
    obs: &ValidatedObservations,
    input: &ClaimInput,
    node: &'a GateNodeRecord,
) -> Result<(&'a str, Option<NodeStatusPatch>), AcddError> {
    let parent_task = crate::machine::graph::find_shard_root(snapshot, node).ok_or_else(|| {
        AcddError::new(
            ErrorCode::WorkflowSchemaInvalid,
            format!(
                "shard gate '{}' has no shard-root task container",
                node.node_id
            ),
        )
    })?;
    let task_ref = parent_task.task_ref.as_ref().ok_or_else(|| {
        AcddError::new(
            ErrorCode::WorkflowSchemaInvalid,
            format!("parent node '{}' missing task_ref", parent_task.node_id),
        )
    })?;

    if !task_dependencies_satisfied(snapshot, task_ref, obs) {
        return Err(AcddError::new(
            ErrorCode::GateVerificationFailed,
            format!("task '{task_ref}' still has unsatisfied dependencies"),
        ));
    }

    let gate_def = crate::machine::graph::resolve_gate_def_in_snapshot(snapshot, profile, node)?;
    if gate_def.save != crate::workflow::SavePolicy::None {
        let my_scope = container_scope(snapshot, node);
        check_task_scope_overlap(
            snapshot,
            Some(profile),
            parent_task.node_id.as_str(),
            Some(input.worktree.as_str()),
            &my_scope,
            &format!("task '{task_ref}' scope overlaps"),
            ScopeContention::ClaimedUnfinished,
        )?;
    }

    let bind_mutating_worktree =
        gate_def.save != crate::workflow::SavePolicy::None && parent_task.worktree.is_none();
    if parent_task.status != NodeStatus::Ready && !bind_mutating_worktree {
        return Ok((parent_task.node_id.as_str(), None));
    }

    let mut parent_patch =
        NodeStatusPatch::status_only(parent_task.node_id.as_str(), NodeStatus::InProgress);
    if parent_task.status == NodeStatus::Ready {
        parent_patch.claim_revision = Some(parent_task.claim_revision.max(1));
    }
    if bind_mutating_worktree {
        parent_patch.worktree = crate::types::PatchField::Set(input.worktree.clone());
        parent_patch.branch = crate::types::PatchField::from_option(input.branch.clone());
        if parent_task.baseline_commit.is_none() {
            parent_patch.baseline_commit =
                crate::types::PatchField::from_option(input.baseline_commit.clone());
        }
        if parent_task.claim_tree.is_none() {
            parent_patch.claim_tree = crate::types::PatchField::Set(input.claim_tree.clone());
        }
    }
    Ok((parent_task.node_id.as_str(), Some(parent_patch)))
}

/// Evaluate a claim or re-claim request purely against `snapshot` and `obs`.
pub fn admit_claim(
    snapshot: &RunGraphSnapshot,
    profile: &MachineProfileInput,
    obs: &ValidatedObservations,
    input: &ClaimInput,
) -> Result<ClaimDecision, AcddError> {
    admit_claim_with_events(snapshot, profile, obs, input).map(|(decision, _)| decision)
}

/// Evaluate a claim or re-claim request through `machine::impulse::reduce_claim`, returning
/// both the [`ClaimDecision`] and the exact committed [`TransitionEvent`] list (`None` for
/// idempotent re-claims).
pub(crate) fn admit_claim_with_events(
    snapshot: &RunGraphSnapshot,
    profile: &MachineProfileInput,
    obs: &ValidatedObservations,
    input: &ClaimInput,
) -> Result<(ClaimDecision, Option<Vec<crate::types::TransitionEvent>>), AcddError> {
    let node =
        crate::machine::require_active_claimable_node(snapshot, &input.node_cursor, "claim node")?;
    let node_id = node.node_id.clone();

    if node.status == NodeStatus::InProgress {
        return admit_reclaim_in_progress(snapshot, obs, input, node);
    }

    if node.task_ref.is_some()
        && matches!(node.status, NodeStatus::Pending | NodeStatus::Ready)
        && !pre_task_barrier_satisfied(snapshot)
    {
        return Err(pre_task_barrier_error(snapshot, node_id.as_str()));
    }

    if node.status != NodeStatus::Ready {
        let code = if node.status == NodeStatus::Stale {
            ErrorCode::TaskCandidateMismatch
        } else {
            ErrorCode::GateVerificationFailed
        };
        return Err(AcddError::new(
            code,
            format!(
                "cannot claim node '{node_id}' in status '{}' (expected 'ready' or 'in_progress')",
                node.status
            ),
        ));
    }

    if is_post_task_root_node(snapshot, node) {
        check_post_task_integration_barrier(snapshot, obs)?;
    }

    check_parallel_claim_constraints(snapshot, profile, input, node)?;

    if let Some(other) =
        crate::machine::claim::find_in_place_blocking_node(snapshot, Some(profile), node)?
    {
        return Err(AcddError::new(
            ErrorCode::TaskAlreadyClaimed,
            format!(
                "in_place isolation permits only one active node at a time ('{}' is currently in_progress)",
                other.node_id
            ),
        ));
    }

    let mut node_patches = Vec::new();
    let mut watch_ids = vec![node.node_id.as_str()];

    if node.task_ref.is_some() {
        let (parent_id, parent_patch) =
            prepare_task_claim_patch(snapshot, profile, obs, input, node)?;
        watch_ids.push(parent_id);
        if let Some(patch) = parent_patch {
            node_patches.push(patch);
        }
    }

    let new_claim_rev = node.claim_revision + 1;
    let preconditions = build_preconditions(snapshot, &watch_ids, Some(node));

    let (claim_insert, gate_patch) =
        build_claim_admission(node, new_claim_rev, input, &obs.now_utc);
    node_patches.push(gate_patch);

    let transition = TransitionPlan {
        preconditions,
        bump_run_generation: true,
        new_run_status: None,
        new_root_cycle_count: None,
        completed_at: None,
        node_patches,
        dependency_patches: Vec::new(),
        claim_patches: Vec::new(),
        new_artifacts: Vec::new(),
        new_blackboard: Vec::new(),
        blackboard_patches: Vec::new(),
        new_subtasks: Vec::new(),
    };

    Ok(reduce_admit_decision(
        snapshot,
        node,
        claim_insert,
        transition,
    ))
}

/// Return the first active non-container node blocking `node` under `in_place` single-active
/// constraints (i.e. `InProgress` and not sharing a `mode: parallel` / `swarm` ancestor).
pub(crate) fn find_in_place_blocking_node<'a>(
    snapshot: &'a RunGraphSnapshot,
    profile: Option<&MachineProfileInput>,
    node: &GateNodeRecord,
) -> Result<Option<&'a GateNodeRecord>, AcddError> {
    if snapshot.run.isolation != IsolationMode::InPlace && node.isolation != IsolationMode::InPlace
    {
        return Ok(None);
    }
    for n in &snapshot.nodes {
        if n.node_id == node.node_id
            || Some(n.node_id.as_str()) == node.parent_id.as_ref().map(|p| p.as_str())
            || n.kind == NodeKind::Container
            || n.status != NodeStatus::InProgress
        {
            continue;
        }
        let shared = match profile {
            Some(p) => crate::machine::submit::shares_parallel_ancestor(snapshot, p, node, n)?,
            None => false,
        };
        if !shared {
            return Ok(Some(n));
        }
    }
    Ok(None)
}
