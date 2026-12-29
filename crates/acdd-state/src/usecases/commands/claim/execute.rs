//! Claim admission execution and transition commit inside the target worktree.

use super::snapshot::{assemble_claim_response, publish_prepared_claim_snapshot};
use super::worktree::{ensure_claimed_spec_matches_run, ClaimRepo};
use crate::context::SnapshotContextInput;
use crate::git_ops::snapshot::current_scope_tree;
use crate::machine::{ClaimDecision, ClaimInput};
use crate::store::traits::{exec_tx_with, StateBackend};
use crate::types::{
    ClaimInsertInput, GateNodeRecord, NodeStatus, NodeStatusPatch, NodeVersionExpectation,
    RunGraphSnapshot, StoragePreconditions, TransitionPlan, ValidatedObservations,
};
use crate::usecases::config::StateEngineConfig;
use crate::usecases::lifecycle::LoadedRunGraph;
use acdd_core::contracts::ids::{NodeCursor, TreeOid, WorkerId};
use acdd_core::errors::AcddError;
use acdd_core::platform::telemetry::SpanId;
use acdd_core::ports::CompositeDomainProvider;
use std::path::PathBuf;

pub(super) struct ClaimExecCtx<'a> {
    pub(super) config: &'a StateEngineConfig,
    pub(super) backend: &'a dyn StateBackend,
    pub(super) provider: &'a CompositeDomainProvider,
    pub(super) repo: ClaimRepo<'a>,
    pub(super) loaded: &'a LoadedRunGraph,
    pub(super) node: &'a GateNodeRecord,
    pub(super) gate_def: &'a crate::workflow::GateDef,
    pub(super) sched_obs: &'a ValidatedObservations,
}

pub(super) struct ClaimExecutionInput {
    pub(super) cursor: NodeCursor,
    pub(super) worker_id: WorkerId,
    pub(super) detail: acdd_core::response::Detail,
    pub(super) force: bool,
    pub(super) steal_remote: bool,
    pub(super) session_fp: Option<String>,
    pub(super) span_id: SpanId,
    pub(super) previous_local_pid_alive: Option<bool>,
    pub(super) target_worktree: PathBuf,
    pub(super) target_branch: Option<String>,
}

pub(super) fn execute_claim_in_worktree(
    ctx: ClaimExecCtx<'_>,
    input: ClaimExecutionInput,
) -> Result<
    (
        crate::context::ClaimResp,
        Option<Vec<crate::types::TransitionEvent>>,
    ),
    AcddError,
> {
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

    let (decision, committed_events) = crate::machine::claim::admit_claim_with_events(
        &loaded.snapshot,
        &loaded.machine_profile,
        sched_obs,
        &claim_input,
    )?;

    match decision {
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
            let resp = publish_prepared_claim_snapshot(
                repo.primary,
                backend,
                &loaded.snapshot.run.run_id,
                node.node_id.as_str(),
                existing.claim_revision,
                &worker_id,
                prepared,
            )?;
            Ok((resp, None))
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
            let resp = publish_prepared_claim_snapshot(
                repo.primary,
                backend,
                &loaded.snapshot.run.run_id,
                node.node_id.as_str(),
                claim.claim_revision,
                &claim.worker_id,
                prepared,
            )?;
            Ok((resp, committed_events))
        }
    }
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
        let mut parent_plan = TransitionPlan::new(StoragePreconditions {
            expected_run_generation: snapshot.run.generation + 1,
            expected_node_versions: parent_versions,
            expected_claim_revision: None,
            expected_contract_revision: None,
            expected_worker_id: None,
            required_predecessor_trees: Vec::new(),
        });
        parent_plan.bump_run_generation = false;
        parent_plan.node_patches = parent_patches;
        tx.apply_transition_plan(&snapshot.run.run_id, &parent_plan)
    })
}
