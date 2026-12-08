//! Gate submission orchestration (`submit`): freshness checks, `need:` stale-marking,
//! `save.post` (`none | commit | snapshot`), stateless archive retry,
//! and atomic `archive_and_prune_run` + post-commit cleanup.

mod archive;
mod budget;
mod freshness;

pub use budget::{compute_scoped_prod_net_loc, git_diff_z, is_test_path, parse_numstat};
pub(crate) use freshness::save_none_verify_paths;
mod post_save;

use self::archive::RecoveredArchiveGitState;
use crate::git_ops::integrate::verify_tasks_integrated_with_mode;
use crate::git_ops::snapshot::{
    current_scope_tree, diff_scope_changed_paths, remove_confined_file,
};
use crate::git_ops::worktree::RepoWorktreeLayout;
use crate::machine::graph::is_post_task_root_node;
use crate::machine::verify::detect_scope_violations;
use crate::machine::{
    container_scope, MachineProfileInput, SubmitEvaluation, SubmitInput, SwarmSubmitEvaluation,
};
use crate::store::traits::{exec_tx_with, StateBackend};
use crate::types::{
    ArtifactKind, GateNodeRecord, NodeKind, NodeStatus, RunGraphSnapshot, RunStatus, SaveAction,
    SubmitAction, TransitionPlan, ValidatedObservations,
};
use crate::usecases::config::StateEngineConfig;
use crate::usecases::deps::collect_external_satisfied_deps;
use crate::usecases::dto::{SubmitReq, SubmitResp};
use crate::usecases::lifecycle::{
    acquire_repo_lock, append_trace_event, collect_integration_inputs, ensure_state_enabled,
    load_active_run_graph, parse_cursor_for_snapshot, primary_workspace_root,
    resolve_bound_node_worktree, resolve_repo_layout_optional, with_repo_lock_and_maintenance,
    LoadedRunGraph,
};
use crate::usecases::queries::find_profile_gate_def_for_node;
use crate::usecases::verify::find_machine_gate;
use crate::workflow::schema::{HandoffScopeMode, SavePolicy};
use crate::workflow::ResolvedWorkflow;
use acdd_core::errors::{AcddError, ErrorCode};
use acdd_core::fs::checked_child;
use acdd_core::ids::{CommitOid, NodeCursor, TreeOid};
use acdd_core::path_policy::WorkspacePathPolicy;
use acdd_core::ports::CompositeDomainProvider;
use acdd_spec::Receipt;
use serde_json::json;
use std::path::Path;

use archive::{finalize_with_prune, probe_interrupted_archive, relax_need_for_node};
use budget::enforce_blueprint_max_net_loc;
use freshness::{ensure_fresh_trace, inspect_submit_preflight, observe_existing_trace_freshness};
use post_save::{attach_container_blackboard_cleanup, execute_post_save_git};

/// Bounded retry for lock-free `save: none` SQLite CAS collisions (`ErrorCode::BackendConflict`).
pub(crate) fn retry_on_backend_conflict<T>(
    mut op: impl FnMut() -> Result<T, AcddError>,
) -> Result<T, AcddError> {
    const MAX_CAS_RETRIES: usize = 32;
    let mut attempt = 0usize;
    loop {
        match op() {
            Ok(val) => return Ok(val),
            Err(err) if err.code == ErrorCode::BackendConflict && attempt + 1 < MAX_CAS_RETRIES => {
                attempt += 1;
            }
            Err(err) => return Err(err),
        }
    }
}

pub(crate) fn handle_submit_dyn(
    config: &StateEngineConfig,
    backend: &dyn StateBackend,
    provider: &CompositeDomainProvider,
    req: SubmitReq,
) -> Result<SubmitResp, AcddError> {
    ensure_state_enabled(config)?;
    let primary = primary_workspace_root(config);
    let inspect_flags = |loaded_opt: Option<&LoadedRunGraph>| -> (bool, bool, bool) {
        loaded_opt
            .and_then(|loaded| {
                let cursor = parse_cursor_for_snapshot(&loaded.snapshot, &req.node).ok()?;
                let node_id = cursor.to_node_id().ok()?;
                let node = loaded
                    .snapshot
                    .nodes
                    .iter()
                    .find(|n| n.node_id == node_id)?;
                let gate =
                    find_machine_gate(&loaded.snapshot, &loaded.machine_profile, node).ok()?;
                let is_none = gate.save == crate::workflow::SavePolicy::None;
                let skip_tree =
                    loaded
                        .machine_profile
                        .save_none_skips_git_tree(&loaded.snapshot, node, gate);
                let closes =
                    loaded
                        .machine_profile
                        .gate_closes_container(&loaded.snapshot, node, gate);
                Some((is_none, skip_tree, closes))
            })
            .unwrap_or((false, false, false))
    };
    let resolve_save_none = || {
        let loaded_opt =
            load_active_run_graph(config, backend, req.run.as_deref(), req.worktree.as_deref())
                .ok();
        let (is_save_none, skip_git_tree, closes_container) = inspect_flags(loaded_opt.as_ref());
        (loaded_opt, is_save_none, skip_git_tree, closes_container)
    };

    let (initial_loaded, is_save_none, _, _) = resolve_save_none();

    if is_save_none {
        let trace_layout = resolve_repo_layout_optional(&primary)?;
        let mut first_loaded = Some(initial_loaded);
        let resp = retry_on_backend_conflict(|| {
            let (loaded_opt, _, skip_git_tree, _closes_container) = match first_loaded.take() {
                Some(l) => {
                    let (is_none, skip_tree, closes) = inspect_flags(l.as_ref());
                    (l, is_none, skip_tree, closes)
                }
                None => resolve_save_none(),
            };
            let verified_hint = if req.action == SubmitAction::Pass {
                let preflight = inspect_submit_preflight(
                    config,
                    backend,
                    &primary,
                    &req,
                    loaded_opt.as_ref(),
                    skip_git_tree,
                )?;
                if let Some(pf) = preflight {
                    let fresh_digest = match pf.existing_fresh {
                        Some(ref tr) => observe_existing_trace_freshness(provider, &pf, &req, tr)?,
                        None => None,
                    };
                    fresh_digest.map(|digest| (pf.current_tree, digest))
                } else {
                    None
                }
            } else {
                None
            };
            submit_inner(
                config,
                backend,
                None,
                trace_layout.as_ref(),
                req.clone(),
                verified_hint.as_ref(),
                skip_git_tree,
                skip_git_tree,
                loaded_opt,
            )
        })?;
        backend.after_commit_maintenance()?;
        return Ok(resp);
    }

    if req.action == SubmitAction::Reject {
        return with_repo_lock_and_maintenance(config, backend, |_primary, layout| {
            submit_holding_repo_lock(config, backend, layout, req, None)
        });
    }

    let primary = primary_workspace_root(config);
    let layout = resolve_repo_layout_optional(&primary)?;

    // Phase 1 (short `repo.lock`): preflight claim, immutable/scope state, and existing trace candidate.
    let pre_lock = acquire_repo_lock(layout.as_ref())?;
    let preflight = inspect_submit_preflight(config, backend, &primary, &req, None, false)?;
    drop(pre_lock);

    // Phase 2 (no `repo.lock`): check domain freshness without running verification.
    let verified_hint = if let Some(pf) = preflight {
        let fresh_digest = match pf.existing_fresh {
            Some(ref tr) => observe_existing_trace_freshness(provider, &pf, &req, tr)?,
            None => None,
        };
        fresh_digest.map(|digest| (pf.current_tree, digest))
    } else {
        None
    };

    // Phase 3 (`repo.lock` + maintenance): final CAS checks, scoped commit/snapshot/archive, SQLite commit.
    with_repo_lock_and_maintenance(config, backend, |_primary, lock_layout| {
        submit_holding_repo_lock(config, backend, lock_layout, req, verified_hint.as_ref())
    })
}

fn workflow_uses_diff(gates: &[crate::machine::MachineGateDef]) -> bool {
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
fn prepare_submit_observations<'m>(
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
            now_utc: acdd_core::telemetry::now_utc_iso_ms(),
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
        now_utc: acdd_core::telemetry::now_utc_iso_ms(),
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
        now_utc: acdd_core::telemetry::now_utc_iso_ms(),
    };
    Ok((
        obs,
        expected_digest,
        std::borrow::Cow::Borrowed(machine_profile),
    ))
}

/// Core `submit` implementation executed while `repo.lock` is held.
pub(crate) fn submit_holding_repo_lock(
    config: &StateEngineConfig,
    backend: &dyn StateBackend,
    layout: Option<&RepoWorktreeLayout>,
    req: SubmitReq,
    verified_hint: Option<&(TreeOid, String)>,
) -> Result<SubmitResp, AcddError> {
    submit_inner(
        config,
        backend,
        layout,
        layout,
        req,
        verified_hint,
        false,
        false,
        None,
    )
}

#[allow(clippy::too_many_arguments)]
fn submit_inner(
    config: &StateEngineConfig,
    backend: &dyn StateBackend,
    locked_layout: Option<&RepoWorktreeLayout>,
    trace_layout: Option<&RepoWorktreeLayout>,
    req: SubmitReq,
    verified_hint: Option<&(TreeOid, String)>,
    skip_git_tree: bool,
    skip_post_save_git: bool,
    preloaded: Option<LoadedRunGraph>,
) -> Result<SubmitResp, AcddError> {
    let loaded = match preloaded {
        Some(l) => l,
        None => {
            load_active_run_graph(config, backend, req.run.as_deref(), req.worktree.as_deref())?
        }
    };
    let snapshot = loaded.snapshot;
    let resolved_profile = loaded.profile;
    let machine_profile = loaded.machine_profile;
    let cursor = parse_cursor_for_snapshot(&snapshot, &req.node)?;
    let node_id = cursor.to_node_id()?;

    if req.action == SubmitAction::Reject {
        return handle_reject(
            backend,
            trace_layout,
            config,
            &snapshot,
            &machine_profile,
            &cursor,
            req,
        );
    }

    let node = snapshot
        .nodes
        .iter()
        .find(|n| n.node_id == node_id)
        .ok_or_else(|| {
            AcddError::new(
                ErrorCode::WorkflowSchemaInvalid,
                format!(
                    "node '{node_id}' not found in run '{}'",
                    snapshot.run.run_id
                ),
            )
        })?;
    let _gate_def =
        find_profile_gate_def_for_node(&snapshot, &resolved_profile, node).ok_or_else(|| {
            AcddError::new(
                ErrorCode::WorkflowSchemaInvalid,
                format!("no gate definition found for '{cursor}'"),
            )
        })?;
    let machine_gate = find_machine_gate(&snapshot, &machine_profile, node)?;

    let primary = primary_workspace_root(config);
    let target_worktree =
        resolve_bound_node_worktree(config, &snapshot, node, req.worktree.as_deref())?;
    let policy = crate::usecases::lifecycle::build_path_policy(
        config,
        backend,
        &[],
        Some(&snapshot.run),
        Some(&target_worktree),
    )?;

    // Check stateless archive retry probe before trace/need checks when archive already landed before crash.
    let recovered = if skip_post_save_git {
        None
    } else {
        probe_interrupted_archive(
            config,
            backend,
            &snapshot,
            node,
            machine_gate,
            &target_worktree,
            &req,
            &policy,
        )?
    };

    let admitted_scope = container_scope(&snapshot, node);
    let current_tree = if skip_git_tree {
        TreeOid::new("0".repeat(40))?
    } else {
        match recovered.as_ref() {
            Some(rec) => rec.current_tree.clone(),
            None => current_scope_tree(&target_worktree, None, &policy)?,
        }
    };

    let (obs, expected_digest, effective_machine_profile) = prepare_submit_observations(
        config,
        backend,
        &snapshot,
        &resolved_profile,
        &machine_profile,
        node,
        machine_gate,
        &cursor,
        &target_worktree,
        &admitted_scope,
        &current_tree,
        &policy,
        recovered.as_ref(),
        &req,
        verified_hint,
        skip_git_tree,
    )?;

    let expected_scoped_tree = obs.container_tree.as_ref().unwrap_or(&current_tree);
    let was_recovered = recovered.is_some();
    let mut submit_input = make_submit_pass_input(&cursor, &req, expected_digest, None);
    let (committed_oid, archive_path_written, report_path_written) = if let Some(rec) = recovered {
        (rec.committed_oid, Some(rec.archive_rel), None)
    } else {
        // Pre-save pure evaluation before mutating Git state.
        let _ = eval_submit_with_swarm_or_mark_stale(
            config,
            backend,
            &snapshot,
            effective_machine_profile.as_ref(),
            &obs,
            &submit_input,
        )?;

        let is_reset_context_target = effective_machine_profile.gates.iter().any(|gate| {
            gate.swarm.as_ref().is_some_and(|sw| {
                sw.gates.iter().any(|g| {
                    g.fail
                        .as_ref()
                        .is_some_and(|f| f.resets_target(machine_gate.id.as_str()))
                })
            })
        });
        let closes_container =
            effective_machine_profile.gate_closes_container(&snapshot, node, machine_gate);
        let is_task_impl_gate = node.kind == NodeKind::Gate
            && node.task_ref.is_some()
            && !machine_gate.save.immutable()
            && !closes_container
            && machine_gate.independent_from.is_empty()
            && machine_gate.need.is_empty()
            && !is_reset_context_target;
        if is_task_impl_gate {
            enforce_blueprint_max_net_loc(
                config,
                backend,
                &snapshot,
                node,
                machine_gate,
                &target_worktree,
                &obs,
            )?;
        }

        if skip_post_save_git {
            (None, None, None)
        } else {
            execute_post_save_git(
                config,
                backend,
                locked_layout,
                &primary,
                &target_worktree,
                &snapshot,
                node,
                machine_gate,
                closes_container,
                &cursor,
                &admitted_scope,
                &machine_profile.protected_paths,
                &current_tree,
                expected_scoped_tree,
                &obs.now_utc,
                &req,
                &policy,
            )?
        }
    };

    // Single shared submit evaluation, container blackboard cleanup, and SQLite finalizer.
    submit_input.snapshot_commit = committed_oid.clone();
    let (mut plan, swarm_eval) = eval_submit_with_swarm_or_mark_stale(
        config,
        backend,
        &snapshot,
        effective_machine_profile.as_ref(),
        &obs,
        &submit_input,
    )?;

    let closes_container =
        effective_machine_profile.gate_closes_container(&snapshot, node, machine_gate);
    attach_container_blackboard_cleanup(
        config,
        backend,
        &snapshot,
        node,
        closes_container,
        &mut plan,
    )?;
    let emitted_receipt = extract_receipt_from_plan(&plan);

    let final_run_status = if machine_gate.save.prune() {
        finalize_with_prune(
            config,
            backend,
            locked_layout,
            &primary,
            &target_worktree,
            &snapshot,
            &plan,
            archive_path_written.clone(),
            committed_oid.clone(),
            &obs.now_utc,
        )?;
        RunStatus::Completed
    } else {
        exec_tx_with(backend, |tx| {
            apply_swarm_plan_tx(
                tx,
                &snapshot.run.run_id,
                &snapshot.run.spec_digest,
                &plan,
                &swarm_eval,
            )
        })?;
        plan.new_run_status.unwrap_or(snapshot.run.status)
    };

    if archive_path_written.is_some() && (was_recovered || committed_oid.is_none()) {
        if let Some(ref spec_rel) = snapshot.run.spec_path {
            if checked_child(&target_worktree, Path::new(spec_rel)).is_ok_and(|p| p.exists()) {
                remove_confined_file(&target_worktree, spec_rel)?;
            }
        }
    }

    let mut unblocked_nodes = collect_unblocked_cursors(&plan, &node_id)?;
    for added in &swarm_eval.added_nodes {
        if added.kind == NodeKind::Gate
            && added.task_ref.is_some()
            && added.status == NodeStatus::Ready
        {
            if let Ok(c) = NodeCursor::from_node_id(&added.node_id) {
                let s = c.to_string();
                if !unblocked_nodes.contains(&s) {
                    unblocked_nodes.push(s);
                }
            }
        }
    }

    let _ = append_trace_event(
        trace_layout,
        &primary,
        &snapshot.run.run_id,
        &json!({
            "kind": "gate_submit",
            "action": "pass",
            "run_id": snapshot.run.run_id.as_str(),
            "node_cursor": cursor.to_string(),
            "claim_revision": node.claim_revision,
            "committed_oid": committed_oid.as_ref().map(|c| c.as_str()),
            "archive_path": archive_path_written,
            "report_path": report_path_written,
            "timestamp": obs.now_utc,
        }),
    );

    let new_node_status = plan
        .node_patches
        .iter()
        .find(|p| p.node_id == node_id)
        .map(|p| p.new_status)
        .unwrap_or(NodeStatus::Completed);

    Ok(SubmitResp {
        run_id: snapshot.run.run_id,
        node_cursor: cursor,
        action: SubmitAction::Pass,
        new_node_status,
        run_status: final_run_status,
        committed_oid,
        receipt: emitted_receipt,
        archive_path: archive_path_written,
        report_path: report_path_written,
        unblocked_nodes,
    })
}

fn handle_reject(
    backend: &dyn StateBackend,
    trace_layout: Option<&RepoWorktreeLayout>,
    config: &StateEngineConfig,
    snapshot: &RunGraphSnapshot,
    machine_profile: &MachineProfileInput,
    cursor: &NodeCursor,
    req: SubmitReq,
) -> Result<SubmitResp, AcddError> {
    let node_id = cursor.to_node_id()?;
    if let Some(node) = snapshot.nodes.iter().find(|n| n.node_id == node_id) {
        let _ = resolve_bound_node_worktree(config, snapshot, node, req.worktree.as_deref())?;
    }
    let obs = ValidatedObservations {
        now_utc: acdd_core::telemetry::now_utc_iso_ms(),
        ..ValidatedObservations::default()
    };
    let input = SubmitInput {
        node_cursor: cursor.clone(),
        action: SubmitAction::Reject,
        worker_id: req.worker_id,
        claim_revision: req.claim_revision,
        expected_execution_digest: None,
        review_evidence: req.review_evidence,
        rejection_findings: req.rejection_findings,
        custom_evidence: req.custom_evidence,
        verified_invariants: Vec::new(),
        snapshot_commit: None,
        summary: req.summary,
    };

    let (plan, swarm_eval) = eval_submit_with_swarm_or_mark_stale(
        config,
        backend,
        snapshot,
        machine_profile,
        &obs,
        &input,
    )?;

    exec_tx_with(backend, |tx| {
        apply_swarm_plan_tx(
            tx,
            &snapshot.run.run_id,
            &snapshot.run.spec_digest,
            &plan,
            &swarm_eval,
        )
    })?;

    let new_node_status = plan
        .node_patches
        .iter()
        .find(|p| p.node_id == node_id)
        .map(|p| p.new_status)
        .unwrap_or(NodeStatus::Pending);
    let unblocked_nodes = collect_unblocked_cursors(&plan, &node_id)?;

    let primary = primary_workspace_root(config);
    let _ = append_trace_event(
        trace_layout,
        &primary,
        &snapshot.run.run_id,
        &json!({
            "kind": "gate_submit",
            "action": "reject",
            "run_id": snapshot.run.run_id.as_str(),
            "node_cursor": cursor.to_string(),
            "new_node_status": new_node_status.as_str(),
            "timestamp": obs.now_utc,
        }),
    );

    Ok(SubmitResp {
        run_id: snapshot.run.run_id.clone(),
        node_cursor: cursor.clone(),
        action: SubmitAction::Reject,
        new_node_status,
        run_status: snapshot.run.status,
        committed_oid: None,
        receipt: None,
        archive_path: None,
        report_path: None,
        unblocked_nodes,
    })
}

fn make_submit_pass_input(
    cursor: &NodeCursor,
    req: &SubmitReq,
    expected_execution_digest: Option<String>,
    snapshot_commit: Option<CommitOid>,
) -> SubmitInput {
    SubmitInput {
        node_cursor: cursor.clone(),
        action: SubmitAction::Pass,
        worker_id: req.worker_id.clone(),
        claim_revision: req.claim_revision,
        expected_execution_digest,
        review_evidence: req.review_evidence.clone(),
        rejection_findings: None,
        custom_evidence: req.custom_evidence.clone(),
        verified_invariants: req.verified_invariants.clone(),
        snapshot_commit,
        summary: req.summary.clone(),
    }
}

fn eval_submit_with_swarm_or_mark_stale(
    config: &StateEngineConfig,
    backend: &dyn StateBackend,
    snapshot: &RunGraphSnapshot,
    machine_profile: &MachineProfileInput,
    obs: &ValidatedObservations,
    input: &SubmitInput,
) -> Result<(TransitionPlan, SwarmSubmitEvaluation), AcddError> {
    let swarm_state = backend.load_swarm_runtime_state(&snapshot.run.run_id)?;
    let parsed_spec = snapshot.run.spec_path.as_deref().and_then(|rel| {
        let spec_root = crate::context::slices::run_spec_root(config, &snapshot.run);
        let cols = crate::usecases::lifecycle::effective_spec_collections(config);
        let raw = acdd_core::fs::read_confined_utf8(&spec_root, Path::new(rel)).ok()?;
        let (_, doc) = acdd_spec::discovery::parse_spec_at_relpath(&raw, rel, &cols).ok()?;
        let json = crate::machine::swarm::spec_to_json(&doc);
        let machine_spec = crate::usecases::commands::common::build_machine_spec_input(
            &doc,
            &snapshot.run.workspace,
            &snapshot.run.run_id,
            config,
        )
        .ok();
        Some((json, machine_spec))
    });
    let diff_json = crate::machine::swarm::build_diff_json(&obs.changed_paths);
    let swarm_ctx = crate::machine::swarm::SwarmEvalContext {
        spec_json: parsed_spec.as_ref().map(|(j, _)| j),
        spec_tasks: parsed_spec
            .as_ref()
            .and_then(|(_, m)| m.as_ref().map(|s| s.tasks.as_slice())),
        created_at: Some(&obs.now_utc),
        run_inputs: swarm_state.run_inputs.as_ref(),
        run_event: swarm_state.run_event.as_ref(),
        diff_json: Some(&diff_json),
        node_inputs: Some(&swarm_state.node_inputs),
        supervisor_interventions: Some(&swarm_state.supervisor_interventions),
    };
    let mut swarm_eval = crate::machine::submit::evaluate_submit_with_swarm(
        snapshot,
        machine_profile,
        obs,
        input,
        &swarm_ctx,
    )?;
    match swarm_eval.evaluation {
        SubmitEvaluation::Apply(mut plan) => {
            for patch in &plan.node_patches {
                if !matches!(
                    patch.new_status,
                    NodeStatus::Completed | NodeStatus::Escalated
                ) {
                    continue;
                }
                let Some(node) = snapshot.nodes.iter().find(|n| n.node_id == patch.node_id) else {
                    continue;
                };
                if node.kind != NodeKind::Container || node.node_id == "root:tasks#0" {
                    continue;
                }
                let mut mentions = vec!["@all".to_owned(), format!("@{}", node.node_id)];
                if let Ok(profile) =
                    crate::usecases::lifecycle::parse_profile_from_run(&snapshot.run)
                {
                    let (coord_agent, coord_container, _) =
                        crate::usecases::swarm_ops::resolve_nearest_coordinator_and_thread(
                            snapshot,
                            &profile,
                            Some(&node.node_id),
                        );
                    if let Some(coord) = coord_agent {
                        mentions.extend(crate::machine::swarm::coordinator_mentions(
                            &coord,
                            coord_container.as_deref(),
                        ));
                    }
                }
                plan.new_blackboard.push(crate::types::BlackboardRecord {
                    id: None,
                    run_id: snapshot.run.run_id.clone(),
                    node_id: Some(node.node_id.clone()),
                    recipient_node_id: None,
                    subtask_ref: None,
                    gate: Some(node.gate_id.clone()),
                    author: "system".to_owned(),
                    topic: crate::types::BlackboardTopic::Notes,
                    status: crate::types::BlackboardStatus::Open,
                    payload: format!(
                        "container_settled: {} status={}",
                        node.node_id,
                        patch.new_status.as_str()
                    ),
                    created_at: obs.now_utc.clone(),
                    mentions,
                    thread_id: Some(node.node_id.clone()),
                    seq: 0,
                });
            }
            swarm_eval.evaluation = SubmitEvaluation::Apply(plan.clone());
            Ok((plan, swarm_eval))
        }
        SubmitEvaluation::MarkStaleAndReject {
            stale_node_ids,
            preconditions,
            error,
        } => {
            exec_tx_with(backend, |tx| {
                tx.mark_nodes_stale(
                    &snapshot.run.run_id,
                    &preconditions,
                    &stale_node_ids,
                    &obs.now_utc,
                )
            })?;
            Err(error)
        }
    }
}

fn apply_swarm_plan_tx(
    tx: &mut dyn crate::store::traits::StateTx,
    run_id: &acdd_core::ids::RunId,
    spec_digest: &str,
    plan: &TransitionPlan,
    swarm_eval: &SwarmSubmitEvaluation,
) -> Result<(), AcddError> {
    if !swarm_eval.added_nodes.is_empty()
        || !swarm_eval.added_dependencies.is_empty()
        || !swarm_eval.seq_order_updates.is_empty()
    {
        let sync_plan = crate::machine::SyncPlan {
            transition: plan.clone(),
            added_nodes: swarm_eval.added_nodes.clone(),
            added_dependencies: swarm_eval.added_dependencies.clone(),
            removed_dependencies: Vec::new(),
            seq_order_updates: swarm_eval.seq_order_updates.clone(),
            spec_digest: spec_digest.to_owned(),
        };
        tx.apply_sync_plan(run_id, &sync_plan, None)?;
    } else {
        tx.apply_transition_plan(run_id, plan)?;
    }
    for (nid, val) in &swarm_eval.shard_inputs {
        tx.update_node_inputs(run_id, nid, Some(val))?;
    }
    for (cid, count) in &swarm_eval.supervisor_interventions {
        tx.update_supervisor_interventions(run_id, cid, *count)?;
    }
    Ok(())
}

fn extract_receipt_from_plan(plan: &TransitionPlan) -> Option<Receipt> {
    plan.new_artifacts
        .iter()
        .find(|a| a.kind == ArtifactKind::Receipt)
        .and_then(|a| serde_json::from_str::<Receipt>(&a.payload_json).ok())
}

fn collect_unblocked_cursors(
    plan: &TransitionPlan,
    submitted_node_id: &str,
) -> Result<Vec<String>, AcddError> {
    let mut out = Vec::new();
    for patch in &plan.node_patches {
        if patch.node_id != submitted_node_id && patch.new_status == NodeStatus::Ready {
            if let Ok(c) = NodeCursor::from_node_id(&patch.node_id) {
                out.push(c.to_string());
            }
        }
    }
    Ok(out)
}
