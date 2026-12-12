//! Submit preflight, trace freshness verification, and `need:` drift stale-marking.

use crate::git_ops::commit::find_claim_commit_in_range;
use crate::git_ops::snapshot::{current_scope_tree, diff_scope_changed_paths};

pub(crate) fn save_none_verify_paths(
    snapshot: &crate::types::RunGraphSnapshot,
    node: &crate::types::GateNodeRecord,
    gate: &crate::machine::MachineGateDef,
    admitted_scope: &[String],
    target_worktree: &std::path::Path,
    policy: &acdd_core::path_policy::WorkspacePathPolicy,
) -> Result<(Vec<String>, Vec<String>), AcddError> {
    let has_call = gate.call.is_some();
    let has_lint = gate.checks.iter().any(|c| c.qualified_name == "code.lint");
    let check_scope = node.kind == crate::types::NodeKind::Gate
        && node.task_ref.is_some()
        && !admitted_scope.is_empty()
        && gate.independent_from.is_empty()
        && gate.need.is_empty()
        && crate::machine::scope::effective_scope_mode(snapshot, node)
            == crate::machine::scope::ScopeMode::Lazy;
    let changed = if has_call || has_lint || check_scope {
        save_none_changed_paths(target_worktree, node, policy)?
    } else {
        Vec::new()
    };
    let pre = if has_call || check_scope {
        changed.clone()
    } else {
        Vec::new()
    };
    let lint = if has_lint { changed } else { Vec::new() };
    Ok((pre, lint))
}

pub(crate) fn save_none_changed_paths(
    target_worktree: &std::path::Path,
    node: &crate::types::GateNodeRecord,
    policy: &acdd_core::path_policy::WorkspacePathPolicy,
) -> Result<Vec<String>, AcddError> {
    let base = node
        .baseline_commit
        .clone()
        .or_else(|| crate::git_ops::commit::current_head_commit(target_worktree).ok());
    match base {
        Some(b) => diff_scope_changed_paths(
            target_worktree,
            crate::types::IsolationMode::Worktree,
            Some(&b),
            None,
            policy,
        ),
        None => Ok(Vec::new()),
    }
}
use crate::machine::verify::detect_scope_violations;
use crate::machine::{
    compute_execution_digest, container_scope, evaluate_submit, ExecutionDigestInput,
    MachineGateDef, MachineProfileInput, MachineProofKind, SubmitEvaluation, SubmitInput,
};
use crate::store::traits::{exec_tx_with, StateBackend};
use crate::types::{
    GateNodeRecord, GateTraceRecord, NodeKind, NodeStatus, RunGraphSnapshot, SaveAction,
    SubmitAction, TraceStatus, ValidatedObservations,
};
use crate::usecases::config::StateEngineConfig;
use crate::usecases::dto::SubmitReq;
use crate::usecases::lifecycle::{
    compute_archive_relpath, load_active_run_graph, parse_cursor_for_snapshot,
    resolve_bound_node_worktree,
};
use crate::usecases::verify::{find_machine_gate, resolve_commands, split_qualified_check};
use crate::workflow::ResolvedWorkflow;
use acdd_core::config::CLAIM_TRAILER_KEY;
use acdd_core::contracts::ids::{GateId, NodeCursor, TreeOid};
use acdd_core::errors::{AcddError, ErrorCode};
use acdd_core::fs::checked_child;
use acdd_core::path_policy::WorkspacePathPolicy;
use acdd_core::ports::{CompositeDomainProvider, DomainCheckReq, FreshnessObservation};
use serde_json::json;
use std::path::Path;

pub(super) struct SubmitPreflight {
    pub(super) primary: std::path::PathBuf,
    pub(super) target_worktree: std::path::PathBuf,
    pub(super) snapshot: RunGraphSnapshot,
    pub(super) resolved_profile: ResolvedWorkflow,
    pub(super) node: GateNodeRecord,
    pub(super) machine_gate: MachineGateDef,
    pub(super) cursor: NodeCursor,
    pub(super) admitted_scope: Vec<String>,
    pub(super) current_tree: TreeOid,
    pub(super) policy: WorkspacePathPolicy,
    pub(super) existing_fresh: Option<GateTraceRecord>,
}

pub(super) fn inspect_submit_preflight(
    config: &StateEngineConfig,
    backend: &dyn StateBackend,
    primary: &Path,
    req: &SubmitReq,
    preloaded: Option<&crate::usecases::lifecycle::LoadedRunGraph>,
    lock_free: bool,
) -> Result<Option<SubmitPreflight>, AcddError> {
    let owned_loaded;
    let loaded = match preloaded {
        Some(l) => l,
        None => {
            owned_loaded = load_active_run_graph(
                config,
                backend,
                req.run.as_deref(),
                req.worktree.as_deref(),
            )?;
            &owned_loaded
        }
    };
    let cursor = parse_cursor_for_snapshot(&loaded.snapshot, &req.node)?;
    let node_id = cursor.to_node_id()?;
    let Some(node) = loaded
        .snapshot
        .nodes
        .iter()
        .find(|n| n.node_id == node_id)
        .cloned()
    else {
        return Ok(None);
    };
    if node.status == NodeStatus::InProgress && node.worker_id.as_ref() != Some(&req.worker_id) {
        return Err(AcddError::new(
            ErrorCode::TaskAlreadyClaimed,
            format!("node '{}' is claimed by another worker", node.node_id),
        ));
    }
    if node.status != NodeStatus::InProgress
        || node.claim_revision == 0
        || node.worker_id.as_ref() != Some(&req.worker_id)
        || req
            .claim_revision
            .is_some_and(|expected| expected != node.claim_revision)
    {
        return Ok(None);
    }
    let machine_gate = find_machine_gate(&loaded.snapshot, &loaded.machine_profile, &node)?.clone();
    let target_worktree =
        resolve_bound_node_worktree(config, &loaded.snapshot, &node, req.worktree.as_deref())?;

    if machine_gate.save.archive()
        && !loaded.snapshot.run.is_ephemeral
        && machine_gate.save.post_action() == SaveAction::Commit
    {
        if let Some(ref spec_rel) = loaded.snapshot.run.spec_path {
            let archive_rel = compute_archive_relpath(
                config,
                loaded.snapshot.run.collection.as_deref(),
                spec_rel,
            )?;
            let trailer_needle = format!(
                "{CLAIM_TRAILER_KEY}: {}/{}/{}",
                loaded.snapshot.run.run_id, node.node_id, node.claim_revision
            );
            if checked_child(&target_worktree, Path::new(&archive_rel)).is_ok_and(|p| p.is_file())
                && find_claim_commit_in_range(
                    &target_worktree,
                    loaded.snapshot.run.target_base_commit.as_ref(),
                    &trailer_needle,
                )?
                .is_some()
            {
                return Ok(None);
            }
        }
    }

    let needs_trace = matches!(
        machine_gate.proof,
        MachineProofKind::Command | MachineProofKind::Call
    ) || !machine_gate.checks.is_empty()
        || machine_gate.command.is_some()
        || machine_gate.call.is_some();
    if !needs_trace {
        return Ok(None);
    }

    let policy = loaded.path_policy(config, backend, Some(&target_worktree))?;
    let current_tree = if lock_free {
        TreeOid::new("0".repeat(40))?
    } else {
        current_scope_tree(&target_worktree, None, &policy)?
    };
    if machine_gate.save.immutable() && node.claim_tree.as_ref() != Some(&current_tree) {
        return Ok(None);
    }

    let admitted_scope = container_scope(&loaded.snapshot, &node);
    let is_unscoped_root =
        node.task_ref.is_none() && node.kind == NodeKind::Gate && admitted_scope.is_empty();
    let changed_paths = if lock_free {
        Vec::new()
    } else {
        diff_scope_changed_paths(
            &target_worktree,
            node.isolation,
            node.baseline_commit.as_ref(),
            node.claim_tree.as_ref(),
            &policy,
        )?
    };
    let pre_obs = ValidatedObservations {
        current_tree: Some(current_tree.clone()),
        changed_paths,
        path_policy: Some(policy.clone()),
        now_utc: acdd_core::platform::telemetry::now_utc_iso_ms(),
        ..ValidatedObservations::default()
    };
    let scope_mode = crate::machine::scope::effective_scope_mode(&loaded.snapshot, &node);
    if !detect_scope_violations(
        &loaded.snapshot,
        &loaded.machine_profile,
        &pre_obs,
        &admitted_scope,
        is_unscoped_root,
        scope_mode,
    )
    .is_empty()
    {
        return Ok(None);
    }

    let existing_fresh =
        select_fresh_candidate_trace(&loaded.snapshot, &node, TraceStatus::Passed, &current_tree);

    Ok(Some(SubmitPreflight {
        primary: primary.to_path_buf(),
        target_worktree,
        snapshot: loaded.snapshot.clone(),
        resolved_profile: loaded.profile.clone(),
        node,
        machine_gate,
        cursor,
        admitted_scope,
        current_tree,
        policy,
        existing_fresh,
    }))
}

fn select_fresh_candidate_trace(
    snapshot: &RunGraphSnapshot,
    node: &GateNodeRecord,
    required_status: TraceStatus,
    current_tree: &TreeOid,
) -> Option<GateTraceRecord> {
    snapshot
        .traces
        .iter()
        .filter(|t| {
            t.node_id == node.node_id
                && t.claim_revision == node.claim_revision
                && t.contract_revision == node.contract_revision
                && t.status == required_status
                && &t.candidate_tree_before == current_tree
                && t.candidate_tree_after.as_ref() == Some(current_tree)
        })
        .max_by_key(|t| t.trace_row_id.unwrap_or(0))
        .cloned()
}

pub(super) fn observe_existing_trace_freshness(
    provider: &CompositeDomainProvider,
    preflight: &SubmitPreflight,
    req: &SubmitReq,
    tr: &GateTraceRecord,
) -> Result<Option<String>, AcddError> {
    let SubmitPreflight {
        primary,
        target_worktree,
        snapshot,
        resolved_profile,
        node,
        machine_gate,
        cursor,
        admitted_scope,
        policy,
        ..
    } = preflight;
    let gate_def =
        crate::usecases::queries::find_profile_gate_def_for_node(snapshot, resolved_profile, node)
            .ok_or_else(|| {
                AcddError::new(
                    ErrorCode::WorkflowSchemaInvalid,
                    format!("no gate definition found for '{cursor}'"),
                )
            })?;
    let checks_params = serde_json::Value::Array(
        machine_gate
            .checks
            .iter()
            .map(|c| json!({ "name": c.qualified_name, "params": c.params }))
            .collect(),
    );
    let effective_test_target = req.test_target.as_deref().or(tr.test_target.as_deref());
    let trace_commands = resolve_commands(
        resolved_profile,
        &gate_def,
        admitted_scope,
        effective_test_target,
    )?;
    let live_changed_paths = if machine_gate.save == crate::workflow::SavePolicy::None
        && node
            .claim_tree
            .as_ref()
            .is_some_and(|t| t.as_str().chars().all(|c| c == '0'))
    {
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
    let check_req = DomainCheckReq {
        run_id: snapshot.run.run_id.clone(),
        node_cursor: cursor.clone(),
        gate_id: GateId::new(&gate_def.id)?,
        workspace_root: primary.to_path_buf(),
        worktree: target_worktree.to_path_buf(),
        admitted_scope: admitted_scope.to_vec(),
        changed_paths: live_changed_paths,
        test_target: effective_test_target.map(ToOwned::to_owned),
        path_policy: policy.clone(),
        baseline_ref: crate::context::baseline_ref_for_node(snapshot, node),
        node_tags: node.tags.clone(),
        deferred_public_seams: crate::context::slices::extract_deferred_public_seams(
            snapshot, node,
        ),
    };
    let mut live_index_gens = Vec::new();
    let mut live_salts = Vec::new();
    for chk in &gate_def.checks {
        let (domain, check_name) = split_qualified_check(&chk.check)?;
        match provider
            .observe_freshness(&chk.check, &chk.with, &check_req)
            .map_err(|err| {
                AcddError::from_anyhow(&err).cloned().unwrap_or_else(|| {
                    AcddError::new(
                        ErrorCode::GateVerificationFailed,
                        format!(
                            "domain check '{}' freshness check errored: {err}",
                            chk.check
                        ),
                    )
                })
            })? {
            FreshnessObservation::Passed {
                index_generation,
                execution_digest_salt,
            } => {
                if let Some(gen) = index_generation {
                    live_index_gens.push(format!("{domain}.{check_name}:{gen}"));
                }
                if let Some(salt) = execution_digest_salt {
                    live_salts.push(format!("{domain}.{check_name}:{salt}"));
                }
            }
            FreshnessObservation::Failed { .. } => return Ok(None),
        }
    }
    let index_generation = crate::usecases::lifecycle::combine_check_observations(&live_index_gens);
    let live_files_digest = crate::usecases::lifecycle::combine_check_observations(&live_salts);
    let digest_input = ExecutionDigestInput {
        contract_revision: node.contract_revision,
        gate_def_digest: machine_gate.definition_digest.clone(),
        admitted_scope: admitted_scope.to_vec(),
        resolved_commands: trace_commands,
        test_target: effective_test_target.map(ToOwned::to_owned),
        call_with: machine_gate.with_params.clone(),
        checks_params,
        index_generation,
        live_files_digest,
    };
    let expected_digest = compute_execution_digest(&digest_input)?;
    Ok((tr.execution_digest == expected_digest).then_some(expected_digest))
}

fn clear_immutable_in_gates(
    gates: &mut [MachineGateDef],
    gate_id: &str,
    in_swarm: bool,
    want_swarm: bool,
) {
    for gate in gates {
        if in_swarm == want_swarm && gate.id.as_str() == gate_id {
            gate.save.clear_immutable();
        }
        clear_immutable_in_gates(&mut gate.children, gate_id, in_swarm, want_swarm);
        if let Some(ref mut sw) = gate.swarm {
            clear_immutable_in_gates(&mut sw.gates, gate_id, true, want_swarm);
        }
    }
}

fn mark_drifted_need_predecessors_stale(
    backend: &dyn StateBackend,
    snapshot: &RunGraphSnapshot,
    machine_profile: &MachineProfileInput,
    node: &GateNodeRecord,
    observations: &ValidatedObservations,
    req: &SubmitReq,
) -> Result<(), AcddError> {
    let mut probe_profile = machine_profile.clone();
    clear_immutable_in_gates(
        &mut probe_profile.gates,
        &node.gate_id,
        false,
        node.task_ref.is_some(),
    );
    let probe_input = SubmitInput {
        node_cursor: NodeCursor::from_node_id(&node.node_id)?,
        action: SubmitAction::Pass,
        worker_id: req.worker_id.clone(),
        claim_revision: req.claim_revision,
        expected_execution_digest: None,
        rejection_findings: None,
        custom_evidence: req.custom_evidence.clone(),
        verified_invariants: req.verified_invariants.clone(),
        snapshot_commit: None,
        summary: req.summary.clone(),
    };
    match evaluate_submit(snapshot, &probe_profile, observations, &probe_input) {
        Ok(SubmitEvaluation::MarkStaleAndReject {
            stale_node_ids,
            preconditions,
            ..
        }) => {
            exec_tx_with(backend, |tx| {
                tx.mark_nodes_stale(
                    &snapshot.run.run_id,
                    &preconditions,
                    &stale_node_ids,
                    &observations.now_utc,
                )
            })?;
        }
        Err(err) if err.code == ErrorCode::OutOfScopeChanges => {
            return Err(err);
        }
        Ok(_) | Err(_) => {}
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
pub(super) fn ensure_fresh_trace(
    backend: &dyn StateBackend,
    snapshot: &RunGraphSnapshot,
    resolved_profile: &ResolvedWorkflow,
    machine_profile: &MachineProfileInput,
    node: &GateNodeRecord,
    machine_gate: &MachineGateDef,
    cursor: &NodeCursor,
    _admitted_scope: &[String],
    current_tree: &TreeOid,
    changed_paths: &[String],
    policy: &WorkspacePathPolicy,
    req: &SubmitReq,
    verified_hint: Option<&(TreeOid, String)>,
) -> Result<Option<String>, AcddError> {
    if machine_gate.save.immutable() {
        if let Some(ref claim_tree) = node.claim_tree {
            if claim_tree != current_tree {
                mark_drifted_need_predecessors_stale(
                    backend,
                    snapshot,
                    machine_profile,
                    node,
                    &ValidatedObservations {
                        current_tree: Some(current_tree.clone()),
                        changed_paths: changed_paths.to_vec(),
                        path_policy: Some(policy.clone()),
                        now_utc: acdd_core::platform::telemetry::now_utc_iso_ms(),
                        ..ValidatedObservations::default()
                    },
                    req,
                )?;
                return Err(AcddError::new(
                    ErrorCode::TaskCandidateMismatch,
                    format!(
                        "immutable gate '{}' working tree '{}' drifted from claim_tree '{}'",
                        node.node_id, current_tree, claim_tree
                    ),
                ));
            }
        }
    }

    let needs_trace = matches!(
        machine_gate.proof,
        MachineProofKind::Command | MachineProofKind::Call
    ) || !machine_gate.checks.is_empty()
        || machine_gate.command.is_some()
        || machine_gate.call.is_some();

    if !needs_trace {
        return Ok(None);
    }

    let _gate_def =
        crate::usecases::queries::find_profile_gate_def_for_node(snapshot, resolved_profile, node)
            .ok_or_else(|| {
                AcddError::new(
                    ErrorCode::WorkflowSchemaInvalid,
                    format!("no gate definition found for '{cursor}'"),
                )
            })?;

    let existing_fresh =
        select_fresh_candidate_trace(snapshot, node, TraceStatus::Passed, current_tree);

    if let (Some(ref tr), Some((hint_tree, hint_digest))) = (existing_fresh, verified_hint) {
        if hint_tree == current_tree && tr.execution_digest == *hint_digest {
            return Ok(Some(hint_digest.clone()));
        }
    }

    Err(AcddError::new(
        ErrorCode::TaskProofUnobserved,
        format!(
            "no fresh passing verify trace for '{}'; run verify before submit",
            node.node_id
        ),
    ))
}
