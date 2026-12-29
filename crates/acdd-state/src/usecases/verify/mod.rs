//! Gate verification orchestration (`verify`): scope barrier, `DomainProvider` actions/checks,
//! command execution, `execution_digest` computation, and crash-safe trace persistence.

use crate::git_ops::snapshot::{current_scope_tree, diff_scope_changed_paths};
use crate::git_ops::worktree::RepoWorktreeLayout;
use crate::machine::gate::membrane::{
    detect_scope_violations, effective_scope_mode, plan_auto_admit_lazy_scope, ScopeBarrierPolicy,
    ScopeMode,
};
use crate::machine::{
    compute_execution_digest, container_scope, evaluate_verify, require_active_claim,
    ActionExecutionOutcome, ExecutionDigestInput, MachineGateDef, MachineProfileInput,
    VerifyExecutionObservation, VerifyInput,
};
use crate::observability::{TelemetryTap, TraceEventKind, TraceRecord};
use crate::runner::command::CommandExecOutcome;
use crate::runner::{execute_gate_commands, render_deduped_segments, CommandExecReq};
use crate::store::traits::{exec_tx_with, StateBackend};
use crate::types::{
    GateNodeRecord, NodeKind, RunGraphSnapshot, TraceFinishInput, TraceStartInput, TraceStatus,
    TransitionEvent, TransitionEventEnvelope, TransitionPlan, ValidatedObservations,
};
use crate::usecases::config::StateEngineConfig;
use crate::usecases::dto::{VerifyReq, VerifyResp};
use crate::usecases::lifecycle::{
    acquire_repo_lock, append_trace_event, ensure_state_enabled, load_active_run_graph,
    parse_cursor_for_snapshot, primary_workspace_root, resolve_bound_node_worktree,
    resolve_repo_layout_optional, LoadedRunGraph,
};
use crate::usecases::queries::find_profile_gate_def_for_node;
use crate::workflow::{resolve_command_for_scope, GateDef, ResolvedWorkflow};
use acdd_core::contracts::ids::{GateId, NodeCursor, RunId, TreeOid, WorkerId};
use acdd_core::errors::{AcddError, ErrorCode};
use acdd_core::path_policy::WorkspacePathPolicy;
use acdd_core::ports::{CompositeDomainProvider, DomainActionReq, DomainCheckReq};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};

mod action;
pub(crate) mod checks;
pub(crate) mod claims;
mod memory_evidence;

use action::{mark_trace_failed_if_contract_error, recover_running_mutating_trace};
pub(crate) use checks::split_qualified_check;
use checks::{refresh_checks_if_stale, run_gate_checks, PostCommandRefreshCtx};
use memory_evidence::verify_memory_spec_evidence;

struct CapturedVerifyClaim {
    claim_revision: u32,
    contract_revision: u32,
    worker_id: Option<WorkerId>,
    node_version: u64,
    worktree: Option<String>,
}

impl CapturedVerifyClaim {
    fn of(node: &GateNodeRecord) -> Self {
        Self {
            claim_revision: node.claim_revision,
            contract_revision: node.contract_revision,
            worker_id: node.worker_id.clone(),
            node_version: node.node_version,
            worktree: node.worktree.clone(),
        }
    }
}

fn verify_active_node_cas<'a>(
    snapshot: &'a RunGraphSnapshot,
    node_id: &str,
    req: &VerifyReq,
    captured: Option<&CapturedVerifyClaim>,
) -> Result<&'a GateNodeRecord, AcddError> {
    let node = snapshot
        .nodes
        .iter()
        .find(|n| n.node_id.as_str() == node_id)
        .ok_or_else(|| {
            AcddError::new(
                ErrorCode::WorkflowSchemaInvalid,
                format!(
                    "node '{}' does not exist in run '{}'",
                    req.node, snapshot.run.run_id
                ),
            )
        })?;

    require_active_claim(node, "verify", req.claim_revision, req.worker_id.as_ref())?;
    if let Some(cap) = captured {
        if node.claim_revision != cap.claim_revision
            || node.contract_revision != cap.contract_revision
            || node.worker_id != cap.worker_id
            || node.node_version != cap.node_version
            || node.worktree != cap.worktree
        {
            return Err(AcddError::new(
                ErrorCode::StaleClaimRevision,
                format!(
                    "node '{node_id}' claim state changed concurrently during verify (claim_rev {}->{}, contract_rev {}->{}, version {}->{})",
                    cap.claim_revision,
                    node.claim_revision,
                    cap.contract_revision,
                    node.contract_revision,
                    cap.node_version,
                    node.node_version
                ),
            ));
        }
    }
    Ok(node)
}

/// Scope tree and changed paths observed for a node's checkout.
struct ScopeObservation {
    tree: TreeOid,
    changed_paths: Vec<String>,
    lint_paths: Vec<String>,
}

/// `save: none` gates skip git tree capture and derive paths from their declared inputs.
fn observe_scope(
    provider: &CompositeDomainProvider,
    snapshot: &RunGraphSnapshot,
    machine_gate: &MachineGateDef,
    node: &GateNodeRecord,
    admitted_scope: &[String],
    (target_worktree, policy): (&Path, &WorkspacePathPolicy),
    skip_git_tree: bool,
) -> Result<ScopeObservation, AcddError> {
    if skip_git_tree {
        let (changed_paths, lint_paths) = crate::usecases::submit::save_none_verify_paths(
            provider,
            snapshot,
            node,
            machine_gate,
            admitted_scope,
            target_worktree,
            policy,
        )?;
        return Ok(ScopeObservation {
            tree: TreeOid::new("0".repeat(40))?,
            changed_paths,
            lint_paths,
        });
    }
    let changed_paths = diff_scope_changed_paths(
        target_worktree,
        node.isolation,
        node.baseline_commit.as_ref(),
        node.claim_tree.as_ref(),
        policy,
    )?;
    Ok(ScopeObservation {
        tree: current_scope_tree(target_worktree, None, policy)?,
        lint_paths: changed_paths.clone(),
        changed_paths,
    })
}

/// Claim-time scope observation captured under the first repo lock.
struct PreScope {
    target_worktree: PathBuf,
    policy: WorkspacePathPolicy,
    started_at: String,
    skip_git_tree: bool,
    admitted_scope: Vec<String>,
    before: ScopeObservation,
    obs: ValidatedObservations,
    has_violations: bool,
}

/// Run-wide handles shared by every verify phase.
struct VerifyEnv<'a> {
    config: &'a StateEngineConfig,
    backend: &'a dyn StateBackend,
    provider: &'a CompositeDomainProvider,
    primary: PathBuf,
    layout: Option<RepoWorktreeLayout>,
    apply_failure_transition: bool,
}

/// Immutable per-claim inputs of the `call:` and `command:` phases.
struct GateRun<'a> {
    cursor: &'a NodeCursor,
    node_id: &'a acdd_core::contracts::ids::NodeId,
    gate_id: &'a GateId,
    gate_def: &'a GateDef,
    req: &'a VerifyReq,
    captured: &'a CapturedVerifyClaim,
    run_id: &'a RunId,
    target_worktree: &'a Path,
    admitted_scope: &'a [String],
    resolved_commands: &'a [String],
    log_relpath: &'a str,
    started_at: &'a str,
    candidate_tree_before: &'a TreeOid,
    execution_digest: &'a str,
    is_save_none: bool,
    recovery_only: bool,
}

type CallPhaseOutcome = (Option<ActionExecutionOutcome>, Option<i64>);

impl VerifyEnv<'_> {
    fn persist_and_finalize(
        &self,
        snapshot: &RunGraphSnapshot,
        machine_profile: &MachineProfileInput,
        obs: &ValidatedObservations,
        verify_input: &VerifyInput,
        existing_running_trace_id: Option<i64>,
    ) -> Result<VerifyResp, AcddError> {
        let eval = evaluate_verify(snapshot, machine_profile, obs, verify_input)?;
        if let Err(err) = &eval.outcome {
            if err.code == ErrorCode::MutatingActionUncertainOutcome {
                return Err(err.clone());
            }
        }

        let failure_transition = eval
            .failure_transition
            .as_ref()
            .filter(|_| self.apply_failure_transition);
        exec_tx_with(self.backend, |tx| {
            let trace_row_id = match existing_running_trace_id {
                Some(id) => id,
                None => {
                    let started = tx.start_trace(&eval.preconditions, &eval.trace_start)?;
                    started.trace_row_id.ok_or_else(|| {
                        AcddError::new(
                            ErrorCode::BackendConflict,
                            "start_trace returned no trace_row_id",
                        )
                    })?
                }
            };
            let mut finish = eval.trace_finish.clone();
            finish.trace_row_id = trace_row_id;
            tx.finish_trace(&finish)?;
            if let Some(failure_plan) = failure_transition {
                tx.apply_transition_plan(&snapshot.run.run_id, failure_plan)?;
            }
            Ok(())
        })?;

        let mut warnings = Vec::new();
        if let Err(err) = append_trace_event(
            self.layout.as_ref(),
            &self.primary,
            &snapshot.run.run_id,
            &TraceRecord::new(
                snapshot.run.run_id.clone(),
                Some(eval.trace_finish.finished_at.clone()),
                TraceEventKind::GateVerify {
                    node_cursor: verify_input.node_cursor.clone(),
                    claim_revision: eval.trace_start.claim_revision,
                    execution_digest: eval.execution_digest.clone(),
                    trace_status: eval.trace_finish.status.as_str().to_owned(),
                },
            ),
        ) {
            warnings.push(format!("post-commit trace event append failed: {err}"));
        }
        let store_seq = match self.backend.write_seq() {
            Ok(seq) => seq,
            Err(err) => {
                warnings.push(format!("post-commit write_seq read failed: {err}"));
                snapshot.run.generation
            }
        };
        let verify_event = TransitionEventEnvelope::new(
            store_seq,
            snapshot.run.run_id.clone(),
            TransitionEvent::Verified {
                node_id: eval.trace_start.node_id.clone(),
                claim_revision: eval.trace_start.claim_revision,
                execution_digest: eval.execution_digest.clone(),
                passed: eval.outcome.is_ok(),
            },
        );
        if let Err(err) =
            TelemetryTap.observe_events(&self.primary, snapshot, &[verify_event], None)
        {
            warnings.push(format!("post-commit telemetry snapshot failed: {err}"));
        }

        let passed = if eval.outcome.is_ok() {
            true
        } else if failure_transition.is_some() {
            false
        } else {
            eval.outcome?;
            unreachable!()
        };
        Ok(VerifyResp {
            run_id: snapshot.run.run_id.clone(),
            node_cursor: verify_input.node_cursor.clone(),
            claim_revision: eval.trace_start.claim_revision,
            trace_status: eval.trace_finish.status,
            execution_digest: eval.execution_digest,
            exit_code: eval.trace_finish.exit_code,
            check_results: eval.trace_finish.check_results,
            log_relpath: eval.trace_start.log_relpath,
            passed,
            budget: None,
            warnings,
        })
    }

    /// Phase 1 (caller holds `repo.lock` unless `save: none`): bind the claim to its checkout, observe the
    /// scope before execution, and auto-admit lazily scoped changed paths.
    fn capture_pre_scope(
        &self,
        loaded: &mut LoadedRunGraph,
        req: &VerifyReq,
        node_id: &str,
        is_save_none: bool,
    ) -> Result<PreScope, AcddError> {
        let node = verify_active_node_cas(&loaded.snapshot, node_id, req, None)?;
        let machine_gate = find_machine_gate(&loaded.snapshot, &loaded.machine_profile, node)?;
        let mut admitted_scope = container_scope(&loaded.snapshot, node);
        let skip_git_tree = loaded
            .machine_profile
            .save_none_skips_git_tree(machine_gate);
        let target_worktree = resolve_bound_node_worktree(
            self.config,
            &loaded.snapshot,
            node,
            req.worktree.as_deref(),
        )?;
        let policy = loaded.path_policy(self.config, self.backend, Some(&target_worktree))?;
        let started_at = acdd_core::platform::telemetry::now_utc_iso_ms();
        let before = observe_scope(
            self.provider,
            &loaded.snapshot,
            machine_gate,
            node,
            &admitted_scope,
            (&target_worktree, &policy),
            skip_git_tree,
        )?;
        let obs = ValidatedObservations {
            current_tree: Some(before.tree.clone()),
            changed_paths: before.changed_paths.clone(),
            path_policy: Some(policy.clone()),
            now_utc: started_at.clone(),
            ..ValidatedObservations::default()
        };
        let is_unscoped_root =
            node.task_ref.is_none() && node.kind == NodeKind::Gate && admitted_scope.is_empty();
        let scope_mode = effective_scope_mode(&loaded.snapshot, node);
        let static_task_scope: &[String] =
            crate::machine::graph::find_shard_root(&loaded.snapshot, node)
                .map_or(&[], |sr| sr.scope.as_slice());
        let has_violations = !detect_scope_violations(
            &loaded.snapshot,
            &loaded.machine_profile,
            &obs,
            ScopeBarrierPolicy {
                admitted_scope: &admitted_scope,
                is_unscoped_root_gate: is_unscoped_root,
                scope_mode,
                gate_allow_protected: &machine_gate.allow_protected_paths,
                static_task_scope,
            },
        )
        .is_empty();
        if !has_violations && scope_mode == ScopeMode::Lazy && !obs.changed_paths.is_empty() {
            self.admit_lazy_scope(loaded, req, node_id, &obs, !is_save_none)?;
            // Commands and post-run scope checks see the paths admitted above.
            let node = verify_active_node_cas(&loaded.snapshot, node_id, req, None)?;
            admitted_scope = container_scope(&loaded.snapshot, node);
        }
        Ok(PreScope {
            target_worktree,
            policy,
            started_at,
            skip_git_tree,
            admitted_scope,
            before,
            obs,
            has_violations,
        })
    }

    /// Single owner of lazy scope admission. The plan is first computed without the repo lock and a plan
    /// admitting nothing exits there. A caller holding the repo lock commits that plan; otherwise
    /// (`save: none`) the plan is recomputed under the lock from a fresh snapshot and freshly read spec
    /// `owners` before it commits, and the snapshot is reloaded.
    fn admit_lazy_scope(
        &self,
        loaded: &mut LoadedRunGraph,
        req: &VerifyReq,
        node_id: &str,
        obs: &ValidatedObservations,
        holds_repo_lock: bool,
    ) -> Result<(), AcddError> {
        let plan = |loaded: &LoadedRunGraph| -> Result<Option<TransitionPlan>, AcddError> {
            let owners = crate::context::slices::spec_owners_for_admission(
                self.config,
                &loaded.snapshot.run,
            )?;
            let node = verify_active_node_cas(&loaded.snapshot, node_id, req, None)?;
            plan_auto_admit_lazy_scope(
                &loaded.snapshot,
                &loaded.machine_profile,
                obs,
                node,
                &obs.changed_paths,
                &owners,
            )
        };
        let Some(mut lazy_plan) = plan(loaded)? else {
            return Ok(());
        };
        let _guard = if holds_repo_lock {
            None
        } else {
            let guard = acquire_repo_lock(self.layout.as_ref())?;
            loaded.reload_snapshot(self.backend)?;
            let Some(fresh_plan) = plan(loaded)? else {
                return Ok(());
            };
            lazy_plan = fresh_plan;
            guard
        };
        exec_tx_with(self.backend, |tx| {
            tx.apply_transition_plan(&loaded.snapshot.run.run_id, &lazy_plan)
        })?;
        loaded.reload_snapshot(self.backend)?;
        if let Some(node) = loaded
            .snapshot
            .nodes
            .iter()
            .find(|n| n.node_id.as_str() == node_id)
        {
            let scope = container_scope(&loaded.snapshot, node);
            let admitted_paths: Vec<String> = lazy_plan
                .node_patches
                .iter()
                .filter_map(|p| p.extended_scope.as_ref())
                .flat_map(|entries| entries.iter().map(|e| e.path.clone()))
                .collect();
            // allow-discard: best-effort post-commit telemetry sequence fallback
            let store_seq = self
                .backend
                .write_seq()
                .unwrap_or(loaded.snapshot.run.generation);
            let ev = TransitionEventEnvelope::new(
                store_seq,
                loaded.snapshot.run.run_id.clone(),
                TransitionEvent::ScopeAutoAdmitted {
                    node_id: node.node_id.clone(),
                    paths: admitted_paths,
                },
            );
            #[expect(
                clippy::let_underscore_must_use,
                reason = "telemetry snapshot is best-effort"
            )]
            // allow-discard: post-commit telemetry snapshot is best-effort
            let _ = TelemetryTap.observe_events(&self.primary, &loaded.snapshot, &[ev], None);
            if let Some(ref wid) = node.worker_id {
                if let (Ok(wt), Ok(node_cursor)) = (
                    resolve_bound_node_worktree(
                        self.config,
                        &loaded.snapshot,
                        node,
                        req.worktree.as_deref(),
                    ),
                    parse_cursor_for_snapshot(&loaded.snapshot, &req.node),
                ) {
                    #[expect(
                        clippy::let_underscore_must_use,
                        reason = "active claim mirror is best-effort"
                    )]
                    // allow-discard: post-commit active claim mirror refresh is best-effort
                    let _ = TelemetryTap.write_active_claim(
                        &wt,
                        Some(&crate::observability::ActiveClaimSnapshot {
                            schema_version: crate::observability::STATE_SNAPSHOT_SCHEMA_VERSION,
                            run_id: loaded.snapshot.run.run_id.clone(),
                            node_cursor,
                            claim_revision: node.claim_revision,
                            worker_id: wid.clone(),
                            scope,
                        }),
                        None,
                    );
                }
            }
        }
        Ok(())
    }

    /// Whether the gate's mutating `call:` already has a `Running` trace to recover.
    fn has_running_mutating_call(
        &self,
        run_id: &RunId,
        node: &GateNodeRecord,
        call: Option<&String>,
    ) -> Result<bool, AcddError> {
        let Some(call_ref) = call else {
            return Ok(false);
        };
        Ok(self
            .provider
            .action_capability(call_ref)
            .is_ok_and(|c| c.mutating)
            && self
                .backend
                .latest_trace(run_id, node.node_id.as_str(), node.claim_revision)?
                .is_some_and(|t| {
                    t.status == TraceStatus::Running
                        && t.action_id.as_ref().map(|a| a.as_str()) == Some(call_ref.as_str())
                }))
    }

    /// Phase 2 (no `repo.lock` while the action runs): execute the optional `call:` with crash recovery.
    fn execute_call(&self, g: &GateRun<'_>) -> Result<CallPhaseOutcome, AcddError> {
        let Some(call_ref) = g.gate_def.call.as_ref() else {
            return Ok((None, None));
        };
        let cap = self.provider.action_capability(call_ref)?;
        let with_params = g.gate_def.with.clone().unwrap_or_else(|| json!({}));
        self.provider.validate_action_ref(call_ref, &with_params)?;
        let idempotency_key = format!(
            "{}:{}:{}:{}",
            g.run_id, g.node_id, g.captured.claim_revision, g.execution_digest
        );

        let call_lock = if g.is_save_none {
            None
        } else {
            acquire_repo_lock(self.layout.as_ref())?
        };
        let call_snap = self.backend.load_run_graph(g.run_id)?.ok_or_else(|| {
            AcddError::new(ErrorCode::BackendConflict, "run disappeared before call")
        })?;
        let call_node =
            verify_active_node_cas(&call_snap, g.node_id.as_str(), g.req, Some(g.captured))?;
        let mut prev_abort_row = None;
        if let Some(prev) =
            self.backend
                .latest_trace(g.run_id, g.node_id.as_str(), call_node.claim_revision)?
        {
            if prev.status == TraceStatus::Running {
                let prev_row_id = prev.trace_row_id.ok_or_else(|| {
                    AcddError::new(
                        ErrorCode::BackendConflict,
                        "running trace missing trace_row_id",
                    )
                })?;
                if cap.mutating
                    && prev.action_id.as_ref().map(|a| a.as_str()) == Some(call_ref.as_str())
                {
                    drop(call_lock);
                    return Ok(recover_running_mutating_trace(
                        self.provider,
                        call_ref,
                        cap,
                        prev.idempotency_key.as_deref(),
                        prev_row_id,
                        &idempotency_key,
                    ));
                }
                prev_abort_row = Some(prev_row_id);
            }
        }
        if g.recovery_only {
            drop(call_lock);
            return Ok((None, None));
        }

        let preconditions = crate::machine::graph::build_preconditions(
            &call_snap,
            &[call_node.node_id.as_str()],
            Some(call_node),
        );
        let trace_row = exec_tx_with(self.backend, |tx| {
            if let Some(prev_row_id) = prev_abort_row {
                tx.finish_trace(&TraceFinishInput {
                    trace_row_id: prev_row_id,
                    status: TraceStatus::Aborted,
                    exit_code: None,
                    passed_tests: Vec::new(),
                    failed_tests: Vec::new(),
                    check_results: Vec::new(),
                    candidate_tree_after: Some(g.candidate_tree_before.clone()),
                    execution_digest: None,
                    finished_at: acdd_core::platform::telemetry::now_utc_iso_ms(),
                })?;
            }
            tx.start_trace(
                &preconditions,
                &TraceStartInput {
                    run_id: g.run_id.clone(),
                    node_id: call_node.node_id.clone(),
                    claim_revision: call_node.claim_revision,
                    contract_revision: call_node.contract_revision,
                    execution_digest: g.execution_digest.to_owned(),
                    idempotency_key: Some(idempotency_key.clone()),
                    command_id: g
                        .gate_def
                        .command
                        .as_deref()
                        .map(acdd_core::contracts::ids::CommandId::new)
                        .transpose()?,
                    command_line: g.resolved_commands.first().cloned(),
                    action_id: Some(acdd_core::contracts::ids::ActionId::new(call_ref.clone())?),
                    test_target: g.req.test_target.clone(),
                    candidate_tree_before: g.candidate_tree_before.clone(),
                    log_relpath: g.log_relpath.to_owned(),
                    started_at: g.started_at.to_owned(),
                },
            )
        })?;
        let trace_row_id = trace_row.trace_row_id.ok_or_else(|| {
            AcddError::new(ErrorCode::BackendConflict, "start_trace missing row id")
        })?;
        drop(call_lock);
        acdd_core::platform::failpoint::hit("verify_after_start_trace");

        let action_req = DomainActionReq {
            run_id: g.run_id.clone(),
            node_cursor: g.cursor.clone(),
            gate_id: g.gate_id.clone(),
            worker_id: call_node.worker_id.clone(),
            workspace_root: self.primary.clone(),
            worktree: g.target_worktree.to_path_buf(),
            admitted_scope: g.admitted_scope.to_vec(),
        };
        let outcome = match self.provider.execute_action(
            call_ref,
            &with_params,
            &idempotency_key,
            &action_req,
        ) {
            Ok(_res) => ActionExecutionOutcome::Succeeded,
            Err(err) => {
                mark_trace_failed_if_contract_error(
                    self.backend,
                    self.layout.as_ref(),
                    trace_row_id,
                    g.candidate_tree_before,
                    &err,
                )?;
                ActionExecutionOutcome::Failed(err.to_string())
            }
        };
        Ok((Some(outcome), Some(trace_row_id)))
    }

    /// Phase 2: execute the optional `command:` slot in the bound worktree.
    fn execute_command(
        &self,
        g: &GateRun<'_>,
        profile: &ResolvedWorkflow,
    ) -> Result<Option<CommandExecOutcome>, AcddError> {
        let Some(cmd_id) = g.gate_def.command.as_ref() else {
            return Ok(None);
        };
        let command = profile
            .commands
            .get(cmd_id)
            .ok_or_else(|| {
                AcddError::new(
                    ErrorCode::WorkflowSchemaInvalid,
                    format!("unknown command slot '{cmd_id}'"),
                )
            })?
            .clone();
        Ok(Some(execute_gate_commands(&CommandExecReq {
            run_id: g.run_id.clone(),
            node_cursor: g.cursor.clone(),
            claim_revision: g.captured.claim_revision,
            worktree: g.target_worktree.to_path_buf(),
            primary_worktree: self.primary.clone(),
            command_id: acdd_core::contracts::ids::CommandId::new(cmd_id.clone())?,
            command,
            scope: g.admitted_scope.to_vec(),
            profile_scope_args: profile.scope_args_by_pattern.clone(),
            test_target: g.req.test_target.clone(),
            limits: profile.limits.clone(),
        })?))
    }
}

/// Whether the addressed gate is `save: none` (no verify-wide repo lock).
fn is_save_none_gate(loaded: &LoadedRunGraph, raw_cursor: &str) -> bool {
    parse_cursor_for_snapshot(&loaded.snapshot, raw_cursor) // allow-discard: invalid cursor takes locked verify path
        .ok()
        .and_then(|c| c.to_node_id().ok()) // allow-discard: invalid node id takes normal locked verify path
        .and_then(|nid| {
            loaded
                .snapshot
                .nodes
                .iter()
                .find(|n| n.node_id.as_str() == nid)
        })
        .and_then(|node| find_profile_gate_def_for_node(&loaded.snapshot, &loaded.profile, node))
        .is_some_and(|g| g.save == crate::workflow::SavePolicy::None)
}

/// Execution-dependent part of a [`VerifyInput`].
struct ExecutedGate {
    command_line: Option<String>,
    log_relpath: String,
    index_generation: Option<String>,
    live_files_digest: Option<String>,
    exec_obs: VerifyExecutionObservation,
}

fn verify_input(
    req: VerifyReq,
    cursor: NodeCursor,
    gate_def: GateDef,
    resolved_commands: Vec<String>,
    started_at: String,
    executed: ExecutedGate,
) -> Result<VerifyInput, AcddError> {
    Ok(VerifyInput {
        node_cursor: cursor,
        worker_id: req.worker_id,
        claim_revision: req.claim_revision,
        test_target: req.test_target,
        command_id: gate_def
            .command
            .map(acdd_core::contracts::ids::CommandId::new)
            .transpose()?,
        command_line: executed.command_line,
        resolved_commands,
        action_id: gate_def
            .call
            .map(acdd_core::contracts::ids::ActionId::new)
            .transpose()?,
        index_generation: executed.index_generation,
        live_files_digest: executed.live_files_digest,
        log_relpath: executed.log_relpath,
        started_at,
        exec_obs: executed.exec_obs,
    })
}

pub(crate) fn handle_verify_dyn(
    config: &StateEngineConfig,
    backend: &dyn StateBackend,
    provider: &CompositeDomainProvider,
    req: VerifyReq,
) -> Result<VerifyResp, AcddError> {
    handle_verify_with_failure_return(config, backend, provider, req, false)
}

pub(crate) fn handle_verify_with_failure_return(
    config: &StateEngineConfig,
    backend: &dyn StateBackend,
    provider: &CompositeDomainProvider,
    req: VerifyReq,
    apply_failure_transition: bool,
) -> Result<VerifyResp, AcddError> {
    ensure_state_enabled(config)?;
    let primary = primary_workspace_root(config);
    let env = VerifyEnv {
        config,
        backend,
        provider,
        layout: resolve_repo_layout_optional(&primary)?,
        primary,
        apply_failure_transition,
    };

    // Phase 1 (`repo.lock` unless `save: none`): bind the claim, observe the scope, auto-admit lazy scope.
    let load =
        || load_active_run_graph(config, backend, req.run.as_deref(), req.worktree.as_deref());
    let initial = load()?;
    let is_save_none = is_save_none_gate(&initial, &req.node);
    let pre_lock = if is_save_none {
        None
    } else {
        acquire_repo_lock(env.layout.as_ref())?
    };
    let mut loaded = if is_save_none { initial } else { load()? };
    let cursor = parse_cursor_for_snapshot(&loaded.snapshot, &req.node)?;
    let node_id = cursor.to_node_id()?;
    let scope = env.capture_pre_scope(&mut loaded, &req, &node_id, is_save_none)?;

    let node = verify_active_node_cas(&loaded.snapshot, &node_id, &req, None)?;
    let captured = CapturedVerifyClaim::of(node);
    let gate_def = find_profile_gate_def_for_node(&loaded.snapshot, &loaded.profile, node)
        .ok_or_else(|| {
            AcddError::new(
                ErrorCode::WorkflowSchemaInvalid,
                format!("no gate definition found for '{cursor}'"),
            )
        })?;
    let gate_id = GateId::new(&gate_def.id)?;
    let machine_gate = find_machine_gate(&loaded.snapshot, &loaded.machine_profile, node)?;
    let run_id = &loaded.snapshot.run.run_id;
    let resolved_commands = resolve_commands(
        &loaded.profile,
        &gate_def,
        &scope.admitted_scope,
        req.test_target.as_deref(),
    )?;
    let log_relpath =
        crate::runner::next_attempt_log_relpath(&env.primary, run_id, &cursor, node.claim_revision);
    let recovery_only = scope.has_violations;
    if recovery_only && !env.has_running_mutating_call(run_id, node, gate_def.call.as_ref())? {
        drop(pre_lock);
        let tree_before = scope.before.tree;
        let executed = ExecutedGate {
            command_line: resolved_commands.first().cloned(),
            log_relpath,
            index_generation: None,
            live_files_digest: None,
            exec_obs: VerifyExecutionObservation {
                timed_out: false,
                aborted: false,
                exit_code: None,
                stderr_tail: String::new(),
                check_results: Vec::new(),
                action_outcome: None,
                candidate_tree_after: Some(tree_before.clone()),
                candidate_tree_before: tree_before,
            },
        };
        let input = verify_input(
            req,
            cursor,
            gate_def,
            resolved_commands,
            scope.started_at,
            executed,
        )?;
        let result = env.persist_and_finalize(
            &loaded.snapshot,
            &loaded.machine_profile,
            &scope.obs,
            &input,
            None,
        );
        backend.after_commit_maintenance()?;
        return result;
    }
    // Phase 1 has captured/persisted its snapshot. Release the repository lock
    // before any Phase 2/3 work can acquire the same process-level flock.
    drop(pre_lock);

    // Phase 2 (no `repo.lock`): run domain `checks:`, optional `call:`, and optional `command:`.
    let check_req = DomainCheckReq {
        run_id: run_id.clone(),
        node_cursor: cursor.clone(),
        gate_id: gate_id.clone(),
        workspace_root: env.primary.clone(),
        worktree: scope.target_worktree.clone(),
        admitted_scope: scope.admitted_scope.clone(),
        changed_paths: scope.before.lint_paths.clone(),
        test_target: req.test_target.clone(),
        path_policy: scope.policy.clone(),
        baseline_ref: crate::context::baseline_ref_for_node(&loaded.snapshot, node),
        node_tags: node.tags.clone(),
        deferred_public_seams: crate::context::slices::extract_deferred_public_seams(
            &loaded.snapshot,
            node,
        ),
        candidate_tree: Some(scope.before.tree.clone()),
        gate_trees: checks::collect_sibling_gate_trees(&loaded.snapshot, node),
    };
    let (mut check_results, mut index_generation, mut live_files_digest) =
        run_gate_checks(provider, &gate_def, &check_req)?;
    verify_memory_spec_evidence(
        config,
        backend,
        provider,
        &check_req,
        &gate_def,
        &mut check_results,
    )?;

    let checks_params = Value::Array(
        machine_gate
            .checks
            .iter()
            .map(|c| json!({ "name": c.qualified_name, "params": c.params }))
            .collect(),
    );
    let execution_digest = compute_execution_digest(&ExecutionDigestInput {
        contract_revision: node.contract_revision,
        gate_def_digest: machine_gate.definition_digest.clone(),
        admitted_scope: scope.admitted_scope.clone(),
        resolved_commands: resolved_commands.clone(),
        test_target: req.test_target.clone(),
        call_with: machine_gate.with_params.clone(),
        checks_params,
        index_generation: index_generation.clone(),
        live_files_digest: live_files_digest.clone(),
    })?;

    let run_node_id = acdd_core::contracts::ids::NodeId::new(node_id.clone())?;
    let run = GateRun {
        cursor: &cursor,
        node_id: &run_node_id,
        gate_id: &gate_id,
        gate_def: &gate_def,
        req: &req,
        captured: &captured,
        run_id,
        target_worktree: &scope.target_worktree,
        admitted_scope: &scope.admitted_scope,
        resolved_commands: &resolved_commands,
        log_relpath: &log_relpath,
        started_at: &scope.started_at,
        candidate_tree_before: &scope.before.tree,
        execution_digest: &execution_digest,
        is_save_none,
        recovery_only,
    };
    let (action_outcome, existing_running_trace_id) = env.execute_call(&run)?;
    let action_failed = matches!(
        action_outcome,
        Some(ActionExecutionOutcome::Failed(_) | ActionExecutionOutcome::UncertainCrash)
    );
    let cmd_outcome = if action_failed || recovery_only {
        None
    } else {
        env.execute_command(&run, &loaded.profile)?
    };
    refresh_checks_if_stale(
        PostCommandRefreshCtx {
            config,
            backend,
            provider,
            gate_def: &gate_def,
            check_req: &check_req,
            cmd_outcome: cmd_outcome.as_ref(),
            skip_git_tree: scope.skip_git_tree,
            before_tree: &scope.before.tree,
        },
        &mut check_results,
        &mut index_generation,
        &mut live_files_digest,
    )?;

    // Phase 3 (re-acquire `repo.lock` unless `save: none`): CAS-check node state, re-capture post-execution tree, persist trace.
    let post_lock = if is_save_none {
        None
    } else {
        acquire_repo_lock(env.layout.as_ref())?
    };
    let latest_snapshot = backend.load_run_graph(run_id)?.ok_or_else(|| {
        AcddError::new(ErrorCode::BackendConflict, "run disappeared during verify")
    })?;
    let latest_node = verify_active_node_cas(&latest_snapshot, &node_id, &req, Some(&captured))?;
    let after = observe_scope(
        env.provider,
        &latest_snapshot,
        find_machine_gate(&latest_snapshot, &loaded.machine_profile, latest_node)?,
        latest_node,
        &scope.admitted_scope,
        (&scope.target_worktree, &scope.policy),
        scope.skip_git_tree,
    )?;
    let post_obs = ValidatedObservations {
        current_tree: Some(after.tree.clone()),
        changed_paths: after.changed_paths,
        path_policy: Some(scope.policy.clone()),
        now_utc: acdd_core::platform::telemetry::now_utc_iso_ms(),
        ..ValidatedObservations::default()
    };

    let (command_line, exit_code, timed_out, aborted, stderr_tail, final_log_relpath) =
        match cmd_outcome {
            Some(c) => (
                Some(c.command_line),
                c.exit_code,
                c.timed_out,
                c.aborted,
                c.stderr_tail,
                c.log_relpath,
            ),
            None => (
                resolved_commands.first().cloned(),
                None,
                false,
                false,
                String::new(),
                log_relpath,
            ),
        };
    let executed = ExecutedGate {
        command_line,
        log_relpath: final_log_relpath,
        index_generation,
        live_files_digest,
        exec_obs: VerifyExecutionObservation {
            timed_out,
            aborted,
            exit_code,
            stderr_tail,
            check_results,
            action_outcome,
            candidate_tree_before: scope.before.tree,
            candidate_tree_after: Some(after.tree),
        },
    };
    let input = verify_input(
        req,
        cursor,
        gate_def,
        resolved_commands,
        scope.started_at,
        executed,
    )?;
    let res = env.persist_and_finalize(
        &latest_snapshot,
        &loaded.machine_profile,
        &post_obs,
        &input,
        existing_running_trace_id,
    );
    drop(post_lock);
    backend.after_commit_maintenance()?;
    let mut resp = res?;
    if let Some(tree) = post_obs.current_tree.as_ref() {
        resp.budget = crate::usecases::submit::live_budget_status(
            (config, backend),
            provider,
            &loaded.machine_profile,
            &crate::usecases::submit::BudgetTarget {
                snapshot: &latest_snapshot,
                node: latest_node,
                worktree: &scope.target_worktree,
                tree,
                policy: &scope.policy,
            },
        );
    }
    Ok(resp)
}

/// Resolve deterministic rendered command lines for a gate's `command:`.
pub(crate) fn resolve_commands(
    profile: &ResolvedWorkflow,
    gate_def: &GateDef,
    admitted_scope: &[String],
    test_target: Option<&str>,
) -> Result<Vec<String>, AcddError> {
    let Some(ref cmd_id) = gate_def.command else {
        return Ok(Vec::new());
    };
    let cmd_def = profile.commands.get(cmd_id).ok_or_else(|| {
        AcddError::new(
            ErrorCode::WorkflowSchemaInvalid,
            format!(
                "gate '{}' references unknown command '{cmd_id}'",
                gate_def.id
            ),
        )
    })?;
    let invocations = resolve_command_for_scope(cmd_def, admitted_scope)?;
    Ok(render_deduped_segments(
        &invocations,
        admitted_scope,
        &profile.scope_args_by_pattern,
        test_target,
    )?
    .into_iter()
    .map(|(_, seg)| seg)
    .collect())
}

pub(crate) fn find_machine_gate<'a>(
    snapshot: &RunGraphSnapshot,
    profile: &'a MachineProfileInput,
    node: &GateNodeRecord,
) -> Result<&'a crate::machine::MachineGateDef, AcddError> {
    crate::machine::graph::resolve_gate_def_in_snapshot(snapshot, profile, node)
}
