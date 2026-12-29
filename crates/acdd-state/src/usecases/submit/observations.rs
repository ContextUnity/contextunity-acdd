use super::archive::RecoveredArchiveGitState;
use super::freshness::ensure_fresh_trace;
use super::freshness::SubmitPreflight;
use crate::git_ops::integrate::verify_tasks_integrated_with_mode;
use crate::git_ops::snapshot::{current_scope_tree, diff_scope_changed_paths};
use crate::machine::gate::membrane::{detect_scope_violations, ScopeBarrierPolicy};
use crate::machine::graph::is_post_task_root_node;
use crate::machine::{MachineGateDef, MachineProfileInput};
use crate::types::{
    GateNodeRecord, NodeKind, NodeStatus, RunGraphSnapshot, SaveAction, ValidatedObservations,
};
use crate::usecases::deps::collect_external_satisfied_deps;
use crate::usecases::dto::SubmitReq;
use crate::usecases::lifecycle::collect_integration_inputs;
use crate::workflow::schema::{HandoffScopeMode, SavePolicy};
use acdd_core::contracts::ids::TreeOid;
use acdd_core::errors::{AcddError, ErrorCode};
use acdd_core::path_policy::WorkspacePathPolicy;
use std::path::Path;

pub(super) fn workflow_uses_diff(gates: &[crate::machine::MachineGateDef]) -> bool {
    gates.iter().any(|g| {
        g.when
            .as_deref()
            .and_then(|w| crate::workflow::when::WhenExpr::parse(w).ok()) // allow-discard: invalid `when` expr is rejected by workflow validation
            .is_some_and(|e| e.references_diff())
            || workflow_uses_diff(&g.children)
            || g.swarm
                .as_ref()
                .is_some_and(|sw| workflow_uses_diff(&sw.gates))
    })
}

fn validate_submit_claim_ownership(
    node: &GateNodeRecord,
    req: &SubmitReq,
) -> Result<(), AcddError> {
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
    Ok(())
}

fn resolve_lock_free_diff_paths(
    target_worktree: &Path,
    node: &GateNodeRecord,
    policy: &WorkspacePathPolicy,
    has_real_claim_tree: bool,
) -> Result<Vec<String>, AcddError> {
    if has_real_claim_tree {
        return diff_scope_changed_paths(
            target_worktree,
            node.isolation,
            node.baseline_commit.as_ref(),
            node.claim_tree.as_ref(),
            policy,
        );
    }
    if let Some(ref base) = node.baseline_commit {
        return diff_scope_changed_paths(
            target_worktree,
            crate::types::IsolationMode::Worktree,
            Some(base),
            None,
            policy,
        );
    }
    if crate::usecases::lifecycle::resolve_repo_layout_optional(target_worktree)?.is_some() {
        if let Some(head_oid) = crate::git_ops::commit::current_head_commit_opt(target_worktree)? {
            return diff_scope_changed_paths(
                target_worktree,
                crate::types::IsolationMode::Worktree,
                Some(&head_oid),
                None,
                policy,
            );
        }
    }
    Ok(Vec::new())
}

fn needs_predecessor_live_tree(
    snapshot: &RunGraphSnapshot,
    node: &GateNodeRecord,
    machine_gate: &MachineGateDef,
    current_tree: &TreeOid,
) -> bool {
    current_tree.as_str().bytes().all(|b| b == b'0')
        && machine_gate.need.iter().any(|req| {
            req.selectors().iter().any(|sel| {
                crate::machine::submit::resolve_need_targets(snapshot, node, sel).is_ok_and(
                    |preds| {
                        preds.iter().any(|pred| {
                            pred.status == NodeStatus::Completed
                                && pred
                                    .accepted_tree
                                    .as_ref()
                                    .is_some_and(|t| t.as_str().bytes().any(|b| b != b'0'))
                        })
                    },
                )
            })
        })
}

pub(super) fn prepare_submit_observations<'m>(
    pf: &SubmitPreflight<'m>,
    req: &SubmitReq,
    recovered: Option<&RecoveredArchiveGitState>,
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
    let SubmitPreflight {
        config,
        snapshot,
        machine_profile,
        node,
        machine_gate,
        ref target_worktree,
        ref admitted_scope,
        ref policy,
        ref current_tree,
        ..
    } = *pf;
    if recovered.is_some_and(|rec| rec.already_committed) {
        let mut relaxed = machine_profile.clone();
        relaxed.relax_need_for_gate(node.gate_id.as_str());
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
    let scope_mode = crate::machine::gate::membrane::effective_scope_mode(snapshot, node);
    let static_task_scope: &[String] = crate::machine::graph::find_shard_root(snapshot, node)
        .map_or(&[], |sr| sr.scope.as_slice());
    let scope_violations = detect_scope_violations(
        snapshot,
        machine_profile,
        &scope_obs,
        ScopeBarrierPolicy {
            admitted_scope,
            is_unscoped_root_gate: is_unscoped_root,
            scope_mode,
            gate_allow_protected: &machine_gate.allow_protected_paths,
            static_task_scope,
        },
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

    validate_submit_claim_ownership(node, req)?;

    let expected_digest = ensure_fresh_trace(pf, req, &scope_changed_paths, verified_hint)?;

    let changed_paths = if lock_free && workflow_uses_diff(&machine_profile.gates) {
        resolve_lock_free_diff_paths(target_worktree, node, policy, has_real_claim_tree)?
    } else {
        scope_changed_paths
    };

    let closes_container = machine_profile.gate_closes_container(snapshot, node, machine_gate)?;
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
    let predecessor_live_tree =
        if needs_predecessor_live_tree(snapshot, node, machine_gate, current_tree) {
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
