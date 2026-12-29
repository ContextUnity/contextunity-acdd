//! `claim` command handler, optimistic lock-free fast path, and post-commit telemetry publishing.

mod cursor;
mod execute;
mod snapshot;
mod worktree;

use self::cursor::resolve_claim_cursor;
use self::execute::{execute_claim_in_worktree, ClaimExecCtx, ClaimExecutionInput};
use self::worktree::{plan_claim_worktree, ClaimRepo, PlannedWorktree};
use crate::git_ops::worktree::{
    canonicalize_macos_var, create_task_worktree, remove_worktree_and_branch,
};
use crate::machine::{evaluate_transition, ClaimInput, TransitionInput};
use crate::observability::{
    ActiveClaimSnapshot, TelemetryTap, TraceEventKind, TraceRecord, STATE_SNAPSHOT_SCHEMA_VERSION,
};
use crate::store::traits::StateBackend;
use crate::types::{
    NodeKind, NodeStatus, TransitionEvent, TransitionEventEnvelope, ValidatedObservations,
};
use crate::usecases::config::StateEngineConfig;
use crate::usecases::deps::collect_external_satisfied_deps;
use crate::usecases::dto::{ClaimReq, SwarmClaimReq};
use crate::usecases::lifecycle::{
    append_trace_event, compute_unintegrated_tasks, current_session_fingerprint,
    ensure_state_enabled, is_local_pid_alive, load_active_run_graph, primary_workspace_root,
    with_repo_lock_and_maintenance, LoadedRunGraph,
};
use crate::usecases::queries::find_profile_gate_def_for_node;
use acdd_core::contracts::ids::{NodeCursor, TreeOid};
use acdd_core::errors::{AcddError, ErrorCode};
use acdd_core::platform::telemetry::SpanId;
use acdd_core::ports::CompositeDomainProvider;
use std::path::Path;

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

fn load_claim_context(
    config: &StateEngineConfig,
    backend: &dyn StateBackend,
    req: &ClaimReq,
    container: Option<&str>,
    clock: &dyn acdd_core::platform::clock::Clock,
) -> Result<(LoadedRunGraph, NodeCursor, ValidatedObservations), AcddError> {
    let loaded =
        load_active_run_graph(config, backend, req.run.as_deref(), req.worktree.as_deref())?;
    let ext_deps = collect_external_satisfied_deps(config, &loaded.snapshot)?;
    let sched_obs_base = ValidatedObservations {
        external_satisfied_deps: ext_deps,
        external_deps_authoritative: true,
        now_utc: clock.now_utc_iso_ms(),
        ..ValidatedObservations::default()
    };
    let cursor = resolve_claim_cursor(
        config,
        &loaded.snapshot,
        &sched_obs_base,
        req.node.as_deref(),
        container,
    )?;
    Ok((loaded, cursor, sched_obs_base))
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
    };

    let lock_free_resp = crate::usecases::submit::retry_on_backend_conflict(|| {
        let (loaded, cursor, sched_obs_base) =
            load_claim_context(config, backend, &req, container, clock)?;
        let node_id = cursor.to_node_id()?;
        let preplanned = loaded
            .snapshot
            .nodes
            .iter()
            .find(|n| n.node_id.as_str() == node_id)
            .and_then(|node| {
                let gate_def =
                    find_profile_gate_def_for_node(&loaded.snapshot, &loaded.profile, node)?;
                if gate_def.save != crate::workflow::SavePolicy::None {
                    return None;
                }
                let planned =
                    plan_claim_worktree(config, repo, &loaded, node, req.worktree.as_deref()) // allow-discard: failed fast-path takes locked claim path
                        .ok()?;
                planned.create_req.is_none().then_some(planned)
            });

        let Some(planned_wt) = preplanned else {
            return Ok(None);
        };
        claim_with_loaded(
            config,
            backend,
            provider,
            repo,
            req.clone(),
            loaded,
            cursor,
            sched_obs_base,
            Some(planned_wt),
            true,
        )
        .map(Some)
    })?;

    if let Some(resp) = lock_free_resp {
        backend.after_commit_maintenance()?;
        return Ok(resp);
    }

    with_repo_lock_and_maintenance(config, backend, |primary, layout| {
        let (loaded, cursor, sched_obs_base) =
            load_claim_context(config, backend, &req, container, clock)?;
        let repo = ClaimRepo {
            primary,
            layout,
            has_git: layout.is_some(),
        };
        claim_with_loaded(
            config,
            backend,
            provider,
            repo,
            req.clone(),
            loaded,
            cursor,
            sched_obs_base,
            None,
            false,
        )
    })
}

#[expect(
    clippy::too_many_arguments,
    reason = "shares pre-loaded graph, cursor, and observations to avoid redundant passes"
)]
fn claim_with_loaded(
    config: &StateEngineConfig,
    backend: &dyn StateBackend,
    provider: &CompositeDomainProvider,
    repo: ClaimRepo<'_>,
    req: ClaimReq,
    loaded: LoadedRunGraph,
    cursor: NodeCursor,
    sched_obs_base: ValidatedObservations,
    preplanned_wt: Option<PlannedWorktree>,
    lock_free: bool,
) -> Result<crate::context::ClaimResp, AcddError> {
    let run_id = loaded.snapshot.run.run_id.clone();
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
    let planned = match preplanned_wt {
        Some(p) => p,
        None => plan_claim_worktree(config, repo, &loaded, node, req.worktree.as_deref())?,
    };
    if planned.create_req.is_some() {
        let precheck_input = ClaimInput {
            node_cursor: cursor.clone(),
            worker_id: req.worker_id.clone(),
            session_fingerprint: session_fp.clone(),
            worktree: canonicalize_macos_var(&planned.worktree)
                .to_string_lossy()
                .into_owned(),
            branch: planned.branch.clone(),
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

    let (target_worktree, target_branch, created_managed) =
        if let Some(ref wt_req) = planned.create_req {
            let run_wt = loaded.snapshot.run.worktree.as_deref().map(Path::new);
            let created = create_task_worktree(wt_req, run_wt)?;
            (
                canonicalize_macos_var(&created.worktree),
                Some(created.branch.clone()),
                Some((created.worktree, created.branch)),
            )
        } else {
            (
                canonicalize_macos_var(&planned.worktree),
                planned.branch,
                None,
            )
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

    publish_claim_telemetry(backend, repo, &loaded, node, &claim_resp, now_utc);
    Ok(claim_resp)
}

fn publish_claim_telemetry(
    backend: &dyn StateBackend,
    repo: ClaimRepo<'_>,
    loaded: &LoadedRunGraph,
    node: &crate::types::GateNodeRecord,
    claim_resp: &crate::context::ClaimResp,
    now_utc: String,
) {
    let run_id = &loaded.snapshot.run.run_id;
    #[expect(clippy::let_underscore_must_use, reason = "trace log is best-effort")]
    // allow-discard: post-commit trace JSONL is best-effort
    let _ = append_trace_event(
        repo.layout,
        repo.primary,
        run_id,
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
}
