//! Pure `extend_scope` planning, `is_agent_writable` / `protected_paths` validation,
//! spec `owners` confinement, and `TASK_SCOPE_CONFLICT` checks against every non-terminal
//! task's reserved scope.

use crate::machine::contention::{
    check_task_scope_overlap, is_task_claimed_unfinished, task_bound_worktree, ScopeContention,
};
use crate::machine::graph::{build_preconditions, container_scope};
use crate::machine::inputs::{ExtendScopeInput, MachineProfileInput};
use crate::types::{
    GateNodeRecord, IsolationMode, NodeKind, NodeStatus, NodeStatusPatch, RunGraphSnapshot,
    TransitionPlan, ValidatedObservations,
};
use crate::workflow::ResolvedWorkflow;
use acdd_core::errors::{AcddError, ErrorCode};
use acdd_core::path_policy::{is_valid_scope_glob, normalize_rel_path, scopes_overlap};
use acdd_core::spec::{ExtendedScopeEntry, SpecDocument};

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
    policy: &acdd_core::path_policy::WorkspacePathPolicy,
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
pub(crate) fn within_owners(
    policy: &acdd_core::path_policy::WorkspacePathPolicy,
    norm: &str,
    owners: &[String],
) -> bool {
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
    policy: &acdd_core::path_policy::WorkspacePathPolicy,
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
    policy: &acdd_core::path_policy::WorkspacePathPolicy,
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
    let policy = acdd_core::path_policy::WorkspacePathPolicy::default();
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
    policy: &acdd_core::path_policy::WorkspacePathPolicy,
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
