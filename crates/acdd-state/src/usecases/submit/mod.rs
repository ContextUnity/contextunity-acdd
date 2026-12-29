//! Gate submission orchestration (`submit`): freshness checks, `need:` stale-marking,
//! `save.post` (`none | commit | snapshot`), stateless archive retry,
//! and atomic `archive_and_prune_run` + post-commit cleanup.

mod archive;
mod budget;
mod commit_message;
mod evaluation;
mod freshness;
pub use budget::{compute_scoped_prod_net_loc, git_blobs_at_paths, git_diff_z, parse_numstat};
pub(crate) use budget::{is_unbound_budget_approval, live_budget_status, BudgetTarget};
pub(crate) use freshness::save_none_verify_paths;
mod observations;
mod post_save;

use crate::git_ops::snapshot::current_scope_tree;
use crate::git_ops::temp_index::remove_confined_file;
use crate::git_ops::worktree::RepoWorktreeLayout;
use crate::machine::{MachineProfileInput, SubmitInput};
use crate::observability::{TraceEventKind, TraceRecord};
use crate::store::traits::{exec_tx_with, StateBackend};
use crate::types::{
    ArtifactKind, GateNodeRecord, NodeKind, NodeStatus, RunStatus, SubmitAction, TransitionEvent,
    TransitionEventEnvelope, TransitionPlan, ValidatedObservations,
};
use crate::usecases::config::StateEngineConfig;
use crate::usecases::dto::{SubmitReq, SubmitResp};
use crate::usecases::lifecycle::{
    acquire_repo_lock, append_trace_event, ensure_state_enabled, load_active_run_graph,
    parse_cursor_for_snapshot, primary_workspace_root, resolve_repo_layout_optional,
    with_repo_lock_and_maintenance, LoadedRunGraph,
};
use crate::usecases::queries::find_profile_gate_def_for_node;
use crate::usecases::verify::find_machine_gate;
use acdd_core::contracts::ids::{CommitOid, NodeCursor, TreeOid};
use acdd_core::errors::{AcddError, ErrorCode};
use acdd_core::fs::confined_io::checked_child;
use acdd_core::platform::clock::{Clock, SystemClock};
use acdd_core::ports::{BudgetTestFacts, CompositeDomainProvider};
use acdd_core::spec::Receipt;
use std::path::Path;

use archive::{finalize_with_prune, probe_interrupted_archive};
use budget::{collect_budget_test_facts, enforce_blueprint_max_net_loc};
use evaluation::{
    apply_swarm_plan_tx, collect_unblocked_cursors, handle_reject,
    prepare_submit_with_swarm_or_mark_stale,
};
use freshness::{
    build_check_req, inspect_submit_preflight, observe_existing_trace_freshness, SubmitPreflight,
};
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
    handle_submit_dyn_with_clock(config, backend, provider, req, &SystemClock)
}

pub(crate) fn handle_submit_dyn_with_clock(
    config: &StateEngineConfig,
    backend: &dyn StateBackend,
    provider: &CompositeDomainProvider,
    req: SubmitReq,
    clock: &dyn Clock,
) -> Result<SubmitResp, AcddError> {
    ensure_state_enabled(config)?;
    let primary = primary_workspace_root(config);
    let inspect_flags = |loaded_opt: Option<&LoadedRunGraph>| -> (bool, bool, bool) {
        loaded_opt
            .and_then(|loaded| {
                let cursor = parse_cursor_for_snapshot(&loaded.snapshot, &req.node).ok()?; // allow-discard: invalid cursor takes locked submit path where validation fails closed
                let node_id = cursor.to_node_id().ok()?;
                let node = loaded
                    .snapshot
                    .nodes
                    .iter()
                    .find(|n| n.node_id.as_str() == node_id)?;
                let gate =
                    find_machine_gate(&loaded.snapshot, &loaded.machine_profile, node).ok()?; // allow-discard: unresolved gate takes locked submit path
                let is_none = gate.save == crate::workflow::SavePolicy::None;
                let skip_tree = loaded.machine_profile.save_none_skips_git_tree(gate);
                let Ok(closes) =
                    loaded
                        .machine_profile
                        .gate_closes_container(&loaded.snapshot, node, gate)
                else {
                    return None;
                };
                Some((is_none, skip_tree, closes))
            })
            .unwrap_or((false, false, false))
    };
    let resolve_save_none = || {
        let loaded_opt =
            load_active_run_graph(config, backend, req.run.as_deref(), req.worktree.as_deref()) // allow-discard: failed fast-path falls through to locked submit error path
                .ok();
        let (is_save_none, skip_git_tree, closes_container) = inspect_flags(loaded_opt.as_ref());
        (loaded_opt, is_save_none, skip_git_tree, closes_container)
    };

    let (initial_loaded, is_save_none, _, _) = resolve_save_none();

    if is_save_none {
        let trace_layout = resolve_repo_layout_optional(&primary)?;
        let mut first_loaded = Some(initial_loaded);
        let mut evidence_grounded = false;
        let resp = retry_on_backend_conflict(|| {
            let (loaded_opt, _, skip_git_tree, _closes_container) = match first_loaded.take() {
                Some(l) => {
                    let (is_none, skip_tree, closes) = inspect_flags(l.as_ref());
                    (l, is_none, skip_tree, closes)
                }
                None => resolve_save_none(),
            };
            let preflight = match loaded_opt.as_ref() {
                Some(loaded) if req.action == SubmitAction::Pass => {
                    inspect_submit_preflight(config, backend, &req, loaded, skip_git_tree, clock)?
                }
                _ => None,
            };
            ground_submit_custom_evidence_once(
                &mut evidence_grounded,
                config,
                backend,
                provider,
                &req,
                preflight.as_ref(),
            )?;
            let verified_hint = evaluate_save_none_preflight_hints(provider, preflight, &req)?;
            submit_inner(
                config,
                backend,
                req.clone(),
                loaded_opt,
                SubmitOpts {
                    locked_layout: None,
                    trace_layout: trace_layout.as_ref(),
                    verified_hint: verified_hint.as_ref(),
                    skip_git: skip_git_tree,
                    budget_facts: None,
                },
                clock,
            )
        })?;
        backend.after_commit_maintenance()?;
        return Ok(resp);
    }

    if req.action == SubmitAction::Reject {
        return with_repo_lock_and_maintenance(config, backend, |_primary, layout| {
            submit_holding_repo_lock(config, backend, layout, req, None, None, clock)
        });
    }

    let primary = primary_workspace_root(config);
    let layout = resolve_repo_layout_optional(&primary)?;

    // Phase 1 (short `repo.lock`): preflight claim, immutable/scope state, and existing trace candidate.
    let pre_lock = acquire_repo_lock(layout.as_ref())?;
    let loaded =
        load_active_run_graph(config, backend, req.run.as_deref(), req.worktree.as_deref())?;
    let preflight = inspect_submit_preflight(config, backend, &req, &loaded, false, clock)?;
    drop(pre_lock);

    // Phase 2 (no `repo.lock`): check domain freshness without running verification and read the content-bound
    // test facts of the submit budget from the exact baseline and candidate blobs.
    ground_submit_custom_evidence(config, backend, provider, &req, preflight.as_ref())?;
    let (verified_hint, budget_facts) = if let Some(pf) = preflight {
        if pf.trace_eligible {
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
        }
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
            clock,
        )
    })
}

fn evaluate_save_none_preflight_hints(
    provider: &CompositeDomainProvider,
    preflight: Option<SubmitPreflight<'_>>,
    req: &SubmitReq,
) -> Result<Option<(TreeOid, String)>, AcddError> {
    let Some(pf) = preflight else {
        return Ok(None);
    };
    let hint = if pf.trace_eligible {
        match pf.existing_fresh {
            Some(ref tr) => observe_existing_trace_freshness(provider, &pf, req, tr)?,
            None => None,
        }
        .map(|digest| (pf.current_tree, digest))
    } else {
        None
    };
    Ok(hint)
}

fn ground_submit_custom_evidence_once(
    grounded: &mut bool,
    config: &StateEngineConfig,
    backend: &dyn StateBackend,
    provider: &CompositeDomainProvider,
    req: &SubmitReq,
    preflight: Option<&SubmitPreflight<'_>>,
) -> Result<(), AcddError> {
    if *grounded {
        return Ok(());
    }
    ground_submit_custom_evidence(config, backend, provider, req, preflight)?;
    *grounded = true;
    Ok(())
}

fn ground_submit_custom_evidence(
    config: &StateEngineConfig,
    backend: &dyn StateBackend,
    provider: &CompositeDomainProvider,
    req: &SubmitReq,
    preflight: Option<&SubmitPreflight<'_>>,
) -> Result<(), AcddError> {
    let (Some(pf), Some(evidence)) = (
        preflight.filter(|_| req.action == SubmitAction::Pass),
        req.custom_evidence.as_ref(),
    ) else {
        return Ok(());
    };
    let gate_id = acdd_core::contracts::ids::GateId::new(pf.node.gate_id.as_str())?;
    let check_req = build_check_req(pf, gate_id, Vec::new(), None);
    crate::usecases::verify::claims::ground_custom_evidence(
        config, backend, provider, &check_req, evidence,
    )
}

/// Core `submit` implementation executed while `repo.lock` is held.
fn submit_holding_repo_lock(
    config: &StateEngineConfig,
    backend: &dyn StateBackend,
    layout: Option<&RepoWorktreeLayout>,
    req: SubmitReq,
    verified_hint: Option<&(TreeOid, String)>,
    budget_facts: Option<BudgetTestFacts>,
    clock: &dyn Clock,
) -> Result<SubmitResp, AcddError> {
    submit_inner(
        config,
        backend,
        req,
        None,
        SubmitOpts {
            locked_layout: layout,
            trace_layout: layout,
            verified_hint,
            skip_git: false,
            budget_facts,
        },
        clock,
    )
}

/// Lock, trace, and git-skip context of one submit attempt.
struct SubmitOpts<'a> {
    locked_layout: Option<&'a RepoWorktreeLayout>,
    trace_layout: Option<&'a RepoWorktreeLayout>,
    verified_hint: Option<&'a (TreeOid, String)>,
    /// Skip Git tree observation and post-save Git mutation (lock-free `save: none`).
    skip_git: bool,
    budget_facts: Option<BudgetTestFacts>,
}

type PostSaveGitResult = (Option<CommitOid>, Option<String>, Option<String>);

fn execute_fresh_post_save(
    pf: &SubmitPreflight<'_>,
    req: &SubmitReq,
    effective_machine_profile: &MachineProfileInput,
    obs: &ValidatedObservations,
    locked_layout: Option<&RepoWorktreeLayout>,
    (expected_scoped_tree, skip_post_save_git): (&TreeOid, bool),
) -> Result<PostSaveGitResult, AcddError> {
    let closes_container =
        effective_machine_profile.gate_closes_container(pf.snapshot, pf.node, pf.machine_gate)?;
    enforce_blueprint_max_net_loc(pf, effective_machine_profile, obs)?;
    if skip_post_save_git {
        return Ok((None, None, None));
    }
    execute_post_save_git(
        pf,
        req,
        locked_layout,
        closes_container,
        expected_scoped_tree,
        &obs.now_utc,
    )
}

fn append_ready_swarm_cursors(added_nodes: &[GateNodeRecord], unblocked_nodes: &mut Vec<String>) {
    for added in added_nodes {
        if added.kind != NodeKind::Gate
            || added.task_ref.is_none()
            || added.status != NodeStatus::Ready
        {
            continue;
        }
        // allow-discard: skip unparseable swarm cursor
        if let Ok(c) = NodeCursor::from_node_id(added.node_id.as_str()) {
            let s = c.to_string();
            if !unblocked_nodes.contains(&s) {
                unblocked_nodes.push(s);
            }
        }
    }
}

fn submit_inner(
    config: &StateEngineConfig,
    backend: &dyn StateBackend,
    req: SubmitReq,
    preloaded: Option<LoadedRunGraph>,
    opts: SubmitOpts<'_>,
    clock: &dyn Clock,
) -> Result<SubmitResp, AcddError> {
    let SubmitOpts {
        locked_layout,
        trace_layout,
        verified_hint,
        skip_git: skip_git_tree,
        budget_facts,
    } = opts;
    let skip_post_save_git = skip_git_tree;
    let loaded = match preloaded {
        Some(l) => l,
        None => {
            load_active_run_graph(config, backend, req.run.as_deref(), req.worktree.as_deref())?
        }
    };
    let snapshot = &loaded.snapshot;
    let cursor = parse_cursor_for_snapshot(snapshot, &req.node)?;
    let node_id = cursor.to_node_id()?;

    if req.action == SubmitAction::Reject {
        return handle_reject(
            (config, backend, clock),
            trace_layout,
            snapshot,
            &loaded.machine_profile,
            &cursor,
            req,
        );
    }

    let node = snapshot
        .nodes
        .iter()
        .find(|n| n.node_id.as_str() == node_id)
        .ok_or_else(|| {
            AcddError::new(
                ErrorCode::WorkflowSchemaInvalid,
                format!(
                    "node '{node_id}' not found in run '{}'",
                    snapshot.run.run_id
                ),
            )
        })?;

    find_profile_gate_def_for_node(snapshot, &loaded.profile, node).ok_or_else(|| {
        AcddError::new(
            ErrorCode::WorkflowSchemaInvalid,
            format!("no gate definition found for '{cursor}'"),
        )
    })?;
    let mut pf = SubmitPreflight::resolve(
        config,
        backend,
        &loaded,
        (cursor, node),
        req.worktree.as_deref(),
    )?;
    let machine_gate = pf.machine_gate;

    // Check stateless archive retry probe before trace/need checks when archive already landed before crash.
    let recovered = if skip_post_save_git {
        None
    } else {
        probe_interrupted_archive(&pf, &req)?
    };

    if !skip_git_tree {
        pf.current_tree = match recovered.as_ref() {
            Some(rec) => rec.current_tree.clone(),
            None => current_scope_tree(&pf.target_worktree, None, &pf.policy)?,
        };
    }

    let (mut obs, expected_digest, effective_machine_profile) = prepare_submit_observations(
        &pf,
        &req,
        recovered.as_ref(),
        verified_hint,
        skip_git_tree,
        clock,
    )?;
    obs.budget_test_facts = budget_facts;

    let expected_scoped_tree = obs.container_tree.as_ref().unwrap_or(&pf.current_tree);
    let was_recovered = recovered.is_some();
    let submit_input = make_submit_pass_input(&pf.cursor, &req, expected_digest, None);

    // Phase 1: evaluate Membrane, Resonator, Prism, and swarm transitions ONCE.
    let prepared = prepare_submit_with_swarm_or_mark_stale(
        config,
        backend,
        snapshot,
        effective_machine_profile.as_ref(),
        &obs,
        &submit_input,
    )?;

    // Phase 2: persist Git commit / archive / report, then stamp commit OID into prepared plan.
    let (committed_oid, archive_path_written, report_path_written) = if let Some(rec) = recovered {
        (rec.committed_oid, Some(rec.archive_rel), None)
    } else {
        execute_fresh_post_save(
            &pf,
            &req,
            effective_machine_profile.as_ref(),
            &obs,
            locked_layout,
            (expected_scoped_tree, skip_post_save_git),
        )?
    };
    let (mut plan, swarm_eval) = prepared.finalize_with_commit_oid(committed_oid.as_ref())?;

    let closes_container =
        effective_machine_profile.gate_closes_container(snapshot, node, machine_gate)?;
    attach_container_blackboard_cleanup(
        config,
        backend,
        snapshot,
        node,
        closes_container,
        &obs.now_utc,
        &mut plan,
    )?;
    enrich_plan_receipt_need_proofs(
        &mut plan,
        snapshot,
        node,
        effective_machine_profile.as_ref(),
    )?;
    let emitted_receipt = extract_receipt_from_plan(&plan);

    let final_run_status = if machine_gate.save.prune() {
        finalize_with_prune(
            &pf,
            locked_layout,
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
        if let Some(spec_rel) =
            snapshot.run.spec_path.as_ref().filter(|s| {
                checked_child(&pf.target_worktree, Path::new(s)).is_ok_and(|p| p.exists())
            })
        {
            remove_confined_file(&pf.target_worktree, spec_rel)?;
        }
    }

    let mut unblocked_nodes = collect_unblocked_cursors(&plan, &node_id);
    append_ready_swarm_cursors(&swarm_eval.added_nodes, &mut unblocked_nodes);

    let mut warnings = Vec::new();
    if let Err(err) = append_trace_event(
        trace_layout,
        &pf.primary,
        &snapshot.run.run_id,
        &TraceRecord::new(
            snapshot.run.run_id.clone(),
            Some(obs.now_utc.clone()),
            TraceEventKind::GateSubmitPass {
                node_cursor: pf.cursor.clone(),
                claim_revision: node.claim_revision,
                committed_oid: committed_oid.clone(),
                archive_path: archive_path_written.clone(),
                report_path: report_path_written.clone(),
            },
        ),
    ) {
        warnings.push(format!("post-commit trace event append failed: {err}"));
    }

    let new_node_status = plan
        .node_patches
        .iter()
        .find(|p| p.node_id.as_str() == node_id)
        .map(|p| p.new_status)
        .unwrap_or(NodeStatus::Completed);
    let is_terminal = matches!(
        final_run_status,
        RunStatus::Completed | RunStatus::Cancelled
    );
    crate::usecases::lifecycle::publish_post_commit_telemetry(
        backend,
        &pf.primary,
        Some(crate::usecases::lifecycle::ClaimMirrorUpdate {
            worktree: &pf.target_worktree,
            snapshot: None,
            expected: Some((&pf.cursor, node.claim_revision)),
        }),
        snapshot,
        true,
        |next_seq, _| {
            build_submit_pass_events(
                next_seq,
                snapshot,
                node,
                new_node_status,
                final_run_status,
                is_terminal,
            )
        },
        Some(&mut warnings),
    );

    Ok(SubmitResp {
        run_id: snapshot.run.run_id.clone(),
        node_cursor: pf.cursor,
        action: SubmitAction::Pass,
        new_node_status,
        run_status: final_run_status,
        committed_oid,
        receipt: emitted_receipt,
        archive_path: archive_path_written,
        report_path: report_path_written,
        unblocked_nodes,
        warnings,
    })
}

fn build_submit_pass_events(
    next_seq: u64,
    snapshot: &crate::types::RunGraphSnapshot,
    node: &GateNodeRecord,
    new_node_status: NodeStatus,
    final_run_status: RunStatus,
    is_terminal: bool,
) -> Vec<TransitionEventEnvelope> {
    if is_terminal {
        let terminal_status = if final_run_status == RunStatus::Completed {
            crate::types::TerminalStatus::Completed
        } else {
            crate::types::TerminalStatus::Cleared
        };
        return vec![
            TransitionEventEnvelope::new(
                next_seq,
                snapshot.run.run_id.clone(),
                TransitionEvent::Passed {
                    node_id: node.node_id.clone(),
                    claim_revision: node.claim_revision,
                    new_status: new_node_status,
                },
            ),
            TransitionEventEnvelope::new(
                next_seq,
                snapshot.run.run_id.clone(),
                TransitionEvent::RunCompleted { terminal_status },
            ),
        ];
    }
    vec![TransitionEventEnvelope::new(
        next_seq,
        snapshot.run.run_id.clone(),
        TransitionEvent::Verified {
            node_id: node.node_id.clone(),
            claim_revision: node.claim_revision,
            execution_digest: String::new(),
            passed: true,
        },
    )]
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

fn enrich_plan_receipt_need_proofs(
    plan: &mut TransitionPlan,
    snapshot: &crate::types::RunGraphSnapshot,
    node: &crate::types::GateNodeRecord,
    profile: &crate::machine::inputs::MachineProfileInput,
) -> Result<(), AcddError> {
    let need_proofs =
        crate::usecases::archive_notes::collect_need_check_results(snapshot, node, profile)?;
    if need_proofs.is_empty() {
        return Ok(());
    }
    plan.map_receipt_payloads(|payload| {
        let mut receipt: Receipt = serde_json::from_str(payload).map_err(|err| {
            AcddError::new(
                ErrorCode::WorkflowSchemaInvalid,
                format!("failed decoding receipt artifact payload: {err}"),
            )
        })?;
        receipt.need_proofs = need_proofs.clone();
        serde_json::to_string(&receipt).map_err(|err| {
            AcddError::new(
                ErrorCode::WorkflowSchemaInvalid,
                format!("failed encoding receipt artifact payload: {err}"),
            )
        })
    })
}

pub(super) fn extract_receipt_from_plan(plan: &TransitionPlan) -> Option<Receipt> {
    plan.new_artifacts
        .iter()
        .find(|a| a.kind == ArtifactKind::Receipt)
        .and_then(|a| serde_json::from_str::<Receipt>(&a.payload_json).ok())
}
