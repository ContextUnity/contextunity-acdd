use super::archive::relax_need_for_node;
use super::archive::RecoveredArchiveGitState;
use super::freshness::ensure_fresh_trace;
use crate::git_ops::integrate::verify_tasks_integrated_with_mode;
use crate::git_ops::snapshot::{current_scope_tree, diff_scope_changed_paths};
use crate::machine::graph::is_post_task_root_node;
use crate::machine::verify::detect_scope_violations;
use crate::machine::MachineProfileInput;
use crate::store::traits::StateBackend;
use crate::types::{
    GateNodeRecord, NodeKind, NodeStatus, RunGraphSnapshot, SaveAction, ValidatedObservations,
};
use crate::usecases::config::StateEngineConfig;
use crate::usecases::deps::collect_external_satisfied_deps;
use crate::usecases::dto::SubmitReq;
use crate::usecases::lifecycle::collect_integration_inputs;
use crate::workflow::schema::{HandoffScopeMode, SavePolicy};
use crate::workflow::ResolvedWorkflow;
use acdd_core::contracts::ids::{NodeCursor, TreeOid};
use acdd_core::errors::{AcddError, ErrorCode};
use acdd_core::path_policy::WorkspacePathPolicy;
use std::path::Path;

pub(super) fn workflow_uses_diff(gates: &[crate::machine::MachineGateDef]) -> bool {
    gates.iter().any(|g| {
        g.when
            .as_deref()
            .and_then(|w| crate::workflow::when::WhenExpr::parse(w).ok())
            .is_some_and(|e| e.references_diff())
            || workflow_uses_diff(&g.children)
            || g.swarm
                .as_ref()
                .is_some_and(|sw| workflow_uses_diff(&sw.gates))
    })
}

#[allow(clippy::too_many_arguments)]
pub(super) fn prepare_submit_observations<'m>(
    config: &StateEngineConfig,
    backend: &dyn StateBackend,
    snapshot: &RunGraphSnapshot,
    resolved_profile: &ResolvedWorkflow,
    machine_profile: &'m MachineProfileInput,
    node: &GateNodeRecord,
    machine_gate: &crate::machine::MachineGateDef,
    cursor: &NodeCursor,
    target_worktree: &Path,
    admitted_scope: &[String],
    current_tree: &TreeOid,
    policy: &WorkspacePathPolicy,
    recovered: Option<&RecoveredArchiveGitState>,
    req: &SubmitReq,
    verified_hint: Option<&(TreeOid, String)>,
    lock_free: bool,
) -> Result<
    (
        ValidatedObservations,
        Option<String>,
        std::borrow::Cow<'m, MachineProfileInput>,
    ),
    AcddError,
> {
    if recovered.is_some_and(|rec| rec.already_committed) {
        let mut relaxed = machine_profile.clone();
        relax_need_for_node(&mut relaxed, &node.gate_id);
        let obs = ValidatedObservations {
            current_tree: Some(current_tree.clone()),
            now_utc: acdd_core::platform::telemetry::now_utc_iso_ms(),
            ..ValidatedObservations::default()
        };
        return Ok((obs, None, std::borrow::Cow::Owned(relaxed)));
    }

    let has_real_claim_tree = node
        .claim_tree
        .as_ref()
        .is_some_and(|t| t.as_str().bytes().any(|b| b != b'0'));
    let mut scope_changed_paths = if lock_free {
        Vec::new()
    } else {
        diff_scope_changed_paths(
            target_worktree,
            node.isolation,
            node.baseline_commit.as_ref(),
            node.claim_tree.as_ref(),
            policy,
        )?
    };
    if let Some(rec) = recovered {
        scope_changed_paths.retain(|p| p != &rec.archive_rel);
    }
    let is_unscoped_root =
        node.task_ref.is_none() && node.kind == NodeKind::Gate && admitted_scope.is_empty();
    let scope_obs = ValidatedObservations {
        current_tree: Some(current_tree.clone()),
        changed_paths: scope_changed_paths.clone(),
        path_policy: Some(policy.clone()),
        now_utc: acdd_core::platform::telemetry::now_utc_iso_ms(),
        ..ValidatedObservations::default()
    };
    let scope_mode = crate::machine::scope::effective_scope_mode(snapshot, node);
    let scope_violations = detect_scope_violations(
        snapshot,
        machine_profile,
        &scope_obs,
        admitted_scope,
        is_unscoped_root,
        scope_mode,
    );
    if !scope_violations.is_empty() {
        return Err(AcddError::new(
            ErrorCode::OutOfScopeChanges,
            format!(
                "cannot submit '{}': working tree has out-of-scope changes: {}",
                node.node_id,
                scope_violations.join(", ")
            ),
        ));
    }

    if node.status != NodeStatus::InProgress || node.claim_revision == 0 {
        return Err(AcddError::new(
            ErrorCode::StaleClaimRevision,
            format!(
                "node '{}' must be in_progress with an active claim before submit (status: {}, claim_revision: {})",
                node.node_id, node.status, node.claim_revision
            ),
        ));
    }
    if node.worker_id.as_ref() != Some(&req.worker_id) {
        return Err(AcddError::new(
            ErrorCode::TaskAlreadyClaimed,
            format!("node '{}' is claimed by another worker", node.node_id),
        ));
    }
    if req
        .claim_revision
        .is_some_and(|expected| expected != node.claim_revision)
    {
        return Err(AcddError::new(
            ErrorCode::StaleClaimRevision,
            format!(
                "submit claim_revision does not match active claim_revision {} on '{}'",
                node.claim_revision, node.node_id
            ),
        ));
    }

    let expected_digest = ensure_fresh_trace(
        backend,
        snapshot,
        resolved_profile,
        machine_profile,
        node,
        machine_gate,
        cursor,
        admitted_scope,
        current_tree,
        &scope_changed_paths,
        policy,
        req,
        verified_hint,
    )?;

    let changed_paths = if lock_free && workflow_uses_diff(&machine_profile.gates) {
        if has_real_claim_tree {
            diff_scope_changed_paths(
                target_worktree,
                node.isolation,
                node.baseline_commit.as_ref(),
                node.claim_tree.as_ref(),
                policy,
            )?
        } else if let Some(ref base) = node.baseline_commit {
            diff_scope_changed_paths(
                target_worktree,
                crate::types::IsolationMode::Worktree,
                Some(base),
                None,
                policy,
            )?
        } else if let Ok(head_oid) = crate::git_ops::commit::current_head_commit(target_worktree) {
            diff_scope_changed_paths(
                target_worktree,
                crate::types::IsolationMode::Worktree,
                Some(&head_oid),
                None,
                policy,
            )?
        } else {
            Vec::new()
        }
    } else {
        scope_changed_paths
    };

    let closes_container = machine_profile.gate_closes_container(snapshot, node, machine_gate);
    let unintegrated_tasks = if closes_container && is_post_task_root_node(snapshot, node) {
        let inputs = collect_integration_inputs(snapshot);
        let scope_mode = match &machine_gate.save {
            SavePolicy::Handoff(h) => h.scope_mode.unwrap_or_default(),
            _ => HandoffScopeMode::Lazy,
        };
        verify_tasks_integrated_with_mode(
            &snapshot.run.run_id,
            target_worktree,
            &inputs,
            scope_mode,
        )?
    } else {
        Vec::new()
    };
    let external_satisfied_deps = collect_external_satisfied_deps(config, snapshot)?;
    let container_tree = if lock_free
        || (admitted_scope.is_empty() && machine_gate.save.post_action() != SaveAction::Snapshot)
    {
        None
    } else {
        Some(current_scope_tree(
            target_worktree,
            Some(admitted_scope),
            policy,
        )?)
    };
    let needs_pred_live_tree = current_tree.as_str().bytes().all(|b| b == b'0')
        && machine_gate.need.iter().any(|sel| {
            crate::machine::submit::resolve_need_targets(snapshot, node, sel).is_ok_and(|preds| {
                preds.iter().any(|pred| {
                    pred.status == NodeStatus::Completed
                        && pred
                            .accepted_tree
                            .as_ref()
                            .is_some_and(|t| t.as_str().bytes().any(|b| b != b'0'))
                })
            })
        });
    let predecessor_live_tree = if needs_pred_live_tree {
        Some(current_scope_tree(target_worktree, None, policy)?)
    } else {
        None
    };
    let obs = ValidatedObservations {
        current_tree: Some(current_tree.clone()),
        predecessor_live_tree,
        container_tree,
        changed_paths,
        out_of_scope_paths: Vec::new(),
        unintegrated_tasks,
        external_satisfied_deps,
        external_deps_authoritative: true,
        path_policy: Some(policy.clone()),
        budget_test_facts: None,
        now_utc: acdd_core::platform::telemetry::now_utc_iso_ms(),
    };
    Ok((
        obs,
        expected_digest,
        std::borrow::Cow::Borrowed(machine_profile),
    ))
}
