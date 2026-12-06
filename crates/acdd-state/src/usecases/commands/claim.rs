//! `claim` command handler, worktree materialization, and context-reset checks.

use super::common::ensure_no_managed_worktree_collision;
use crate::context::{GateContextAssembler, SnapshotContextInput};
use crate::git_ops::commit::{current_branch_name, current_head_commit};
use crate::git_ops::snapshot::current_scope_tree;
use crate::git_ops::worktree::{
    canonicalize_macos_var, create_task_worktree, remove_worktree_and_branch, CreateWorktreeReq,
    RepoWorktreeLayout,
};
use crate::machine::{
    evaluate_transition, ClaimDecision, ClaimInput, TransitionInput, TransitionOutcome,
};
use crate::store::traits::{exec_tx_with, StateBackend};
use crate::types::{
    GateNodeRecord, IsolationMode, NodeKind, NodeStatus, NodeStatusPatch, NodeVersionExpectation,
    RunRecord, StoragePreconditions, TransitionPlan, ValidatedObservations, WorktreeLifecycle,
};
use crate::usecases::config::StateEngineConfig;
use crate::usecases::deps::collect_external_satisfied_deps;
use crate::usecases::dto::{ClaimReq, SwarmClaimReq};
use crate::usecases::lifecycle::{
    append_trace_event, auto_select_ready_cursor, compute_unintegrated_tasks,
    current_session_fingerprint, ensure_state_enabled, is_local_pid_alive, load_active_run_graph,
    parse_cursor_for_snapshot, primary_workspace_root, read_confined_utf8, resolve_node_worktree,
    with_repo_lock_and_maintenance, LoadedRunGraph,
};
use crate::usecases::queries::find_profile_gate_def_for_node;
use acdd_core::config::WORKTREES_DIR;
use acdd_core::errors::{AcddError, ErrorCode};
use acdd_core::format::sha256_hex;
use acdd_core::ids::TreeOid;
use acdd_core::ports::CompositeDomainProvider;
use acdd_core::telemetry::SpanId;
use serde_json::json;
use std::path::{Path, PathBuf};

pub(crate) fn handle_claim_dyn(
    config: &StateEngineConfig,
    backend: &dyn StateBackend,
    provider: &CompositeDomainProvider,
    req: ClaimReq,
) -> Result<crate::context::ClaimResp, AcddError> {
    handle_claim_with_container(config, backend, provider, req, None)
}

pub(crate) fn handle_swarm_claim_dyn(
    config: &StateEngineConfig,
    backend: &dyn StateBackend,
    provider: &CompositeDomainProvider,
    req: SwarmClaimReq,
) -> Result<crate::context::ClaimResp, AcddError> {
    handle_claim_with_container(
        config,
        backend,
        provider,
        req.claim,
        req.container.as_deref(),
    )
}

fn resolve_claim_cursor(
    snapshot: &crate::types::RunGraphSnapshot,
    sched_obs: &ValidatedObservations,
    node: Option<&str>,
    container: Option<&str>,
) -> Result<acdd_core::ids::NodeCursor, AcddError> {
    if let Some(raw) = node {
        return parse_cursor_for_snapshot(snapshot, raw);
    }
    crate::usecases::lifecycle::auto_select_ready_cursor_in(snapshot, sched_obs, container)
}

fn handle_claim_with_container(
    config: &StateEngineConfig,
    backend: &dyn StateBackend,
    provider: &CompositeDomainProvider,
    req: ClaimReq,
    container: Option<&str>,
) -> Result<crate::context::ClaimResp, AcddError> {
    ensure_state_enabled(config)?;
    let primary = primary_workspace_root(config);
    let has_git = crate::usecases::lifecycle::resolve_repo_layout_optional(&primary)?.is_some();

    let lock_free_resp = crate::usecases::submit::retry_on_backend_conflict(|| {
        let loaded =
            load_active_run_graph(config, backend, req.run.as_deref(), req.worktree.as_deref())?;
        let ext_deps = collect_external_satisfied_deps(config, &loaded.snapshot)?;
        let sched_obs = ValidatedObservations {
            external_satisfied_deps: ext_deps,
            external_deps_authoritative: true,
            now_utc: acdd_core::telemetry::now_utc_iso_ms(),
            ..ValidatedObservations::default()
        };
        let cursor =
            resolve_claim_cursor(&loaded.snapshot, &sched_obs, req.node.as_deref(), container)?;
        let node_id = cursor.to_node_id()?;
        let lock_free_save_none = loaded
            .snapshot
            .nodes
            .iter()
            .find(|n| n.node_id == node_id)
            .and_then(|node| {
                let gate_def =
                    find_profile_gate_def_for_node(&loaded.snapshot, &loaded.profile, node)?;
                if gate_def.save != crate::workflow::SavePolicy::None {
                    return Some(false);
                }
                let (_, _, create_wt_req) = plan_claim_worktree(
                    config,
                    &primary,
                    has_git,
                    &loaded,
                    node,
                    req.worktree.as_deref(),
                )
                .ok()?;
                Some(create_wt_req.is_none())
            })
            .unwrap_or(false);

        if !lock_free_save_none {
            return Ok(None);
        }
        let mut resolved_req = req.clone();
        resolved_req.node = Some(cursor.to_string());
        claim_with_loaded(
            config,
            backend,
            provider,
            None,
            &primary,
            resolved_req,
            loaded,
            has_git,
            true,
        )
        .map(Some)
    })?;

    if let Some(resp) = lock_free_resp {
        backend.after_commit_maintenance()?;
        return Ok(resp);
    }

    with_repo_lock_and_maintenance(config, backend, |primary, layout| {
        let loaded =
            load_active_run_graph(config, backend, req.run.as_deref(), req.worktree.as_deref())?;
        let ext_deps = collect_external_satisfied_deps(config, &loaded.snapshot)?;
        let sched_obs = ValidatedObservations {
            external_satisfied_deps: ext_deps,
            external_deps_authoritative: true,
            now_utc: acdd_core::telemetry::now_utc_iso_ms(),
            ..ValidatedObservations::default()
        };
        let cursor =
            resolve_claim_cursor(&loaded.snapshot, &sched_obs, req.node.as_deref(), container)?;
        let mut resolved_req = req.clone();
        resolved_req.node = Some(cursor.to_string());
        claim_with_loaded(
            config,
            backend,
            provider,
            layout,
            primary,
            resolved_req,
            loaded,
            layout.is_some(),
            false,
        )
    })
}

#[allow(clippy::too_many_arguments)]
fn claim_with_loaded(
    config: &StateEngineConfig,
    backend: &dyn StateBackend,
    provider: &CompositeDomainProvider,
    layout: Option<&RepoWorktreeLayout>,
    primary: &Path,
    req: ClaimReq,
    loaded: LoadedRunGraph,
    has_git: bool,
    lock_free: bool,
) -> Result<crate::context::ClaimResp, AcddError> {
    let run_id = loaded.snapshot.run.run_id.clone();
    let ext_deps = collect_external_satisfied_deps(config, &loaded.snapshot)?;
    let sched_obs_base = ValidatedObservations {
        external_satisfied_deps: ext_deps.clone(),
        external_deps_authoritative: true,
        now_utc: acdd_core::telemetry::now_utc_iso_ms(),
        ..ValidatedObservations::default()
    };
    let cursor = match req.node {
        Some(ref raw) => parse_cursor_for_snapshot(&loaded.snapshot, raw)?,
        None => auto_select_ready_cursor(&loaded.snapshot, &sched_obs_base)?,
    };
    let node_id = cursor.to_node_id()?;
    let node = loaded
        .snapshot
        .nodes
        .iter()
        .find(|n| n.node_id == node_id)
        .ok_or_else(|| {
            AcddError::new(
                ErrorCode::WorkflowSchemaInvalid,
                format!("node '{cursor}' does not exist in run '{run_id}'"),
            )
        })?;
    let need_unintegrated = !lock_free
        || (node.kind == NodeKind::RootGate
            && crate::machine::graph::is_post_task_root_node(&loaded.snapshot, node));
    let unintegrated_tasks = if need_unintegrated {
        compute_unintegrated_tasks(config, &loaded.snapshot)?
    } else {
        Vec::new()
    };
    let sched_obs = ValidatedObservations {
        unintegrated_tasks,
        ..sched_obs_base
    };
    let gate_def = find_profile_gate_def_for_node(&loaded.snapshot, &loaded.profile, node)
        .ok_or_else(|| {
            AcddError::new(
                ErrorCode::WorkflowSchemaInvalid,
                format!("no gate definition found for '{cursor}'"),
            )
        })?;
    let session_fp = req
        .session_fingerprint
        .clone()
        .or_else(|| Some(current_session_fingerprint()));
    let previous_local_pid_alive = if node.status == NodeStatus::InProgress {
        is_local_pid_alive(node.session_fingerprint.as_deref())
    } else {
        None
    };
    let span_id = SpanId::new().to_string();
    let (planned_wt, planned_branch, create_wt_req) = plan_claim_worktree(
        config,
        primary,
        has_git,
        &loaded,
        node,
        req.worktree.as_deref(),
    )?;
    if create_wt_req.is_some() {
        let precheck_input = ClaimInput {
            node_cursor: cursor.clone(),
            worker_id: req.worker_id.clone(),
            session_fingerprint: session_fp.clone(),
            worktree: canonicalize_macos_var(&planned_wt)
                .to_string_lossy()
                .into_owned(),
            branch: planned_branch.clone(),
            baseline_commit: None,
            claim_tree: TreeOid::new("0".repeat(40))?,
            span_id: span_id.clone(),
            force: req.force,
            steal_remote: req.steal_remote,
            previous_local_pid_alive,
        };
        let _ = evaluate_transition(
            &loaded.snapshot,
            &loaded.machine_profile,
            &sched_obs,
            &TransitionInput::Claim(precheck_input),
        )?;
    }
    let now_utc = sched_obs.now_utc.clone();

    let (target_worktree, target_branch, created_managed) = if let Some(ref wt_req) = create_wt_req
    {
        let run_wt = loaded.snapshot.run.worktree.as_deref().map(Path::new);
        let created = create_task_worktree(wt_req, run_wt)?;
        (
            canonicalize_macos_var(&created.worktree),
            Some(created.branch.clone()),
            Some((created.worktree, created.branch)),
        )
    } else {
        (canonicalize_macos_var(&planned_wt), planned_branch, None)
    };

    let result = (|| -> Result<crate::context::ClaimResp, AcddError> {
        ensure_claimed_spec_matches_run(&loaded.snapshot.run, &target_worktree)?;
        let policy = loaded.path_policy(config, backend, Some(&target_worktree))?;
        let skip_git_tree = lock_free
            && crate::usecases::verify::find_machine_gate(
                &loaded.snapshot,
                &loaded.machine_profile,
                node,
            )
            .is_ok_and(|g| {
                loaded
                    .machine_profile
                    .save_none_skips_git_tree(&loaded.snapshot, node, g)
            });
        let claim_tree = if skip_git_tree {
            TreeOid::new("0".repeat(40))?
        } else {
            current_scope_tree(&target_worktree, None, &policy)?
        };
        let baseline_commit = if !skip_git_tree && has_git {
            current_head_commit(&target_worktree).ok()
        } else {
            None
        };

        let claim_input = ClaimInput {
            node_cursor: cursor.clone(),
            worker_id: req.worker_id.clone(),
            session_fingerprint: session_fp,
            worktree: target_worktree.to_string_lossy().into_owned(),
            branch: target_branch,
            baseline_commit,
            claim_tree,
            span_id,
            force: req.force,
            steal_remote: req.steal_remote,
            previous_local_pid_alive,
        };

        let decision = evaluate_transition(
            &loaded.snapshot,
            &loaded.machine_profile,
            &sched_obs,
            &TransitionInput::Claim(claim_input),
        )?;
        let TransitionOutcome::Claim(decision) = decision else {
            unreachable!("Claim input always yields Claim outcome");
        };

        match *decision {
            ClaimDecision::Idempotent(existing) => {
                let ctx_req =
                    GateContextAssembler::build_request_from_snapshot(SnapshotContextInput {
                        config,
                        reader: backend,
                        snapshot: &loaded.snapshot,
                        node,
                        gate: &gate_def,
                        profile: &loaded.profile,
                        claim_revision: existing.claim_revision,
                        worker_id: req.worker_id,
                        worktree: target_worktree,
                        candidate_tree: existing.claim_tree,
                        path_policy: policy,
                        primary,
                        detail: req.detail,
                    })?;
                let swarm_state = backend.load_swarm_runtime_state(&loaded.snapshot.run.run_id)?;
                let inputs = swarm_state
                    .node_inputs
                    .get(&node.node_id)
                    .or(swarm_state.run_inputs.as_ref());
                GateContextAssembler::assemble_with_envelope_budget(
                    &ctx_req,
                    provider,
                    inputs,
                    config.claim_envelope_budget.as_ref(),
                )
            }
            ClaimDecision::Admit { claim, transition } => {
                // Assemble full gate context BEFORE committing irreversible claim state so
                // budget/provider failures leave SQLite untouched and trigger worktree rollback.
                let mut candidate_node = (*node).clone();
                candidate_node.status = NodeStatus::InProgress;
                candidate_node.claim_revision = claim.claim_revision;
                candidate_node.worker_id = Some(claim.worker_id.clone());
                candidate_node.session_fingerprint = claim.session_fingerprint.clone();
                candidate_node.worktree = Some(claim.worktree.clone());
                candidate_node.branch = claim.branch.clone();
                candidate_node.baseline_commit = claim.baseline_commit.clone();
                candidate_node.claim_tree = Some(claim.claim_tree.clone());
                candidate_node.active_span_id = Some(claim.span_id.clone());

                let ctx_req =
                    GateContextAssembler::build_request_from_snapshot(SnapshotContextInput {
                        config,
                        reader: backend,
                        snapshot: &loaded.snapshot,
                        node: &candidate_node,
                        gate: &gate_def,
                        profile: &loaded.profile,
                        claim_revision: claim.claim_revision,
                        worker_id: req.worker_id,
                        worktree: target_worktree,
                        candidate_tree: claim.claim_tree.clone(),
                        path_policy: policy,
                        primary,
                        detail: req.detail,
                    })?;
                let swarm_state = backend.load_swarm_runtime_state(&loaded.snapshot.run.run_id)?;
                let inputs = swarm_state
                    .node_inputs
                    .get(&candidate_node.node_id)
                    .or(swarm_state.run_inputs.as_ref());
                let claim_resp = GateContextAssembler::assemble_with_envelope_budget(
                    &ctx_req,
                    provider,
                    inputs,
                    config.claim_envelope_budget.as_ref(),
                )?;

                let parent_patches: Vec<NodeStatusPatch> = transition
                    .node_patches
                    .iter()
                    .filter(|p| p.node_id != claim.node_id)
                    .cloned()
                    .collect();

                exec_tx_with(backend, |tx| {
                    tx.admit_claim(
                        &loaded.snapshot.run.run_id,
                        &transition.preconditions,
                        &claim,
                    )?;
                    if !parent_patches.is_empty() {
                        let parent_versions: Vec<NodeVersionExpectation> = parent_patches
                            .iter()
                            .filter_map(|p| {
                                loaded
                                    .snapshot
                                    .nodes
                                    .iter()
                                    .find(|n| n.node_id == p.node_id)
                                    .map(|n| NodeVersionExpectation {
                                        node_id: n.node_id.clone(),
                                        expected_version: n.node_version,
                                    })
                            })
                            .collect();
                        let parent_plan = TransitionPlan {
                            preconditions: StoragePreconditions {
                                expected_run_generation: loaded.snapshot.run.generation + 1,
                                expected_node_versions: parent_versions,
                                expected_claim_revision: None,
                                expected_contract_revision: None,
                                expected_worker_id: None,
                                required_predecessor_trees: Vec::new(),
                            },
                            bump_run_generation: false,
                            new_run_status: None,
                            new_root_cycle_count: None,
                            completed_at: None,
                            node_patches: parent_patches,
                            dependency_patches: Vec::new(),
                            claim_patches: Vec::new(),
                            new_artifacts: Vec::new(),
                            new_blackboard: Vec::new(),
                            blackboard_patches: Vec::new(),
                            new_subtasks: Vec::new(),
                            significant_transition: true,
                        };
                        tx.apply_transition_plan(&loaded.snapshot.run.run_id, &parent_plan)?;
                    }
                    Ok(())
                })?;

                Ok(claim_resp)
            }
        }
    })();

    let claim_resp = match result {
        Ok(resp) => resp,
        Err(err) => {
            if let Some((wt, br)) = created_managed {
                let _ = remove_worktree_and_branch(primary, Some(&wt), Some(&br), true);
            }
            return Err(err);
        }
    };

    let _ = append_trace_event(
        layout,
        primary,
        &run_id,
        &json!({
            "kind": "gate_claim",
            "run_id": run_id.as_str(),
            "node_cursor": claim_resp.node_cursor.to_string(),
            "claim_revision": claim_resp.claim_revision,
            "worker_id": claim_resp.worker_id.as_str(),
            "worktree": claim_resp.worktree,
            "session_action": claim_resp.session_action,
            "session_reason": claim_resp.session_reason.as_deref(),
            "timestamp": now_utc,
        }),
    );

    Ok(claim_resp)
}

/// Fail closed when the run spec present in the claimed worktree differs from the run's
/// `spec_digest` (a manual worktree without the spec file has no divergent copy to reject).
fn ensure_claimed_spec_matches_run(run: &RunRecord, worktree: &Path) -> Result<(), AcddError> {
    let Some(rel) = run.spec_path.as_deref().filter(|_| !run.is_ephemeral) else {
        return Ok(());
    };
    // Only a genuinely absent path is skipped; symlinks and non-files fail closed below.
    if std::fs::symlink_metadata(worktree.join(rel))
        .is_err_and(|e| e.kind() == std::io::ErrorKind::NotFound)
    {
        return Ok(());
    }
    let raw = read_confined_utf8(worktree, rel)?;
    if sha256_hex(raw.as_bytes()) == run.spec_digest {
        return Ok(());
    }
    Err(AcddError::new(
        ErrorCode::SpecSchemaInvalid,
        format!(
            "spec '{rel}' in claimed worktree '{}' does not match the run spec digest",
            worktree.display()
        ),
    )
    .with_hint("rebase the task branch onto the run branch (which carries the synced spec), or amend the spec in the run worktree and run `acdd sync`"))
}

fn plan_claim_worktree(
    config: &StateEngineConfig,
    primary: &Path,
    has_git: bool,
    loaded: &LoadedRunGraph,
    node: &GateNodeRecord,
    override_wt: Option<&Path>,
) -> Result<(PathBuf, Option<String>, Option<CreateWorktreeReq>), AcddError> {
    let snapshot = &loaded.snapshot;
    let profile = &loaded.profile;
    if let Some(wt) = override_wt {
        let canon = canonicalize_macos_var(wt);
        let branch = if has_git && canon.exists() {
            current_branch_name(&canon)?
        } else {
            node.branch.clone()
        };
        if profile.git.worktrees == WorktreeLifecycle::Managed {
            let parent_wt = node.parent_id.as_deref().and_then(|pid| {
                snapshot
                    .nodes
                    .iter()
                    .find(|n| n.node_id == pid)
                    .and_then(|p| p.worktree.as_deref())
            });
            let existing = node
                .worktree
                .as_deref()
                .or(parent_wt)
                .or(snapshot.run.worktree.as_deref());
            ensure_no_managed_worktree_collision(
                primary,
                snapshot.run.run_name.as_str(),
                &canon,
                branch.as_deref(),
                existing,
            )?;
        }
        return Ok((canon, branch, None));
    }

    if let Some(ref wt) = node.worktree {
        let p = canonicalize_macos_var(Path::new(wt));
        return Ok((p, node.branch.clone(), None));
    }

    if node.kind == NodeKind::TaskGate {
        if let Some(ref pid) = node.parent_id {
            if let Some(parent_task) = snapshot.nodes.iter().find(|n| &n.node_id == pid) {
                if let Some(ref pwt) = parent_task.worktree {
                    let p = canonicalize_macos_var(Path::new(pwt));
                    return Ok((p, parent_task.branch.clone(), None));
                }
                let is_mutating_gate = find_profile_gate_def_for_node(snapshot, profile, node)
                    .is_some_and(|g| g.save != crate::workflow::SavePolicy::None);
                if has_git
                    && is_mutating_gate
                    && snapshot.run.isolation == IsolationMode::Worktree
                    && profile.git.worktrees == WorktreeLifecycle::Managed
                {
                    if let Some(ref tref) = parent_task.task_ref {
                        let wt_path = primary
                            .join(WORKTREES_DIR)
                            .join(format!("{}-{tref}", snapshot.run.run_name));
                        let canon_wt = canonicalize_macos_var(&wt_path);
                        let branch_name = format!("task/{}-{tref}", snapshot.run.run_name);
                        let base_ref = snapshot
                            .run
                            .branch
                            .as_deref()
                            .or(snapshot.run.target_base.as_deref())
                            .unwrap_or("HEAD")
                            .to_owned();
                        let copy_paths: Vec<String> =
                            snapshot.run.spec_path.iter().cloned().collect();
                        return Ok((
                            canon_wt,
                            Some(branch_name.clone()),
                            Some(CreateWorktreeReq {
                                primary_worktree: primary.to_path_buf(),
                                worktree_path: wt_path,
                                branch_name,
                                base_ref,
                                copy_uncommitted_paths: copy_paths,
                            }),
                        ));
                    }
                }
            }
        }
    }

    let wt = resolve_node_worktree(config, &snapshot.run, node, None);
    let branch = if has_git && wt.exists() {
        current_branch_name(&wt)?
    } else {
        snapshot.run.branch.clone()
    };
    Ok((wt, branch, None))
}
