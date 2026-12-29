//! `claim` command handler, worktree materialization, and context-reset checks.

use super::common::ensure_no_managed_worktree_collision;
use crate::context::{GateContextAssembler, SnapshotContextInput};
use crate::git_ops::commit::current_branch_name;
use crate::git_ops::snapshot::current_scope_tree;
use crate::git_ops::worktree::{
    canonicalize_macos_var, create_task_worktree, remove_worktree_and_branch, CreateWorktreeReq,
    RepoWorktreeLayout,
};
use crate::machine::schedule::compute_schedule_with_specs;
use crate::machine::{
    evaluate_transition, ClaimDecision, ClaimInput, TransitionInput, TransitionOutcome,
};
use crate::observability::{
    ActiveClaimSnapshot, TelemetryTap, TraceEventKind, TraceRecord, STATE_SNAPSHOT_SCHEMA_VERSION,
};
use crate::store::traits::{exec_tx_with, StateBackend};
use crate::types::{
    ClaimInsertInput, GateNodeRecord, IsolationMode, NodeKind, NodeStatus, NodeStatusPatch,
    NodeVersionExpectation, RunGraphSnapshot, RunRecord, StoragePreconditions, TransitionEvent,
    TransitionEventEnvelope, TransitionPlan, ValidatedObservations, WorktreeLifecycle,
};
use crate::usecases::config::StateEngineConfig;
use crate::usecases::deps::collect_external_satisfied_deps;
use crate::usecases::dto::{ClaimReq, SwarmClaimReq};
use crate::usecases::lifecycle::{
    append_trace_event, compute_unintegrated_tasks, current_session_fingerprint,
    ensure_state_enabled, is_local_pid_alive, load_active_run_graph, parse_cursor_for_snapshot,
    primary_workspace_root, read_confined_utf8, resolve_node_worktree,
    with_repo_lock_and_maintenance, LoadedRunGraph,
};
use crate::usecases::queries::find_profile_gate_def_for_node;
use crate::workflow::ResolvedWorkflow;
use acdd_core::config::WORKTREES_DIR;
use acdd_core::contracts::ids::{NodeCursor, TreeOid, WorkerId};
use acdd_core::errors::{AcddError, ErrorCode};
use acdd_core::format::hash::sha256_hex;
use acdd_core::platform::telemetry::SpanId;
use acdd_core::ports::CompositeDomainProvider;
use std::path::{Path, PathBuf};

pub(crate) fn handle_claim_dyn(
    config: &StateEngineConfig,
    backend: &dyn StateBackend,
    provider: &CompositeDomainProvider,
    req: ClaimReq,
    clock: &dyn acdd_core::platform::clock::Clock,
) -> Result<crate::context::ClaimResp, AcddError> {
    handle_claim_with_container(config, backend, provider, req, None, clock)
}

pub(crate) fn handle_swarm_claim_dyn(
    config: &StateEngineConfig,
    backend: &dyn StateBackend,
    provider: &CompositeDomainProvider,
    req: SwarmClaimReq,
    clock: &dyn acdd_core::platform::clock::Clock,
) -> Result<crate::context::ClaimResp, AcddError> {
    handle_claim_with_container(
        config,
        backend,
        provider,
        req.claim,
        req.container.as_deref(),
        clock,
    )
}

fn resolve_claim_cursor(
    config: &StateEngineConfig,
    snapshot: &crate::types::RunGraphSnapshot,
    sched_obs: &ValidatedObservations,
    node: Option<&str>,
    container: Option<&str>,
) -> Result<acdd_core::contracts::ids::NodeCursor, AcddError> {
    if let Some(raw) = node {
        return parse_cursor_for_snapshot(snapshot, raw);
    }
    auto_select_ready_cursor_in(config, snapshot, sched_obs, container)
}

fn handle_claim_with_container(
    config: &StateEngineConfig,
    backend: &dyn StateBackend,
    provider: &CompositeDomainProvider,
    req: ClaimReq,
    container: Option<&str>,
    clock: &dyn acdd_core::platform::clock::Clock,
) -> Result<crate::context::ClaimResp, AcddError> {
    ensure_state_enabled(config)?;
    let primary = primary_workspace_root(config);
    let layout_opt = crate::usecases::lifecycle::resolve_repo_layout_optional(&primary)?;
    let repo = ClaimRepo {
        has_git: layout_opt.is_some(),
        primary: &primary,
        layout: layout_opt.as_ref(),
        clock,
    };

    let lock_free_resp = crate::usecases::submit::retry_on_backend_conflict(|| {
        let loaded =
            load_active_run_graph(config, backend, req.run.as_deref(), req.worktree.as_deref())?;
        let ext_deps = collect_external_satisfied_deps(config, &loaded.snapshot)?;
        let sched_obs = ValidatedObservations {
            external_satisfied_deps: ext_deps,
            external_deps_authoritative: true,
            now_utc: clock.now_utc_iso_ms(),
            ..ValidatedObservations::default()
        };
        let cursor = resolve_claim_cursor(
            config,
            &loaded.snapshot,
            &sched_obs,
            req.node.as_deref(),
            container,
        )?;
        let node_id = cursor.to_node_id()?;
        let lock_free_save_none = loaded
            .snapshot
            .nodes
            .iter()
            .find(|n| n.node_id.as_str() == node_id)
            .and_then(|node| {
                let gate_def =
                    find_profile_gate_def_for_node(&loaded.snapshot, &loaded.profile, node)?;
                if gate_def.save != crate::workflow::SavePolicy::None {
                    return Some(false);
                }
                let (_, _, create_wt_req) =
                    plan_claim_worktree(config, repo, &loaded, node, req.worktree.as_deref()) // allow-discard: failed fast-path takes locked claim path
                        .ok()?;
                Some(create_wt_req.is_none())
            })
            .unwrap_or(false);

        if !lock_free_save_none {
            return Ok(None);
        }
        let mut resolved_req = req.clone();
        resolved_req.node = Some(cursor.to_string());
        claim_with_loaded(config, backend, provider, repo, resolved_req, loaded, true).map(Some)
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
            now_utc: clock.now_utc_iso_ms(),
            ..ValidatedObservations::default()
        };
        let cursor = resolve_claim_cursor(
            config,
            &loaded.snapshot,
            &sched_obs,
            req.node.as_deref(),
            container,
        )?;
        let mut resolved_req = req.clone();
        resolved_req.node = Some(cursor.to_string());
        let repo = ClaimRepo {
            primary,
            layout,
            has_git: layout.is_some(),
            clock,
        };
        claim_with_loaded(config, backend, provider, repo, resolved_req, loaded, false)
    })
}

/// Primary checkout facts shared by `claim_with_loaded` and `plan_claim_worktree` on both claim paths.
#[derive(Clone, Copy)]
struct ClaimRepo<'a> {
    primary: &'a Path,
    /// Held repository layout on the locked path; `None` on the lock-free path.
    layout: Option<&'a RepoWorktreeLayout>,
    has_git: bool,
    clock: &'a dyn acdd_core::platform::clock::Clock,
}

fn claim_with_loaded(
    config: &StateEngineConfig,
    backend: &dyn StateBackend,
    provider: &CompositeDomainProvider,
    repo: ClaimRepo<'_>,
    req: ClaimReq,
    loaded: LoadedRunGraph,
    lock_free: bool,
) -> Result<crate::context::ClaimResp, AcddError> {
    let run_id = loaded.snapshot.run.run_id.clone();
    let ext_deps = collect_external_satisfied_deps(config, &loaded.snapshot)?;
    let sched_obs_base = ValidatedObservations {
        external_satisfied_deps: ext_deps.clone(),
        external_deps_authoritative: true,
        now_utc: repo.clock.now_utc_iso_ms(),
        ..ValidatedObservations::default()
    };
    let cursor = match req.node {
        Some(ref raw) => parse_cursor_for_snapshot(&loaded.snapshot, raw)?,
        None => auto_select_ready_cursor_in(config, &loaded.snapshot, &sched_obs_base, None)?,
    };
    let node_id = cursor.to_node_id()?;
    let node = loaded
        .snapshot
        .nodes
        .iter()
        .find(|n| n.node_id.as_str() == node_id)
        .ok_or_else(|| {
            AcddError::new(
                ErrorCode::WorkflowSchemaInvalid,
                format!("node '{cursor}' does not exist in run '{run_id}'"),
            )
        })?;
    let need_unintegrated = !lock_free
        || (node.task_ref.is_none()
            && node.kind == NodeKind::Gate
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
    let span_id = SpanId::new();
    let (planned_wt, planned_branch, create_wt_req) =
        plan_claim_worktree(config, repo, &loaded, node, req.worktree.as_deref())?;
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
            span_id,
            force: req.force,
            steal_remote: req.steal_remote,
            previous_local_pid_alive,
        };
        evaluate_transition(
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

    let result = execute_claim_in_worktree(
        ClaimExecCtx {
            config,
            backend,
            provider,
            repo,
            loaded: &loaded,
            node,
            gate_def: &gate_def,
            sched_obs: &sched_obs,
        },
        ClaimExecutionInput {
            cursor,
            worker_id: req.worker_id,
            detail: req.detail,
            force: req.force,
            steal_remote: req.steal_remote,
            session_fp,
            span_id,
            previous_local_pid_alive,
            target_worktree,
            target_branch,
        },
    );

    let claim_resp = match result {
        Ok(resp) => resp,
        Err(err) => {
            if let Some((wt, br)) = created_managed {
                #[expect(clippy::let_underscore_must_use, reason = "error-path cleanup")]
                // allow-discard: error-path cleanup before returning err
                let _ = remove_worktree_and_branch(repo.primary, Some(&wt), Some(&br), true);
            }
            return Err(err);
        }
    };

    #[expect(clippy::let_underscore_must_use, reason = "trace log is best-effort")]
    // allow-discard: post-commit trace JSONL is best-effort
    let _ = append_trace_event(
        repo.layout,
        repo.primary,
        &run_id,
        &TraceRecord::new(
            run_id.clone(),
            Some(now_utc),
            TraceEventKind::GateClaim {
                node_cursor: claim_resp.node_cursor.clone(),
                claim_revision: claim_resp.claim_revision,
                worker_id: claim_resp.worker_id.clone(),
                worktree: claim_resp.worktree.clone(),
                session_action: claim_resp.session_action,
                session_reason: claim_resp.session_reason.clone(),
            },
        ),
    );
    let claimed_scope = crate::machine::container_scope(&loaded.snapshot, node);
    if let Some(layout) = repo.layout {
        #[expect(
            clippy::let_underscore_must_use,
            reason = "git info/exclude is best-effort"
        )]
        // allow-discard: best-effort .acdd/run/ exclude registration
        let _ = TelemetryTap.ensure_git_info_exclude(&layout.git_common_dir);
    }
    crate::usecases::lifecycle::publish_post_commit_telemetry(
        backend,
        repo.primary,
        Some(crate::usecases::lifecycle::ClaimMirrorUpdate {
            worktree: Path::new(&claim_resp.worktree),
            snapshot: Some(&ActiveClaimSnapshot {
                schema_version: STATE_SNAPSHOT_SCHEMA_VERSION,
                run_id: run_id.clone(),
                node_cursor: claim_resp.node_cursor.clone(),
                claim_revision: claim_resp.claim_revision,
                worker_id: claim_resp.worker_id.clone(),
                scope: claimed_scope.clone(),
            }),
            expected: None,
        }),
        &loaded.snapshot,
        true,
        |store_seq, _| {
            vec![TransitionEventEnvelope::new(
                store_seq,
                run_id.clone(),
                TransitionEvent::Claimed {
                    node_id: node.node_id.clone(),
                    claim_revision: claim_resp.claim_revision,
                    worker_id: claim_resp.worker_id.clone(),
                    scope: claimed_scope,
                },
            )]
        },
        None,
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

struct ClaimExecCtx<'a> {
    config: &'a StateEngineConfig,
    backend: &'a dyn StateBackend,
    provider: &'a CompositeDomainProvider,
    repo: ClaimRepo<'a>,
    loaded: &'a LoadedRunGraph,
    node: &'a GateNodeRecord,
    gate_def: &'a crate::workflow::GateDef,
    sched_obs: &'a ValidatedObservations,
}

struct ClaimExecutionInput {
    cursor: NodeCursor,
    worker_id: WorkerId,
    detail: acdd_core::response::Detail,
    force: bool,
    steal_remote: bool,
    session_fp: Option<String>,
    span_id: acdd_core::platform::telemetry::SpanId,
    previous_local_pid_alive: Option<bool>,
    target_worktree: PathBuf,
    target_branch: Option<String>,
}

fn execute_claim_in_worktree(
    ctx: ClaimExecCtx<'_>,
    input: ClaimExecutionInput,
) -> Result<crate::context::ClaimResp, AcddError> {
    let ClaimExecCtx {
        config,
        backend,
        provider,
        repo,
        loaded,
        node,
        gate_def,
        sched_obs,
    } = ctx;
    ensure_claimed_spec_matches_run(&loaded.snapshot.run, &input.target_worktree)?;
    let policy = loaded.path_policy(config, backend, Some(&input.target_worktree))?;
    let skip_git_tree =
        crate::usecases::verify::find_machine_gate(&loaded.snapshot, &loaded.machine_profile, node)
            .is_ok_and(|g| loaded.machine_profile.save_none_skips_git_tree(g));
    let claim_tree = if skip_git_tree {
        TreeOid::new("0".repeat(40))?
    } else {
        current_scope_tree(&input.target_worktree, None, &policy)?
    };
    let baseline_commit = if !skip_git_tree && repo.has_git {
        crate::git_ops::commit::current_head_commit_opt(&input.target_worktree)?
    } else {
        None
    };

    let claim_input = ClaimInput {
        node_cursor: input.cursor,
        worker_id: input.worker_id.clone(),
        session_fingerprint: input.session_fp,
        worktree: input.target_worktree.to_string_lossy().into_owned(),
        branch: input.target_branch,
        baseline_commit,
        claim_tree,
        span_id: input.span_id,
        force: input.force,
        steal_remote: input.steal_remote,
        previous_local_pid_alive: input.previous_local_pid_alive,
    };

    let decision = evaluate_transition(
        &loaded.snapshot,
        &loaded.machine_profile,
        sched_obs,
        &TransitionInput::Claim(claim_input),
    )?;
    let TransitionOutcome::Claim(decision) = decision else {
        unreachable!("Claim input always yields Claim outcome");
    };

    match *decision {
        ClaimDecision::Idempotent(existing) => {
            let worker_id = input.worker_id.clone();
            let prepared = assemble_claim_response(
                config,
                backend,
                provider,
                &loaded.machine_profile,
                SnapshotContextInput {
                    config,
                    reader: backend,
                    snapshot: &loaded.snapshot,
                    node,
                    gate: gate_def,
                    profile: &loaded.profile,
                    claim_revision: existing.claim_revision,
                    worker_id: input.worker_id,
                    worktree: input.target_worktree,
                    candidate_tree: existing.claim_tree,
                    path_policy: policy,
                    primary: repo.primary,
                    detail: input.detail,
                },
            )?;
            publish_prepared_claim_snapshot(
                repo.primary,
                backend,
                &loaded.snapshot.run.run_id,
                node.node_id.as_str(),
                existing.claim_revision,
                &worker_id,
                prepared,
            )
        }
        ClaimDecision::Admit { claim, transition } => {
            let mut candidate_node = (*node).clone();
            candidate_node.status = NodeStatus::InProgress;
            candidate_node.claim_revision = claim.claim_revision;
            candidate_node.worker_id = Some(claim.worker_id.clone());
            candidate_node.session_fingerprint = claim.session_fingerprint.clone();
            candidate_node.worktree = Some(claim.worktree.clone());
            candidate_node.branch = claim.branch.clone();
            candidate_node.baseline_commit = claim.baseline_commit.clone();
            candidate_node.claim_tree = Some(claim.claim_tree.clone());
            candidate_node.active_span_id = Some(claim.span_id);

            let prepared = assemble_claim_response(
                config,
                backend,
                provider,
                &loaded.machine_profile,
                SnapshotContextInput {
                    config,
                    reader: backend,
                    snapshot: &loaded.snapshot,
                    node: &candidate_node,
                    gate: gate_def,
                    profile: &loaded.profile,
                    claim_revision: claim.claim_revision,
                    worker_id: input.worker_id,
                    worktree: input.target_worktree,
                    candidate_tree: claim.claim_tree.clone(),
                    path_policy: policy,
                    primary: repo.primary,
                    detail: input.detail,
                },
            )?;
            commit_admitted_claim(backend, &loaded.snapshot, &claim, &transition)?;
            publish_prepared_claim_snapshot(
                repo.primary,
                backend,
                &loaded.snapshot.run.run_id,
                node.node_id.as_str(),
                claim.claim_revision,
                &claim.worker_id,
                prepared,
            )
        }
    }
}

struct PreparedClaim {
    resp: crate::context::ClaimResp,
    base_rel: PathBuf,
    md_rel: PathBuf,
    snapshot_md: Option<String>,
    snapshot_error: Option<AcddError>,
}

fn encode_claim_node_id(node_id: &str) -> String {
    const MAX_SLUG_BYTES: usize = 48;
    let mut slug = String::with_capacity(node_id.len().min(MAX_SLUG_BYTES));
    let mut prev_dash = true;
    for b in node_id.bytes() {
        if b.is_ascii_alphanumeric() || b == b'.' {
            slug.push(b.to_ascii_lowercase() as char);
            prev_dash = false;
        } else if !prev_dash {
            slug.push('-');
            prev_dash = true;
        }
        if slug.len() == MAX_SLUG_BYTES {
            break;
        }
    }
    let slug = slug.trim_matches(['-', '.']);
    let digest = acdd_core::format::hash::sha256_hex(node_id.as_bytes());
    let hash12 = &digest[..12];
    if slug.is_empty() {
        hash12.to_owned()
    } else {
        format!("{slug}-{hash12}")
    }
}

fn claim_snapshot_paths(
    run_id: &acdd_core::contracts::ids::RunId,
    node_id: &str,
    claim_revision: u32,
) -> (PathBuf, PathBuf, String) {
    use acdd_core::config::ACDD_DIR;

    let encoded = encode_claim_node_id(node_id);
    let base_rel = Path::new(ACDD_DIR).join("run").join(run_id.as_str());
    let md_rel = base_rel.join(format!("claim-{encoded}-r{claim_revision}.md"));
    let md_rel_str = md_rel.to_string_lossy().replace('\\', "/");
    (base_rel, md_rel, md_rel_str)
}

fn publish_prepared_claim_snapshot(
    primary: &Path,
    backend: &dyn StateBackend,
    run_id: &acdd_core::contracts::ids::RunId,
    node_id: &str,
    claim_revision: u32,
    worker_id: &WorkerId,
    mut prepared: PreparedClaim,
) -> Result<crate::context::ClaimResp, AcddError> {
    if let Some(err) = prepared.snapshot_error {
        return Err(err);
    }
    let Some(md) = prepared.snapshot_md else {
        prepared.resp.clear_full_claim_path();
        return Ok(prepared.resp);
    };
    let abs_dir =
        acdd_core::fs::confined_dirs::ensure_confined_dir_all(primary, &prepared.base_rel)
            .map_err(|err| {
                AcddError::new(
                    ErrorCode::WorkflowSchemaInvalid,
                    format!(
                        "failed to create claim snapshot directory '{}': {err}",
                        prepared.base_rel.display()
                    ),
                )
            })?;
    let Some(file_name) = prepared.md_rel.file_name() else {
        return Err(AcddError::new(
            ErrorCode::WorkflowSchemaInvalid,
            format!(
                "invalid claim snapshot path '{}': missing filename",
                prepared.md_rel.display()
            ),
        ));
    };
    let target = abs_dir.join(file_name);
    let published = acdd_core::fs::atomic::atomic_write_if(&target, md.as_bytes(), false, &|| {
        let latest = backend
            .load_run_graph(run_id)
            .map_err(std::io::Error::other)?;
        Ok(latest.is_some_and(|snap| {
            snap.nodes.iter().any(|n| {
                n.node_id.as_str() == node_id
                    && n.claim_revision == claim_revision
                    && n.worker_id.as_ref() == Some(worker_id)
                    && n.status == NodeStatus::InProgress
            })
        }))
    })
    .map_err(|err| {
        AcddError::new(
            ErrorCode::WorkflowSchemaInvalid,
            format!(
                "failed to persist claim snapshot '{}': {err}",
                prepared.md_rel.display()
            ),
        )
    })?;
    if !published {
        prepared.resp.clear_full_claim_path();
    }
    Ok(prepared.resp)
}

fn assemble_claim_response(
    config: &StateEngineConfig,
    backend: &dyn StateBackend,
    provider: &CompositeDomainProvider,
    machine_profile: &crate::machine::MachineProfileInput,
    input: SnapshotContextInput<'_>,
) -> Result<PreparedClaim, AcddError> {
    let run_id = input.snapshot.run.run_id.clone();
    let node_id = input.node.node_id.clone();
    let (base_rel, md_rel, md_rel_str) =
        claim_snapshot_paths(&run_id, node_id.as_str(), input.claim_revision);
    let budget = crate::usecases::submit::live_budget_status(
        (config, backend),
        provider,
        machine_profile,
        &crate::usecases::submit::BudgetTarget {
            snapshot: input.snapshot,
            node: input.node,
            worktree: &input.worktree,
            tree: &input.candidate_tree,
            policy: &input.path_policy,
        },
    );
    let mut ctx_req = GateContextAssembler::build_request_from_snapshot(input)?;
    ctx_req.budget = budget;
    ctx_req.full_claim_path = Some(md_rel_str.clone());
    let swarm_state = backend.load_swarm_runtime_state(&run_id)?;
    let inputs = swarm_state
        .node_inputs
        .get(node_id.as_str())
        .or(swarm_state.run_inputs.as_ref());
    let resp = GateContextAssembler::assemble_with_envelope_budget(
        &ctx_req,
        provider,
        inputs,
        config.claim_envelope_budget.as_ref(),
    )?;
    let (snapshot_md, snapshot_error) = {
        let mut full_req = ctx_req;
        full_req.full_detail = true;
        full_req.response_max_bytes = crate::context::CLAIM_FULL_MAX_BYTES;
        full_req.hard_max_bytes = None;
        full_req.full_claim_path = Some(md_rel_str);
        match GateContextAssembler::assemble(&full_req, provider, inputs) {
            Ok(full_resp) => (
                Some(crate::context::render_claim_prompt_markdown(
                    &full_resp, None,
                )),
                None,
            ),
            Err(err) => (None, Some(err)),
        }
    };
    Ok(PreparedClaim {
        resp,
        base_rel,
        md_rel,
        snapshot_md,
        snapshot_error,
    })
}

fn commit_admitted_claim(
    backend: &dyn StateBackend,
    snapshot: &RunGraphSnapshot,
    claim: &ClaimInsertInput,
    transition: &TransitionPlan,
) -> Result<(), AcddError> {
    let parent_patches: Vec<NodeStatusPatch> = transition
        .node_patches
        .iter()
        .filter(|p| p.node_id != claim.node_id)
        .cloned()
        .collect();
    exec_tx_with(backend, |tx| {
        tx.admit_claim(&snapshot.run.run_id, &transition.preconditions, claim)?;
        if parent_patches.is_empty() {
            return Ok(());
        }
        let parent_versions: Vec<NodeVersionExpectation> = parent_patches
            .iter()
            .filter_map(|p| {
                snapshot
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
                expected_run_generation: snapshot.run.generation + 1,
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
        tx.apply_transition_plan(&snapshot.run.run_id, &parent_plan)
    })
}

fn plan_override_worktree(
    repo: ClaimRepo<'_>,
    snapshot: &RunGraphSnapshot,
    profile: &ResolvedWorkflow,
    node: &GateNodeRecord,
    wt: &Path,
) -> Result<(PathBuf, Option<String>, Option<CreateWorktreeReq>), AcddError> {
    let canon = canonicalize_macos_var(wt);
    let branch = if repo.has_git && canon.exists() {
        current_branch_name(&canon)?
    } else {
        node.branch.clone()
    };
    if profile.git.worktrees == WorktreeLifecycle::Managed {
        let parent_wt = node.parent_id.as_ref().and_then(|pid| {
            snapshot
                .nodes
                .iter()
                .find(|n| n.node_id == *pid)
                .and_then(|p| p.worktree.as_deref())
        });
        let existing = node
            .worktree
            .as_deref()
            .or(parent_wt)
            .or(snapshot.run.worktree.as_deref());
        ensure_no_managed_worktree_collision(
            repo.primary,
            snapshot.run.run_name.as_str(),
            &canon,
            branch.as_deref(),
            existing,
        )?;
    }
    Ok((canon, branch, None))
}

fn plan_task_gate_worktree(
    repo: ClaimRepo<'_>,
    snapshot: &RunGraphSnapshot,
    profile: &ResolvedWorkflow,
    node: &GateNodeRecord,
) -> Option<(PathBuf, Option<String>, Option<CreateWorktreeReq>)> {
    if node.kind != NodeKind::Gate || node.task_ref.is_none() {
        return None;
    }
    let parent_task = crate::machine::graph::find_shard_root(snapshot, node)?;
    if let Some(ref pwt) = parent_task.worktree {
        return Some((
            canonicalize_macos_var(Path::new(pwt)),
            parent_task.branch.clone(),
            None,
        ));
    }
    let is_mutating_gate = find_profile_gate_def_for_node(snapshot, profile, node)
        .is_some_and(|g| g.save != crate::workflow::SavePolicy::None);
    if !repo.has_git
        || !is_mutating_gate
        || snapshot.run.isolation != IsolationMode::Worktree
        || profile.git.worktrees != WorktreeLifecycle::Managed
    {
        return None;
    }
    let tref = parent_task.task_ref.as_ref()?;
    let wt_path = repo
        .primary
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
    let copy_paths: Vec<String> = snapshot.run.spec_path.iter().cloned().collect();
    Some((
        canon_wt,
        Some(branch_name.clone()),
        Some(CreateWorktreeReq {
            primary_worktree: repo.primary.to_path_buf(),
            worktree_path: wt_path,
            branch_name,
            base_ref,
            copy_uncommitted_paths: copy_paths,
        }),
    ))
}

fn plan_claim_worktree(
    config: &StateEngineConfig,
    repo: ClaimRepo<'_>,
    loaded: &LoadedRunGraph,
    node: &GateNodeRecord,
    override_wt: Option<&Path>,
) -> Result<(PathBuf, Option<String>, Option<CreateWorktreeReq>), AcddError> {
    let snapshot = &loaded.snapshot;
    let profile = &loaded.profile;
    if let Some(wt) = override_wt {
        return plan_override_worktree(repo, snapshot, profile, node, wt);
    }
    if let Some(ref wt) = node.worktree {
        return Ok((
            canonicalize_macos_var(Path::new(wt)),
            node.branch.clone(),
            None,
        ));
    }
    if let Some(planned) = plan_task_gate_worktree(repo, snapshot, profile, node) {
        return Ok(planned);
    }
    let wt = resolve_node_worktree(config, &snapshot.run, node, None);
    let branch = if repo.has_git && wt.exists() {
        current_branch_name(&wt)?
    } else {
        snapshot.run.branch.clone()
    };
    Ok((wt, branch, None))
}

/// Auto-select the next ready gate cursor, optionally restricted to a swarm container subtree.
fn auto_select_ready_cursor_in(
    config: &StateEngineConfig,
    snapshot: &RunGraphSnapshot,
    obs: &ValidatedObservations,
    container: Option<&str>,
) -> Result<NodeCursor, AcddError> {
    let scope = container
        .map(|raw| crate::usecases::swarm_ops::ContainerScope::resolve(snapshot, raw))
        .transpose()?;
    let in_scope = |nid: &str| scope.as_ref().is_none_or(|s| s.contains(nid));

    let schedule = compute_schedule_with_specs(snapshot, obs, Some(&config.spec_collections))?;
    if let Some(root_node_id) = schedule.ready_root_nodes.iter().find(|nid| in_scope(nid)) {
        return NodeCursor::from_node_id(root_node_id).map_err(AcddError::from);
    }
    for task_ref in &schedule.ready_tasks {
        if let Some(gate_node) = snapshot
            .nodes
            .iter()
            .filter(|n| {
                n.kind == NodeKind::Gate
                    && n.task_ref.as_ref() == Some(task_ref)
                    && matches!(n.status, NodeStatus::Ready | NodeStatus::InProgress)
                    && in_scope(n.node_id.as_str())
            })
            .min_by_key(|n| n.seq_order)
        {
            return NodeCursor::from_node_id(gate_node.node_id.as_str()).map_err(AcddError::from);
        }
    }
    if let Some(in_prog) = snapshot
        .nodes
        .iter()
        .filter(|n| {
            n.kind == NodeKind::Gate
                && n.status == NodeStatus::Ready
                && in_scope(n.node_id.as_str())
        })
        .min_by_key(|n| n.seq_order)
    {
        return NodeCursor::from_node_id(in_prog.node_id.as_str()).map_err(AcddError::from);
    }
    if let Some(raw) = container {
        return Err(AcddError::new(
            ErrorCode::WorkflowSchemaInvalid,
            format!("no ready shard/gate found under container '{raw}'"),
        ));
    }
    Err(AcddError::new(
        ErrorCode::GateVerificationFailed,
        format!(
            "no ready gate nodes available to claim in run '{}'",
            snapshot.run.run_id
        ),
    ))
}

#[cfg(test)]
mod tests {
    use super::claim_snapshot_paths;
    use acdd_core::contracts::ids::RunId;

    #[test]
    fn claim_snapshot_paths_separate_root_task_and_revisions() {
        let run_id = RunId::new("run-snap").unwrap();
        let (_, _, root_r1) = claim_snapshot_paths(&run_id, "root:phase.build", 1);
        let (_, _, task_r1) = claim_snapshot_paths(&run_id, "task:phase:build", 1);
        let (_, _, task_r2) = claim_snapshot_paths(&run_id, "task:phase:build", 2);
        let (_, _, underscore_r1) = claim_snapshot_paths(&run_id, "root:a_b", 1);
        let (_, _, hex_literal_r1) = claim_snapshot_paths(&run_id, "root:a_5fb", 1);
        let (_, _, upper_r1) = claim_snapshot_paths(&run_id, "task:Foo:build", 1);
        let (_, _, lower_r1) = claim_snapshot_paths(&run_id, "task:foo:build", 1);
        let long_id = format!("task:{}:build", "A".repeat(290));
        let (_, long_rel, _) = claim_snapshot_paths(&run_id, &long_id, 1);
        let long_name = long_rel.file_name().unwrap().to_string_lossy();

        assert_ne!(root_r1, task_r1, "root: and task: must not collide");
        assert_ne!(task_r1, task_r2, "revisions must not share a snapshot path");
        assert_ne!(
            underscore_r1, hex_literal_r1,
            "encoding must remain injective for underscores"
        );
        assert_ne!(
            upper_r1, lower_r1,
            "case-only node IDs must not collide on case-insensitive filesystems"
        );
        assert_eq!(
            upper_r1,
            upper_r1.to_ascii_lowercase(),
            "snapshot path must be lowercase"
        );
        assert!(
            long_name.len() <= 255,
            "snapshot filename must stay <= 255 bytes, got {}: {long_name}",
            long_name.len()
        );
        assert!(root_r1.ends_with("-r1.md"));
        assert!(task_r2.ends_with("-r2.md"));
        assert!(long_name.ends_with("-r1.md"));
    }
}
