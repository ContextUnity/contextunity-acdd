//! Gate submission orchestration (`submit`): freshness checks, `need:` stale-marking,
//! `save.post` (`none | commit | snapshot`), stateless archive retry,
//! and atomic `archive_and_prune_run` + post-commit cleanup.

mod archive;
mod budget;
mod evaluation;
mod freshness;
pub use budget::{compute_scoped_prod_net_loc, git_blobs_at_paths, git_diff_z, parse_numstat};
pub(crate) use freshness::save_none_verify_paths;
mod observations;
mod post_save;

use crate::git_ops::snapshot::{current_scope_tree, remove_confined_file};
use crate::git_ops::worktree::RepoWorktreeLayout;
use crate::machine::{container_scope, SubmitInput};
use crate::store::traits::{exec_tx_with, StateBackend};
use crate::types::{ArtifactKind, NodeKind, NodeStatus, RunStatus, SubmitAction, TransitionPlan};
use crate::usecases::config::StateEngineConfig;
use crate::usecases::dto::{SubmitReq, SubmitResp};
use crate::usecases::lifecycle::{
    acquire_repo_lock, append_trace_event, ensure_state_enabled, load_active_run_graph,
    parse_cursor_for_snapshot, primary_workspace_root, resolve_bound_node_worktree,
    resolve_repo_layout_optional, with_repo_lock_and_maintenance, LoadedRunGraph,
};
use crate::usecases::queries::find_profile_gate_def_for_node;
use crate::usecases::verify::find_machine_gate;
use acdd_core::contracts::ids::{CommitOid, NodeCursor, TreeOid};
use acdd_core::errors::{AcddError, ErrorCode};
use acdd_core::fs::checked_child;
use acdd_core::ports::{BudgetTestFacts, CompositeDomainProvider};
use acdd_spec::Receipt;
use serde_json::json;
use std::path::Path;

use archive::{finalize_with_prune, probe_interrupted_archive};
use budget::{collect_budget_test_facts, enforce_blueprint_max_net_loc};
use evaluation::{
    apply_swarm_plan_tx, collect_unblocked_cursors, eval_submit_with_swarm_or_mark_stale,
    handle_reject,
};
use freshness::{inspect_submit_preflight, observe_existing_trace_freshness};
use observations::prepare_submit_observations;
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
                None,
            )
        })?;
        backend.after_commit_maintenance()?;
        return Ok(resp);
    }

    if req.action == SubmitAction::Reject {
        return with_repo_lock_and_maintenance(config, backend, |_primary, layout| {
            submit_holding_repo_lock(config, backend, layout, req, None, None)
        });
    }

    let primary = primary_workspace_root(config);
    let layout = resolve_repo_layout_optional(&primary)?;

    // Phase 1 (short `repo.lock`): preflight claim, immutable/scope state, and existing trace candidate.
    let pre_lock = acquire_repo_lock(layout.as_ref())?;
    let preflight = inspect_submit_preflight(config, backend, &primary, &req, None, false)?;
    drop(pre_lock);

    // Phase 2 (no `repo.lock`): check domain freshness without running verification and read the content-bound
    // test facts of the submit budget from the exact baseline and candidate blobs.
    let (verified_hint, budget_facts) = if let Some(pf) = preflight {
        let budget_facts = collect_budget_test_facts(provider, &pf);
        let fresh_digest = match pf.existing_fresh {
            Some(ref tr) => observe_existing_trace_freshness(provider, &pf, &req, tr)?,
            None => None,
        };
        (
            fresh_digest.map(|digest| (pf.current_tree, digest)),
            budget_facts,
        )
    } else {
        (None, None)
    };

    // Phase 3 (`repo.lock` + maintenance): final CAS checks, scoped commit/snapshot/archive, SQLite commit.
    with_repo_lock_and_maintenance(config, backend, |_primary, lock_layout| {
        submit_holding_repo_lock(
            config,
            backend,
            lock_layout,
            req,
            verified_hint.as_ref(),
            budget_facts,
        )
    })
}

/// Core `submit` implementation executed while `repo.lock` is held.
fn submit_holding_repo_lock(
    config: &StateEngineConfig,
    backend: &dyn StateBackend,
    layout: Option<&RepoWorktreeLayout>,
    req: SubmitReq,
    verified_hint: Option<&(TreeOid, String)>,
    budget_facts: Option<BudgetTestFacts>,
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
        budget_facts,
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
    budget_facts: Option<BudgetTestFacts>,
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

    let (mut obs, expected_digest, effective_machine_profile) = prepare_submit_observations(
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
    obs.budget_test_facts = budget_facts;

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
        rejection_findings: None,
        custom_evidence: req.custom_evidence.clone(),
        verified_invariants: req.verified_invariants.clone(),
        snapshot_commit,
        summary: req.summary.clone(),
    }
}

fn extract_receipt_from_plan(plan: &TransitionPlan) -> Option<Receipt> {
    plan.new_artifacts
        .iter()
        .find(|a| a.kind == ArtifactKind::Receipt)
        .and_then(|a| serde_json::from_str::<Receipt>(&a.payload_json).ok())
}
