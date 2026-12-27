//! Submit preflight, trace freshness verification, and `need:` drift stale-marking.

use crate::git_ops::commit::find_claim_commit_in_range;
use crate::git_ops::snapshot::{current_scope_tree, diff_scope_changed_paths};

pub(crate) fn save_none_verify_paths(
    provider: &acdd_core::ports::CompositeDomainProvider,
    snapshot: &crate::types::RunGraphSnapshot,
    node: &crate::types::GateNodeRecord,
    gate: &crate::machine::MachineGateDef,
    admitted_scope: &[String],
    target_worktree: &std::path::Path,
    policy: &acdd_core::path_policy::WorkspacePathPolicy,
) -> Result<(Vec<String>, Vec<String>), AcddError> {
    let has_call = gate.call.is_some();
    let observes_paths = gate_observes_changed_paths(provider, gate);
    let check_scope = node.kind == crate::types::NodeKind::Gate
        && node.task_ref.is_some()
        && !admitted_scope.is_empty()
        && gate.independent_from.is_empty()
        && gate.need.is_empty()
        && crate::machine::scope::effective_scope_mode(snapshot, node)
            == crate::machine::scope::ScopeMode::Lazy;
    let changed = if has_call || observes_paths || check_scope {
        save_none_changed_paths(target_worktree, node, policy)?
    } else {
        Vec::new()
    };
    let pre = if has_call || check_scope {
        changed.clone()
    } else {
        Vec::new()
    };
    let lint = if observes_paths { changed } else { Vec::new() };
    Ok((pre, lint))
}

/// Whether any gate check declares changed-path observation (unresolved checks do not).
fn gate_observes_changed_paths(
    provider: &acdd_core::ports::CompositeDomainProvider,
    gate: &crate::machine::MachineGateDef,
) -> bool {
    gate.checks
        .iter()
        .any(|c| provider.check_observes_changed_paths(&c.qualified_name))
}

pub(crate) fn save_none_changed_paths(
    target_worktree: &std::path::Path,
    node: &crate::types::GateNodeRecord,
    policy: &acdd_core::path_policy::WorkspacePathPolicy,
) -> Result<Vec<String>, AcddError> {
    let base = match node.baseline_commit.clone() {
        Some(b) => Some(b),
        None if crate::usecases::lifecycle::resolve_repo_layout_optional(target_worktree)?
            .is_some() =>
        {
            crate::git_ops::commit::current_head_commit_opt(target_worktree)?
        }
        None => None,
    };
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
use crate::machine::verify::{detect_scope_violations, ScopeBarrierPolicy};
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
    compute_archive_relpath, parse_cursor_for_snapshot, primary_workspace_root,
    resolve_bound_node_worktree, LoadedRunGraph,
};
use crate::usecases::verify::{find_machine_gate, resolve_commands, split_qualified_check};
use crate::workflow::ResolvedWorkflow;
use acdd_core::config::CLAIM_TRAILER_KEY;
use acdd_core::contracts::ids::{GateId, NodeCursor, TreeOid};
use acdd_core::errors::{AcddError, ErrorCode};
use acdd_core::fs::confined_io::checked_child;
use acdd_core::path_policy::WorkspacePathPolicy;
use acdd_core::ports::{CompositeDomainProvider, DomainCheckReq, FreshnessObservation};
use serde_json::json;
use std::path::{Path, PathBuf};

/// One pass submission resolved against its loaded run graph, claimed node, and bound worktree.
pub(super) struct SubmitPreflight<'a> {
    pub(super) config: &'a StateEngineConfig,
    pub(super) backend: &'a dyn StateBackend,
    pub(super) primary: PathBuf,
    pub(super) target_worktree: PathBuf,
    pub(super) snapshot: &'a RunGraphSnapshot,
    pub(super) resolved_profile: &'a ResolvedWorkflow,
    pub(super) machine_profile: &'a MachineProfileInput,
    pub(super) node: &'a GateNodeRecord,
    pub(super) machine_gate: &'a MachineGateDef,
    pub(super) cursor: NodeCursor,
    pub(super) admitted_scope: Vec<String>,
    pub(super) policy: WorkspacePathPolicy,
    /// Observed candidate tree; the zero tree until observed or when Git observation is skipped.
    pub(super) current_tree: TreeOid,
    pub(super) trace_eligible: bool,
    pub(super) existing_fresh: Option<GateTraceRecord>,
}

impl<'a> SubmitPreflight<'a> {
    /// Resolve `node`'s machine gate, bound worktree, admitted scope, and path policy.
    pub(super) fn resolve(
        config: &'a StateEngineConfig,
        backend: &'a dyn StateBackend,
        loaded: &'a LoadedRunGraph,
        (cursor, node): (NodeCursor, &'a GateNodeRecord),
        worktree: Option<&Path>,
    ) -> Result<Self, AcddError> {
        let snapshot = &loaded.snapshot;
        let machine_gate = find_machine_gate(snapshot, &loaded.machine_profile, node)?;
        let target_worktree = resolve_bound_node_worktree(config, snapshot, node, worktree)?;
        Ok(Self {
            config,
            backend,
            primary: primary_workspace_root(config),
            policy: loaded.path_policy(config, backend, Some(&target_worktree))?,
            target_worktree,
            snapshot,
            resolved_profile: &loaded.profile,
            machine_profile: &loaded.machine_profile,
            node,
            machine_gate,
            cursor,
            admitted_scope: container_scope(snapshot, node),
            current_tree: TreeOid::new("0".repeat(40))?,
            trace_eligible: false,
            existing_fresh: None,
        })
    }
}

fn has_committed_archive_recovery(pf: &SubmitPreflight<'_>) -> Result<bool, AcddError> {
    let SubmitPreflight {
        config,
        snapshot,
        node,
        machine_gate,
        ref target_worktree,
        ..
    } = *pf;
    if !machine_gate.save.archive()
        || snapshot.run.is_ephemeral
        || machine_gate.save.post_action() != SaveAction::Commit
    {
        return Ok(false);
    }
    let Some(ref spec_rel) = snapshot.run.spec_path else {
        return Ok(false);
    };
    let archive_rel =
        compute_archive_relpath(config, snapshot.run.collection.as_deref(), spec_rel)?;
    if !checked_child(target_worktree, Path::new(&archive_rel)).is_ok_and(|p| p.is_file()) {
        return Ok(false);
    }
    let trailer_needle = format!(
        "{CLAIM_TRAILER_KEY}: {}/{}/{}",
        snapshot.run.run_id, node.node_id, node.claim_revision
    );
    Ok(find_claim_commit_in_range(
        target_worktree,
        snapshot.run.target_base_commit.as_ref(),
        &trailer_needle,
    )?
    .is_some())
}

pub(super) fn inspect_submit_preflight<'a>(
    config: &'a StateEngineConfig,
    backend: &'a dyn StateBackend,
    req: &SubmitReq,
    loaded: &'a LoadedRunGraph,
    lock_free: bool,
) -> Result<Option<SubmitPreflight<'a>>, AcddError> {
    let cursor = parse_cursor_for_snapshot(&loaded.snapshot, &req.node)?;
    let node_id = cursor.to_node_id()?;
    let Some(node) = loaded
        .snapshot
        .nodes
        .iter()
        .find(|n| n.node_id.as_str() == node_id)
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
    let mut pf = SubmitPreflight::resolve(
        config,
        backend,
        loaded,
        (cursor, node),
        req.worktree.as_deref(),
    )?;
    if has_committed_archive_recovery(&pf)? {
        return Ok(None);
    }

    let SubmitPreflight {
        snapshot,
        machine_gate,
        ..
    } = pf;
    let needs_trace = matches!(
        machine_gate.proof,
        MachineProofKind::Command | MachineProofKind::Call
    ) || !machine_gate.checks.is_empty()
        || machine_gate.command.is_some()
        || machine_gate.call.is_some();
    if !lock_free {
        pf.current_tree = current_scope_tree(&pf.target_worktree, None, &pf.policy)?;
    }
    if machine_gate.save.immutable() && node.claim_tree.as_ref() != Some(&pf.current_tree) {
        return Ok(None);
    }

    let is_unscoped_root =
        node.task_ref.is_none() && node.kind == NodeKind::Gate && pf.admitted_scope.is_empty();
    let changed_paths = if lock_free {
        Vec::new()
    } else {
        diff_scope_changed_paths(
            &pf.target_worktree,
            node.isolation,
            node.baseline_commit.as_ref(),
            node.claim_tree.as_ref(),
            &pf.policy,
        )?
    };
    let pre_obs = ValidatedObservations {
        current_tree: Some(pf.current_tree.clone()),
        changed_paths,
        path_policy: Some(pf.policy.clone()),
        now_utc: acdd_core::platform::telemetry::now_utc_iso_ms(),
        ..ValidatedObservations::default()
    };
    let scope_mode = crate::machine::scope::effective_scope_mode(snapshot, node);
    let static_task_scope: &[String] = crate::machine::graph::find_shard_root(snapshot, node)
        .map_or(&[], |sr| sr.scope.as_slice());
    if !detect_scope_violations(
        snapshot,
        &loaded.machine_profile,
        &pre_obs,
        ScopeBarrierPolicy {
            admitted_scope: &pf.admitted_scope,
            is_unscoped_root_gate: is_unscoped_root,
            scope_mode,
            gate_allow_protected: &pf.machine_gate.allow_protected_paths,
            static_task_scope,
        },
    )
    .is_empty()
    {
        return Ok(None);
    }

    pf.trace_eligible = needs_trace;
    pf.existing_fresh = if needs_trace {
        select_fresh_candidate_trace(snapshot, node, TraceStatus::Passed, &pf.current_tree)
    } else {
        None
    };
    Ok(Some(pf))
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

pub(super) fn build_check_req(
    preflight: &SubmitPreflight<'_>,
    gate_id: GateId,
    changed_paths: Vec<String>,
    test_target: Option<String>,
) -> DomainCheckReq {
    DomainCheckReq {
        run_id: preflight.snapshot.run.run_id.clone(),
        node_cursor: preflight.cursor.clone(),
        gate_id,
        workspace_root: preflight.primary.to_path_buf(),
        worktree: preflight.target_worktree.to_path_buf(),
        admitted_scope: preflight.admitted_scope.to_vec(),
        changed_paths,
        test_target,
        path_policy: preflight.policy.clone(),
        baseline_ref: crate::context::baseline_ref_for_node(preflight.snapshot, preflight.node),
        node_tags: preflight.node.tags.clone(),
        deferred_public_seams: crate::context::slices::extract_deferred_public_seams(
            preflight.snapshot,
            preflight.node,
        ),
        candidate_tree: Some(preflight.current_tree.clone()),
        gate_trees: crate::usecases::verify::checks::collect_sibling_gate_trees(
            preflight.snapshot,
            preflight.node,
        ),
    }
}

pub(super) fn observe_existing_trace_freshness(
    provider: &CompositeDomainProvider,
    preflight: &SubmitPreflight,
    req: &SubmitReq,
    tr: &GateTraceRecord,
) -> Result<Option<String>, AcddError> {
    let SubmitPreflight {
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
        // Mirror verify: observing checks re-read the same save-none changed paths.
        if gate_observes_changed_paths(provider, machine_gate) {
            save_none_changed_paths(target_worktree, node, policy)?
        } else {
            Vec::new()
        }
    } else {
        diff_scope_changed_paths(
            target_worktree,
            node.isolation,
            node.baseline_commit.as_ref(),
            node.claim_tree.as_ref(),
            policy,
        )?
    };
    let check_req = build_check_req(
        preflight,
        GateId::new(&gate_def.id)?,
        live_changed_paths,
        effective_test_target.map(ToOwned::to_owned),
    );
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
    let index_generation =
        crate::usecases::verify::checks::combine_check_observations(&live_index_gens);
    let live_files_digest =
        crate::usecases::verify::checks::combine_check_observations(&live_salts);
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
        node.gate_id.as_str(),
        false,
        node.task_ref.is_some(),
    );
    let probe_input = SubmitInput {
        node_cursor: NodeCursor::from_node_id(node.node_id.as_str())?,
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

pub(super) fn ensure_fresh_trace(
    pf: &SubmitPreflight<'_>,
    req: &SubmitReq,
    changed_paths: &[String],
    verified_hint: Option<&(TreeOid, String)>,
) -> Result<Option<String>, AcddError> {
    let SubmitPreflight {
        backend,
        snapshot,
        resolved_profile,
        machine_profile,
        node,
        machine_gate,
        ref cursor,
        ref policy,
        ref current_tree,
        ..
    } = *pf;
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
