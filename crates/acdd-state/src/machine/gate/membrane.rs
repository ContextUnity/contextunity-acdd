//! `Membrane` gate optic: worktree binding, scope contention, `extend_scope`,
//! `protected_paths` validation, spec `owners` confinement, and `ScopeBarrierPolicy`.

use crate::machine::graph::{build_preconditions, container_scope, resolve_gate_def_in_snapshot};
use crate::machine::inputs::{ExtendScopeInput, MachineGateDef, MachineProfileInput};
use crate::types::{
    ClaimOutcome, GateNodeRecord, IsolationMode, NodeKind, NodeStatus, NodeStatusPatch,
    RunGraphSnapshot, TransitionPlan, ValidatedObservations,
};
use crate::workflow::ResolvedWorkflow;
use acdd_core::contracts::ids::{GateSelector, TaskRef, WorkerId};
use acdd_core::errors::{AcddError, ErrorCode};
use acdd_core::path_policy::{
    is_valid_scope_glob, normalize_rel_path, scopes_overlap, WorkspacePathPolicy,
};
use acdd_core::spec::{ExtendedScopeEntry, SpecDocument};
use std::collections::BTreeSet;

/// Pure `Membrane` optic constructor facade for scope-barrier evaluation.
pub(crate) struct Membrane;

impl Membrane {
    /// Build a [`ScopeBarrierPolicy`] for `node` using its gate definition and static task scope.
    pub(crate) fn policy_for_node<'a>(
        snapshot: &'a RunGraphSnapshot,
        node: &'a GateNodeRecord,
        gate: &'a MachineGateDef,
        admitted_scope: &'a [String],
    ) -> ScopeBarrierPolicy<'a> {
        let is_unscoped_root_gate =
            node.task_ref.is_none() && node.kind == NodeKind::Gate && admitted_scope.is_empty();
        let scope_mode = effective_scope_mode(snapshot, node);
        let static_task_scope: &[String] = crate::machine::graph::find_shard_root(snapshot, node)
            .map_or(&[], |sr| sr.scope.as_slice());
        ScopeBarrierPolicy {
            admitted_scope,
            is_unscoped_root_gate,
            scope_mode,
            gate_allow_protected: &gate.allow_protected_paths,
            static_task_scope,
        }
    }

    /// Enforce `independent_from` worker inequality against local or all-task predecessor gates.
    pub(crate) fn enforce_independent_from(
        snapshot: &RunGraphSnapshot,
        node: &GateNodeRecord,
        gate: &MachineGateDef,
        worker_id: &WorkerId,
    ) -> Result<(), AcddError> {
        for selector in &gate.independent_from {
            let targets = match selector {
                GateSelector::Local(gates) => {
                    vec![crate::machine::submit::need::resolve_local_selector(
                        snapshot, node, gates,
                    )?]
                }
                GateSelector::AllTasksGate(gates) => {
                    crate::machine::submit::need::find_all_tasks_gate_nodes(snapshot, gates)
                }
            };
            for target in targets {
                if latest_accepted_or_current_worker(snapshot, target).as_ref() == Some(worker_id) {
                    return Err(AcddError::new(
                        ErrorCode::TaskReviewNotIndependent,
                        format!(
                            "worker '{worker_id}' cannot satisfy independent_from '{selector}' on '{}' because they authored '{}'",
                            node.node_id, target.node_id
                        ),
                    ));
                }
            }
        }
        Ok(())
    }

    /// Enforce `save.immutable: true`, permitting post-claim drift only when every changed path
    /// in `changed_since_claim` is admitted by `SavePolicy::Handoff.allowed_scope`.
    pub(crate) fn check_immutable_drift(
        node: &GateNodeRecord,
        gate: &MachineGateDef,
        current_tree: &acdd_core::contracts::ids::TreeOid,
        changed_since_claim: &[String],
        policy: &WorkspacePathPolicy,
    ) -> Result<(), AcddError> {
        if !gate.save.immutable() || node.claim_tree.as_ref() == Some(current_tree) {
            return Ok(());
        }
        let allowed_scope: &[String] = match &gate.save {
            crate::workflow::schema::SavePolicy::Handoff(h) => &h.allowed_scope,
            _ => &[],
        };
        if !allowed_scope.is_empty()
            && !changed_since_claim.is_empty()
            && changed_since_claim
                .iter()
                .all(|p| policy.is_scope_admitted(p, allowed_scope))
        {
            return Ok(());
        }
        Err(AcddError::new(
            ErrorCode::TaskCandidateMismatch,
            format!(
                "immutable gate '{}' detected working-tree drift from claim_tree ({:?} != {})",
                node.node_id, node.claim_tree, current_tree
            ),
        ))
    }
}

fn latest_accepted_or_current_worker(
    snapshot: &RunGraphSnapshot,
    target: &GateNodeRecord,
) -> Option<WorkerId> {
    if let Some(claim) = snapshot
        .claims
        .iter()
        .filter(|c| c.node_id == target.node_id && c.outcome == ClaimOutcome::Passed)
        .max_by_key(|c| c.claim_revision)
    {
        return Some(claim.worker_id.clone());
    }
    target.worker_id.clone()
}

/// Scope-barrier configuration for a single gate evaluation.
/// Fields are private so every caller constructs policies through [`Membrane::policy_for_node`].
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct ScopeBarrierPolicy<'a> {
    admitted_scope: &'a [String],
    is_unscoped_root_gate: bool,
    scope_mode: ScopeMode,
    gate_allow_protected: &'a [String],
    static_task_scope: &'a [String],
}

impl ScopeBarrierPolicy<'_> {
    /// Return the effective [`ScopeMode`] selected by [`Membrane::policy_for_node`].
    pub(crate) fn scope_mode(&self) -> ScopeMode {
        self.scope_mode
    }
}

/// Check pure scope barrier for changed paths against `policy`, `protected_paths`,
/// and optional declarative `allow_protected_paths` / narrowed static `task.scope` exemptions.
/// Exemptions never apply under `is_unscoped_root_gate` or `ScopeMode::Lazy`.
pub(crate) fn detect_scope_violations(
    snapshot: &RunGraphSnapshot,
    profile: &MachineProfileInput,
    obs: &ValidatedObservations,
    barrier: ScopeBarrierPolicy<'_>,
) -> Vec<String> {
    let mut violations: BTreeSet<String> = obs.out_of_scope_paths.iter().cloned().collect();
    let policy = crate::machine::verify::effective_path_policy(snapshot, obs);
    let protected_only = barrier.is_unscoped_root_gate || barrier.scope_mode == ScopeMode::Lazy;

    for path in &obs.changed_paths {
        let base_allowed = if protected_only {
            policy.is_candidate_included(path)
                && !policy.is_protected_path(path, &profile.protected_paths)
        } else {
            policy.is_agent_writable(path, barrier.admitted_scope, &profile.protected_paths)
        };
        let allowed = if base_allowed {
            true
        } else if barrier.is_unscoped_root_gate {
            false
        } else {
            let in_gate_exempt = !barrier.gate_allow_protected.is_empty()
                && policy.is_candidate_included(path)
                && (barrier.scope_mode == ScopeMode::Lazy
                    || policy.is_scope_admitted(path, barrier.admitted_scope))
                && policy.is_scope_admitted(path, barrier.gate_allow_protected);
            let in_static_narrowed = !barrier.static_task_scope.is_empty()
                && policy.is_candidate_included(path)
                && barrier.static_task_scope.iter().any(|s| {
                    is_narrowed_non_wildcard_scope(&policy, s, &profile.protected_paths)
                        && policy.is_scope_admitted(path, std::slice::from_ref(s))
                });
            in_gate_exempt || in_static_narrowed
        };
        if !allowed {
            violations.insert(path.clone());
        }
    }
    violations.into_iter().collect()
}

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
    let mine = crate::machine::graph::find_node(snapshot, excluding).ok(); // allow-discard: missing node yields no task_ref exclusion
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
                    && !mine
                        .is_some_and(|m| tasks_have_distinct_worktrees(snapshot, m, worktree, o))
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

/// Scope enforcement mode for a gate or task node.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ScopeMode {
    /// Protected-paths-only write barrier; non-protected changed paths auto-admit into `extended_scope`.
    Lazy,
    /// Strict admitted-scope enforcement (`scope ∪ extended_scope`).
    #[default]
    Strict,
}

/// Resolve the canonical shard-root container for `node` (`is_shard_root()` or ancestor thereof).
fn resolve_task_container<'a>(
    snapshot: &'a RunGraphSnapshot,
    node: &'a GateNodeRecord,
) -> Option<&'a GateNodeRecord> {
    crate::machine::graph::find_shard_root(snapshot, node)
}

/// Canonical scope-mode resolver shared by `verify`, `schedule`, `commit`, and `budget`.
///
/// Worktree-isolated task builds/gates use [`ScopeMode::Lazy`] so `protected_paths` and
/// `WorkspacePathPolicy::is_candidate_included` are the sole hard write barriers, while
/// `IsolationMode::InPlace` runs, narrow root gates (`polish`, `memory_synthesis`,
/// `documentation`), and tasks sharing a canonical worktree with another claimed unfinished
/// task stay strictly scoped (`ScopeMode::Strict`).
pub fn effective_scope_mode(snapshot: &RunGraphSnapshot, node: &GateNodeRecord) -> ScopeMode {
    let is_lazy_task_node = node.is_shard_root()
        || (node.kind == NodeKind::Gate
            && node.task_ref.is_some()
            && node.gate_id.as_str() == "build");
    if snapshot.run.isolation != IsolationMode::Worktree
        || node.isolation != IsolationMode::Worktree
        || !is_lazy_task_node
    {
        return ScopeMode::Strict;
    }
    let Some(task_node) = resolve_task_container(snapshot, node) else {
        return ScopeMode::Strict;
    };
    if let Some(my_wt) = task_bound_worktree(snapshot, task_node) {
        let shares_worktree = snapshot.nodes.iter().any(|other| {
            other.is_shard_root()
                && other.node_id != task_node.node_id
                && is_task_claimed_unfinished(snapshot, other)
                && task_bound_worktree(snapshot, other) == Some(my_wt)
        });
        if shares_worktree {
            return ScopeMode::Strict;
        }
    }
    ScopeMode::Lazy
}

/// Shared transition-plan builder for both automatic (`ScopeMode::Lazy`) and manual `extend_scope`.
fn build_extended_scope_plan(
    snapshot: &RunGraphSnapshot,
    task_node: &GateNodeRecord,
    primary: &GateNodeRecord,
    new_extended: Vec<ExtendedScopeEntry>,
    next_contract_rev: Option<u32>,
    significant: bool,
) -> TransitionPlan {
    let mut watch_ids = vec![primary.node_id.as_str()];
    if task_node.node_id != primary.node_id {
        watch_ids.push(task_node.node_id.as_str());
    }
    let mut node_patches = Vec::new();
    let mut task_patch = NodeStatusPatch::status_only(task_node.node_id.as_str(), task_node.status);
    task_patch.contract_revision = next_contract_rev;
    task_patch.extended_scope = Some(new_extended.clone());
    node_patches.push(task_patch);

    for child in &snapshot.nodes {
        if task_node.is_shard_root()
            && child.task_ref == task_node.task_ref
            && child.node_id != task_node.node_id
        {
            if child.node_id != primary.node_id {
                watch_ids.push(child.node_id.as_str());
            }
            let mut child_patch =
                NodeStatusPatch::status_only(child.node_id.as_str(), child.status);
            child_patch.contract_revision = next_contract_rev;
            child_patch.extended_scope = Some(new_extended.clone());
            node_patches.push(child_patch);
        }
    }

    let preconditions = build_preconditions(snapshot, &watch_ids, Some(primary));
    TransitionPlan {
        preconditions,
        bump_run_generation: significant,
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
        significant_transition: significant,
    }
}

/// Reason tag recorded on `extended_scope` entries auto-admitted under [`ScopeMode::Lazy`].
const AUTO_LAZY_SCOPE_REASON: &str = "auto:lazy_scope";

/// Plan a pure `extended_scope` auto-admission for non-protected `changed_paths` under
/// [`ScopeMode::Lazy`] without bumping `contract_revision` or invalidating the active claim.
/// Each path faces the same `owners` and cross-task reservation checks as manual `extend_scope`
/// and fails closed with the same error.
pub fn plan_auto_admit_lazy_scope(
    snapshot: &RunGraphSnapshot,
    profile: &MachineProfileInput,
    obs: &ValidatedObservations,
    node: &GateNodeRecord,
    changed_paths: &[String],
    owners: &[String],
) -> Result<Option<TransitionPlan>, AcddError> {
    if effective_scope_mode(snapshot, node) != ScopeMode::Lazy || changed_paths.is_empty() {
        return Ok(None);
    }
    let Some(task_node) = resolve_task_container(snapshot, node) else {
        return Ok(None);
    };
    let policy = crate::machine::verify::effective_path_policy(snapshot, obs);
    let admitted_scope = container_scope(snapshot, node);
    let mut new_extended = task_node.extended_scope.clone();
    let mut added = false;
    for raw_path in changed_paths {
        let Some(norm) = normalize_rel_path(raw_path) else {
            continue;
        };
        if !policy.is_candidate_included(&norm)
            || policy.is_protected_path(&norm, &profile.protected_paths)
            || policy.is_scope_admitted(&norm, &admitted_scope)
        {
            continue;
        }
        check_scope_admission(
            snapshot,
            profile,
            &policy,
            task_node.node_id.as_str(),
            &norm,
            owners,
        )?;
        if !new_extended.iter().any(|e| e.path == norm)
            && !task_node.scope.iter().any(|s| s == &norm)
        {
            new_extended.push(ExtendedScopeEntry {
                path: norm,
                reason: AUTO_LAZY_SCOPE_REASON.to_owned(),
            });
            added = true;
        }
    }
    if !added {
        return Ok(None);
    }

    Ok(Some(build_extended_scope_plan(
        snapshot,
        task_node,
        node,
        new_extended,
        None,
        false,
    )))
}

/// Single admission policy shared by manual `extend_scope` and lazy verify auto-admission:
/// spec `owners` confinement, then reservations of every non-terminal (incl. pending) task.
fn check_scope_admission(
    snapshot: &RunGraphSnapshot,
    profile: &MachineProfileInput,
    policy: &WorkspacePathPolicy,
    task_id: &str,
    norm: &str,
    owners: &[String],
) -> Result<(), AcddError> {
    if !owners.is_empty() && !within_owners(policy, norm, owners) {
        return Err(AcddError::new(
            ErrorCode::OutOfScopeChanges,
            format!("extend_scope path '{norm}' is outside the spec owners roots"),
        )
        .with_hint(format!(
            "extend only inside owners [{}], or amend the spec owners and run `acdd sync`",
            owners.join(", ")
        )));
    }
    check_task_scope_overlap(
        snapshot,
        Some(profile),
        task_id,
        None,
        &[norm.to_owned()],
        &format!("extend_scope path '{norm}' conflicts with"),
        ScopeContention::Reserved,
    )
}

/// Whether `norm` (a path or glob) stays inside the spec `owners`. A glob candidate is admitted
/// only when an owner equals it or is recursive (`dir/` or `dir/**`) and contains its literal
/// prefix, so a single-segment owner such as `src/*` can never be widened to `src/**`.
pub(crate) fn within_owners(policy: &WorkspacePathPolicy, norm: &str, owners: &[String]) -> bool {
    let is_glob = |s: &str| s.contains(['*', '?', '[']);
    if !is_glob(norm) {
        return policy.is_scope_admitted(norm, owners);
    }
    let literal_prefix = norm
        .split('/')
        .take_while(|seg| !is_glob(seg))
        .collect::<Vec<_>>()
        .join("/");
    owners.iter().any(|owner| {
        if owner == norm {
            return true;
        }
        let root = if let Some(dir) = owner.strip_suffix("/**") {
            dir
        } else if let Some(dir) = owner.strip_suffix('/') {
            dir
        } else {
            return false;
        };
        !is_glob(root)
            && (literal_prefix == root || literal_prefix.starts_with(&format!("{root}/")))
    })
}

fn resolve_extend_scope_target<'a>(
    snapshot: &'a RunGraphSnapshot,
    target_node: &'a GateNodeRecord,
) -> Result<&'a GateNodeRecord, AcddError> {
    let target_id = target_node.node_id.as_str();
    if target_node.is_shard_root()
        || (target_node.kind == NodeKind::Gate && target_id == "root:polish")
    {
        return Ok(target_node);
    }
    if target_node.task_ref.is_some() {
        return resolve_task_container(snapshot, target_node).ok_or_else(|| {
            AcddError::new(
                ErrorCode::WorkflowSchemaInvalid,
                format!("shard gate '{target_id}' has no shard-root task container"),
            )
        });
    }
    Err(AcddError::new(
        ErrorCode::WorkflowSchemaInvalid,
        format!(
            "extend_scope requires a task, task_gate, or root:polish cursor (got '{target_id}')"
        ),
    ))
}

fn validate_extend_scope_path(
    snapshot: &RunGraphSnapshot,
    profile: &MachineProfileInput,
    policy: &WorkspacePathPolicy,
    task_node_id: &str,
    raw_path: &str,
    owners: &[String],
) -> Result<String, AcddError> {
    if !is_valid_scope_glob(raw_path) {
        return Err(AcddError::new(
            ErrorCode::OutOfScopeChanges,
            format!("extend_scope rejected invalid scope path or glob '{raw_path}'"),
        ));
    }
    let norm = normalize_rel_path(raw_path).ok_or_else(|| {
        AcddError::new(
            ErrorCode::OutOfScopeChanges,
            format!("extend_scope rejected invalid relative path '{raw_path}'"),
        )
    })?;
    if !policy.is_candidate_included(&norm) {
        return Err(AcddError::new(
            ErrorCode::OutOfScopeChanges,
            format!("extend_scope path '{norm}' is excluded from candidate/agent writes"),
        ));
    }
    if acdd_core::path_policy::scopes_overlap_case_insensitive(
        std::slice::from_ref(&norm),
        &profile.protected_paths,
    ) {
        return Err(AcddError::new(
            ErrorCode::OutOfScopeChanges,
            format!("extend_scope path '{norm}' overlaps protected_paths"),
        ));
    }
    check_scope_admission(snapshot, profile, policy, task_node_id, &norm, owners)?;
    Ok(norm)
}

/// Plan a pure `extend_scope` update honoring shell `ValidatedObservations` (e.g. custom DB path policy).
pub(crate) fn plan_extend_scope_with_obs(
    snapshot: &RunGraphSnapshot,
    profile: &MachineProfileInput,
    obs: &ValidatedObservations,
    input: &ExtendScopeInput,
) -> Result<TransitionPlan, AcddError> {
    let target_node =
        crate::machine::require_active_node(snapshot, &input.node_cursor, "extend_scope")?;

    if input.reason.trim().is_empty() {
        return Err(AcddError::new(
            ErrorCode::WorkflowSchemaInvalid,
            "extend_scope requires a non-empty reason",
        ));
    }
    if input.paths.is_empty() {
        return Err(AcddError::new(
            ErrorCode::WorkflowSchemaInvalid,
            "extend_scope requires at least one path or glob pattern",
        ));
    }

    if let Some(ref worker) = input.worker_id {
        if target_node.kind == NodeKind::Gate
            && target_node.status == NodeStatus::InProgress
            && target_node.worker_id.as_ref() != Some(worker)
        {
            return Err(AcddError::new(
                ErrorCode::TaskAlreadyClaimed,
                format!(
                    "worker '{worker}' does not hold the active claim on '{}'",
                    target_node.node_id
                ),
            ));
        }
    }

    let task_node = resolve_extend_scope_target(snapshot, target_node)?;

    if matches!(
        task_node.status,
        NodeStatus::Completed | NodeStatus::Cancelled
    ) {
        return Err(AcddError::new(
            ErrorCode::GateVerificationFailed,
            format!(
                "cannot extend_scope on terminal task '{}' (status: {})",
                task_node.node_id, task_node.status
            ),
        ));
    }

    let policy = crate::machine::verify::effective_path_policy(snapshot, obs);
    let mut normalized_paths = Vec::with_capacity(input.paths.len());
    for raw_path in &input.paths {
        normalized_paths.push(validate_extend_scope_path(
            snapshot,
            profile,
            &policy,
            task_node.node_id.as_str(),
            raw_path,
            &input.owners,
        )?);
    }

    let mut new_extended = task_node.extended_scope.clone();
    let trimmed_reason = input.reason.trim().to_owned();
    for path in normalized_paths {
        if !new_extended.iter().any(|e| e.path == path)
            && !task_node.scope.iter().any(|s| s == &path)
        {
            new_extended.push(ExtendedScopeEntry {
                path,
                reason: trimmed_reason.clone(),
            });
        }
    }

    let next_contract_rev = task_node.contract_revision + 1;
    let primary = if target_node.kind == NodeKind::Gate && target_node.task_ref.is_some() {
        target_node
    } else {
        task_node
    };
    Ok(build_extended_scope_plan(
        snapshot,
        task_node,
        primary,
        new_extended,
        Some(next_contract_rev),
        true,
    ))
}

/// Whether `pat` is a non-wildcard static scope entry narrowed inside/equal to every overlapping
/// `protected_paths` glob (so broad prefixes like `.acdd/` or wildcards like `**` fail closed).
pub(crate) fn is_narrowed_non_wildcard_scope(
    policy: &WorkspacePathPolicy,
    pat: &str,
    protected_paths: &[String],
) -> bool {
    if pat.contains(['*', '?', '[']) {
        return false;
    }
    protected_paths
        .iter()
        .filter(|prot| {
            scopes_overlap(
                std::slice::from_ref(&pat.to_owned()),
                std::slice::from_ref(*prot),
            )
        })
        .all(|prot| within_owners(policy, pat, std::slice::from_ref(prot)))
}

/// Fail closed on swarm-match drift and on task scopes that are malformed or hit `protected_paths`.
pub(crate) fn validate_tasks_against_profile(
    spec: &SpecDocument,
    profile: &ResolvedWorkflow,
) -> Result<(), AcddError> {
    crate::machine::swarm::validate_task_swarm_matches(spec, profile)?;
    let policy = WorkspacePathPolicy::default();
    for task in &spec.tasks {
        validate_task_scopes(
            task.task_ref.as_str(),
            task.scope.iter(),
            &profile.protected_paths,
            &policy,
            true,
        )?;
        validate_task_scopes(
            task.task_ref.as_str(),
            task.extended_scope.iter().map(|e| &e.path),
            &profile.protected_paths,
            &policy,
            false,
        )?;
    }
    Ok(())
}

fn validate_task_scopes<'a>(
    task_ref: &str,
    scopes: impl Iterator<Item = &'a String>,
    protected_paths: &[String],
    policy: &WorkspacePathPolicy,
    allow_static_narrowed: bool,
) -> Result<(), AcddError> {
    for pat in scopes {
        if !is_valid_scope_glob(pat) {
            return Err(AcddError::new(
                ErrorCode::SpecSchemaInvalid,
                format!("task '{task_ref}' has invalid or non-normalized scope glob '{pat}'"),
            ));
        }
        if !protected_paths.is_empty()
            && scopes_overlap(std::slice::from_ref(pat), protected_paths)
            && !(allow_static_narrowed
                && is_narrowed_non_wildcard_scope(policy, pat, protected_paths))
        {
            return Err(AcddError::new(
                ErrorCode::OutOfScopeChanges,
                format!(
                    "task '{task_ref}' scope '{pat}' overlaps protected_paths {protected_paths:?}"
                ),
            ));
        }
    }
    Ok(())
}

/// Non-blocking task `scope` issues reported by `acdd validate`.
#[derive(Clone, Copy)]
pub(crate) enum ScopeValidationIssue {
    NonexistentPath,
    UnmatchedGlob,
    OutsideOwners,
}

impl ScopeValidationIssue {
    const fn code(self) -> &'static str {
        match self {
            Self::NonexistentPath => "SCOPE_PATH_NONEXISTENT",
            Self::UnmatchedGlob => "SCOPE_GLOB_UNMATCHED",
            Self::OutsideOwners => "SCOPE_OUTSIDE_OWNERS",
        }
    }

    pub(crate) fn warning(
        self,
        rel_path: &str,
        task_ref: &str,
        pat: &str,
        detail: &str,
    ) -> serde_json::Value {
        serde_json::json!({
            "code": self.code(),
            "path": rel_path,
            "message": format!("task '{task_ref}' scope '{pat}' ({detail})"),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::machine::inputs::{MachineGitPolicy, MachineProfileInput};
    use crate::types::{RunRecord, RunStatus, SaveAction};
    use acdd_core::contracts::ids::{GateId, NodeGateId, NodeId, ProfileId, RunId, RunName};
    use acdd_core::spec::InvariantsState;
    use std::collections::BTreeMap;

    fn make_node(
        run_id: &RunId,
        id: &str,
        parent: Option<&str>,
        kind: NodeKind,
        task_ref: Option<&str>,
        gate_id: NodeGateId,
        scope: Vec<&str>,
    ) -> GateNodeRecord {
        GateNodeRecord {
            run_id: run_id.clone(),
            node_id: NodeId::new(id).unwrap(),
            parent_id: parent.map(|p| NodeId::new(p).unwrap()),
            kind,
            task_ref: task_ref.map(|t| TaskRef::new(t).unwrap()),
            gate_id,
            seq_order: 1,
            status: NodeStatus::Pending,
            node_version: 1,
            isolation: IsolationMode::Worktree,
            attempt: 0,
            cycle_count: 0,
            max_attempts: 3,
            claim_revision: 0,
            contract_revision: 1,
            worker_id: None,
            session_fingerprint: None,
            branch: None,
            worktree: None,
            baseline_commit: None,
            claim_tree: None,
            accepted_tree: None,
            accepted_definition_digest: None,
            tags: Vec::new(),
            invariants: InvariantsState::default(),
            scope: scope.into_iter().map(str::to_owned).collect(),
            extended_scope: Vec::new(),
            active_span_id: None,
            last_session_id: None,
            reuse_count: 0,
            last_context_tokens: None,
        }
    }

    #[test]
    fn membrane_policy_and_lazy_admission_contract_matrix() {
        let run_id = RunId::new("run-membrane").unwrap();
        let snapshot = RunGraphSnapshot {
            run: RunRecord {
                run_id: run_id.clone(),
                run_name: RunName::new("run-membrane").unwrap(),
                collection: None,
                workspace: "/tmp/ws".to_owned(),
                profile_id: ProfileId::new("code").unwrap(),
                profile_json: "{}".to_owned(),
                spec_path: None,
                spec_id: None,
                spec_digest: "d".to_owned(),
                attached_specs: Vec::new(),
                is_ephemeral: false,
                isolation: IsolationMode::Worktree,
                target_base: None,
                target_base_commit: None,
                branch: None,
                worktree: None,
                trace_id: "0123456789abcdef0123456789abcdef".parse().unwrap(),
                status: RunStatus::Active,
                cancellation_reason: None,
                root_cycle_count: 0,
                generation: 1,
                created_at: "2026-01-01T00:00:00Z".to_owned(),
                completed_at: None,
            },
            nodes: vec![
                make_node(
                    &run_id,
                    "task:T1",
                    None,
                    NodeKind::Container,
                    Some("T1"),
                    NodeGateId::task_container(),
                    vec!["src/a/**"],
                ),
                make_node(
                    &run_id,
                    "task:T1:build",
                    Some("task:T1"),
                    NodeKind::Gate,
                    Some("T1"),
                    NodeGateId::new("build").unwrap(),
                    vec![],
                ),
                make_node(
                    &run_id,
                    "task:T2",
                    None,
                    NodeKind::Container,
                    Some("T2"),
                    NodeGateId::task_container(),
                    vec!["src/reserved/**"],
                ),
            ],
            dependencies: Vec::new(),
            claims: Vec::new(),
            traces: Vec::new(),
            artifacts: Vec::new(),
            subtasks: Vec::new(),
        };
        let profile = MachineProfileInput {
            profile_id: ProfileId::new("code").unwrap(),
            profile_json: "{}".to_owned(),
            git: MachineGitPolicy::default(),
            default_save: SaveAction::Commit,
            protected_paths: vec!["Cargo.toml".to_owned(), ".acdd/**".to_owned()],
            tags: BTreeSet::new(),
            proof_schemas: BTreeMap::new(),
            max_review_cycles: 3,
            gates: Vec::new(),
        };
        let build_node = &snapshot.nodes[1];
        let mut gate = MachineGateDef::minimal(GateId::new("build").unwrap());
        let admitted = vec!["src/a/**".to_owned()];

        // 1. Protected path blocked under ScopeMode::Lazy without exemption.
        let obs_prot = ValidatedObservations {
            changed_paths: vec!["Cargo.toml".to_owned(), "src/a/ok.rs".to_owned()],
            ..ValidatedObservations::default()
        };
        let barrier = Membrane::policy_for_node(&snapshot, build_node, &gate, &admitted);
        assert_eq!(barrier.scope_mode, ScopeMode::Lazy);
        assert_eq!(
            detect_scope_violations(&snapshot, &profile, &obs_prot, barrier),
            vec!["Cargo.toml".to_owned()]
        );

        // 2. Declarative allow_protected_paths exempts the exact protected path.
        gate.allow_protected_paths = vec!["Cargo.toml".to_owned()];
        let barrier_allow = Membrane::policy_for_node(&snapshot, build_node, &gate, &admitted);
        assert!(detect_scope_violations(&snapshot, &profile, &obs_prot, barrier_allow).is_empty());

        // 3. Narrowed non-wildcard static_task_scope exempts via policy_for_node; wildcard does not.
        gate.allow_protected_paths.clear();
        let obs_static = ValidatedObservations {
            changed_paths: vec![".acdd/lint/rules.yaml".to_owned()],
            ..ValidatedObservations::default()
        };
        let mut static_snap = snapshot.clone();
        static_snap.nodes[0]
            .scope
            .push(".acdd/lint/rules.yaml".to_owned());
        let barrier_narrow =
            Membrane::policy_for_node(&static_snap, &static_snap.nodes[1], &gate, &admitted);
        assert!(
            detect_scope_violations(&static_snap, &profile, &obs_static, barrier_narrow).is_empty()
        );
        let mut wildcard_snap = snapshot.clone();
        wildcard_snap.nodes[0].scope.push(".acdd/**".to_owned());
        let barrier_wild =
            Membrane::policy_for_node(&wildcard_snap, &wildcard_snap.nodes[1], &gate, &admitted);
        assert_eq!(
            detect_scope_violations(&wildcard_snap, &profile, &obs_static, barrier_wild),
            vec![".acdd/lint/rules.yaml".to_owned()]
        );

        // 4. Lazy auto-admission rejects pending sibling reserved scope with TaskScopeConflict.
        let conflict_err = plan_auto_admit_lazy_scope(
            &snapshot,
            &profile,
            &obs_prot,
            build_node,
            &["src/reserved/mod.rs".to_owned()],
            &["src/**".to_owned()],
        )
        .unwrap_err();
        assert_eq!(conflict_err.code, ErrorCode::TaskScopeConflict);

        // 5. Lazy auto-admission rejects path outside spec owners with OutOfScopeChanges.
        let owner_err = plan_auto_admit_lazy_scope(
            &snapshot,
            &profile,
            &obs_prot,
            build_node,
            &["docs/other.md".to_owned()],
            &["src/**".to_owned()],
        )
        .unwrap_err();
        assert_eq!(owner_err.code, ErrorCode::OutOfScopeChanges);

        // 6. Non-protected path inside owners with no sibling conflict auto-admits cleanly.
        let plan = plan_auto_admit_lazy_scope(
            &snapshot,
            &profile,
            &obs_prot,
            build_node,
            &["src/shared/helper.rs".to_owned()],
            &["src/**".to_owned()],
        )
        .unwrap()
        .expect("should auto-admit");
        assert!(plan.node_patches.iter().any(|p| p
            .extended_scope
            .as_ref()
            .is_some_and(|es| es.iter().any(|e| e.path == "src/shared/helper.rs"))));
    }
}
