//! Pure gate submission (`pass` vs `reject`), `independent_from` checks, trace freshness,
//! `immutable` / `need:` drift detection, `receipt: true` container closure, and DAG advancement.

use crate::machine::gate::membrane::{detect_scope_violations, Membrane};
use crate::machine::gate::resonator::Resonator;
use crate::machine::graph::{
    active_claim_for_node, build_preconditions, container_scope, find_node, find_shard_root,
    is_post_task_root_node, resolve_gate_def_in_snapshot,
};
use crate::machine::inputs::{
    MachineGateDef, MachineProfileInput, SubmitEvaluation, SubmitInput, SwarmSubmitEvaluation,
};
use crate::machine::schedule::{
    all_non_cancelled_tasks_completed, check_post_task_integration_barrier,
};
use crate::machine::swarm::SwarmEvalContext;
use crate::types::{
    ArtifactKind, BlackboardStatus, BlackboardStatusPatch, BlackboardTopic, ClaimOutcome,
    ClaimOutcomePatch, GateNodeRecord, NodeStatus, NodeStatusPatch, PatchField, RunGraphSnapshot,
    SubmitAction, TransitionPlan, ValidatedObservations,
};
use acdd_core::contracts::ids::{CommitOid, GateId, NodeCursor, RunId, TreeOid, WorkerId};
use acdd_core::errors::{AcddError, ErrorCode};
use serde::Serialize;
use std::collections::BTreeSet;

mod eval_ctx;
pub(in crate::machine) mod exhaustion;
pub(in crate::machine) mod need;
pub(crate) mod parallel;
mod proofs;
mod reject;
mod swarm_transitions;
use eval_ctx::{Attempt, EvalCtx, TransitionSink};
#[cfg(feature = "store-sqlite")]
pub(crate) use need::resolve_need_targets;
use need::{check_need_predecessors, NeedPredecessorCheck};
use parallel::{
    activate_pass_chain, close_shard_root, make_gate_artifact, propagate_container_completion,
    PassChainOutcome, PropagationOutcome,
};
pub(crate) use parallel::{
    is_branch_in_progress, parse_findings_artifact, resolve_parallel_parent,
    shares_parallel_ancestor, subtree_activation_limit,
};
use proofs::collect_pass_proof_artifacts;
use reject::evaluate_reject;
use swarm_transitions::apply_post_submit_swarm_transitions;

/// Single-evaluation submission plan awaiting optional Git commit OID stamping.
#[derive(Debug, Clone)]
pub struct PreparedSubmit {
    /// Transition plan produced by `evaluate_submit_with_swarm`.
    pub plan: TransitionPlan,
    /// Candidate tree hash observed when the plan was prepared.
    pub expected_tree: Option<TreeOid>,
    /// Additional swarm graph nodes/edges produced alongside the transition.
    pub(crate) swarm_eval: SwarmSubmitEvaluation,
}

impl PreparedSubmit {
    /// Stamp `commit_oid` into emitted artifacts and receipt payloads without re-evaluating submit logic.
    pub fn finalize_with_commit_oid(
        mut self,
        commit_oid: Option<&CommitOid>,
    ) -> Result<(TransitionPlan, SwarmSubmitEvaluation), AcddError> {
        if let Some(oid) = commit_oid {
            for art in &mut self.plan.new_artifacts {
                if art.snapshot_commit.is_none() {
                    art.snapshot_commit = Some(oid.clone());
                }
            }
            let oid_str = oid.as_str().to_owned();
            self.plan.map_receipt_payloads(|payload| {
                let mut val: serde_json::Value = serde_json::from_str(payload).map_err(|err| {
                    AcddError::new(
                        ErrorCode::WorkflowSchemaInvalid,
                        format!("failed decoding receipt artifact payload: {err}"),
                    )
                })?;
                if let Some(obj) = val.as_object_mut() {
                    obj.insert(
                        "committed_oid".to_owned(),
                        serde_json::Value::String(oid_str.clone()),
                    );
                }
                serde_json::to_string(&val).map_err(|err| {
                    AcddError::new(
                        ErrorCode::WorkflowSchemaInvalid,
                        format!("failed encoding receipt artifact payload: {err}"),
                    )
                })
            })?;
        }
        self.swarm_eval.evaluation = SubmitEvaluation::Apply(self.plan.clone());
        Ok((self.plan, self.swarm_eval))
    }
}

/// Result of Phase 1 (`prepare_submit`): either a ready [`PreparedSubmit`] or a stale rejection.
pub(crate) enum PrepareSubmitOutcome {
    Prepared(Box<PreparedSubmit>),
    Stale(Box<SubmitEvaluation>),
}

/// Phase 1 of two-phase submission: evaluate `Membrane`, `Resonator`, `Prism`, and swarm
/// transitions ONCE into an immutable [`PreparedSubmit`].
pub(crate) fn prepare_submit(
    snapshot: &RunGraphSnapshot,
    profile: &MachineProfileInput,
    obs: &ValidatedObservations,
    input: &SubmitInput,
    swarm_ctx: &SwarmEvalContext<'_>,
) -> Result<PrepareSubmitOutcome, AcddError> {
    let expected_tree = obs.current_tree.clone();
    let swarm_eval = evaluate_submit_with_swarm(snapshot, profile, obs, input, swarm_ctx)?;
    match swarm_eval.evaluation {
        SubmitEvaluation::Apply(plan) => {
            Ok(PrepareSubmitOutcome::Prepared(Box::new(PreparedSubmit {
                plan,
                expected_tree,
                swarm_eval: SwarmSubmitEvaluation {
                    evaluation: SubmitEvaluation::Apply(TransitionPlan::new(build_preconditions(
                        snapshot,
                        &[],
                        None,
                    ))),
                    ..swarm_eval
                },
            })))
        }
        stale @ SubmitEvaluation::MarkStaleAndReject { .. } => {
            Ok(PrepareSubmitOutcome::Stale(Box::new(stale)))
        }
    }
}

#[derive(Serialize)]
struct RootReceiptInvariants<'a> {
    applicable: &'a [String],
    verified: &'a [String],
}

#[derive(Serialize)]
struct RootReceiptRollup<'a> {
    verified_invariants: RootReceiptInvariants<'a>,
    review_summary: &'a Option<String>,
}

pub(crate) fn serialize_display<T: std::fmt::Display, S: serde::Serializer>(
    value: &T,
    serializer: S,
) -> Result<S::Ok, S::Error> {
    serializer.serialize_str(&value.to_string())
}

#[derive(Serialize)]
struct RootReceiptPayload<'a> {
    run_id: &'a RunId,
    #[serde(serialize_with = "serialize_display")]
    node_cursor: &'a NodeCursor,
    gate_id: &'a GateId,
    worker_id: &'a WorkerId,
    claim_revision: u32,
    contract_revision: u32,
    candidate_tree: &'a str,
    committed_oid: Option<&'a CommitOid>,
    accepted_at: &'a str,
    rollup: RootReceiptRollup<'a>,
}

/// Evaluate a `submit` (`pass` or `reject`) purely against `snapshot`, `profile`, and `obs`.
pub fn evaluate_submit(
    snapshot: &RunGraphSnapshot,
    profile: &MachineProfileInput,
    obs: &ValidatedObservations,
    input: &SubmitInput,
) -> Result<SubmitEvaluation, AcddError> {
    let ctx = EvalCtx {
        snapshot,
        profile,
        obs,
        swarm_ctx: None,
    };
    evaluate_submit_with_ctx(ctx, input)
}

fn evaluate_submit_with_ctx(
    ctx: EvalCtx<'_>,
    input: &SubmitInput,
) -> Result<SubmitEvaluation, AcddError> {
    let EvalCtx {
        snapshot, profile, ..
    } = ctx;
    let node = crate::machine::require_claimed_in_progress(
        snapshot,
        &input.node_cursor,
        "submit",
        input.claim_revision,
        Some(&input.worker_id),
    )?;
    let node_id = node.node_id.as_str();

    let active_claim = active_claim_for_node(snapshot, node_id).ok_or_else(|| {
        AcddError::new(
            ErrorCode::BackendConflict,
            format!("node '{node_id}' has no active gate_claims record"),
        )
    })?;

    let gate = resolve_gate_def_in_snapshot(snapshot, profile, node)?;

    // Enforce `independent_from` worker inequality on both pass and reject.
    Membrane::enforce_independent_from(snapshot, node, gate, &input.worker_id)?;

    let attempt = Attempt {
        node,
        gate,
        claim_revision: active_claim.claim_revision,
    };
    match input.action {
        SubmitAction::Reject => evaluate_reject(ctx, attempt, input),
        SubmitAction::Pass => evaluate_pass(ctx, attempt, input),
    }
}

/// Evaluate `submit` (`pass` or `reject`) and atomically materialize newly activated
/// `swarm:` containers, evaluate `when:`, and evaluate `swarm.supervisor`.
pub(crate) fn evaluate_submit_with_swarm(
    snapshot: &RunGraphSnapshot,
    profile: &MachineProfileInput,
    obs: &ValidatedObservations,
    input: &SubmitInput,
    swarm_ctx: &SwarmEvalContext<'_>,
) -> Result<SwarmSubmitEvaluation, AcddError> {
    let ctx = EvalCtx {
        snapshot,
        profile,
        obs,
        swarm_ctx: Some(swarm_ctx),
    };
    let evaluation = evaluate_submit_with_ctx(ctx, input)?;
    match evaluation {
        SubmitEvaluation::MarkStaleAndReject { .. } => Ok(SwarmSubmitEvaluation {
            evaluation,
            added_nodes: Vec::new(),
            added_dependencies: Vec::new(),
            shard_inputs: Vec::new(),
            seq_order_updates: Vec::new(),
            supervisor_interventions: Vec::new(),
        }),
        SubmitEvaluation::Apply(mut plan) => {
            let node = find_node(snapshot, &input.node_cursor.to_node_id()?)?;
            let additions =
                apply_post_submit_swarm_transitions(ctx, node, input.action, &mut plan)?;
            Ok(SwarmSubmitEvaluation {
                evaluation: SubmitEvaluation::Apply(plan),
                added_nodes: additions.added_nodes,
                added_dependencies: additions.added_dependencies,
                shard_inputs: additions.shard_inputs,
                seq_order_updates: additions.seq_order_updates,
                supervisor_interventions: additions.supervisor_interventions,
            })
        }
    }
}

fn try_advance_pass_chain<'a>(
    ctx: EvalCtx<'a>,
    attempt: Attempt<'a>,
    closes_container: bool,
    sink: &mut TransitionSink<'_, 'a>,
) -> Result<(bool, Option<&'a GateNodeRecord>), AcddError> {
    let (snapshot, profile) = (ctx.snapshot, ctx.profile);
    let (node, gate) = (attempt.node, attempt.gate);
    let is_leaf_swarm_gate = node.task_ref.is_some() && gate.is_leaf_swarm();
    if is_leaf_swarm_gate || closes_container {
        return Ok((false, None));
    }
    let in_linear_container = match node.parent_id.as_ref().map(|p| p.as_str()) {
        Some(pid) => {
            let p = find_node(snapshot, pid)?;
            crate::machine::tree::linear::is_linear_container(snapshot, profile, p)?
        }
        None => false,
    };
    if gate.pass.is_none() && !in_linear_container {
        return Ok((false, None));
    }
    let (watch_ids, plan) = sink.split();
    match activate_pass_chain(
        snapshot,
        profile,
        node,
        gate.pass.as_deref(),
        watch_ids,
        plan,
    )? {
        PassChainOutcome::Activated => Ok((true, None)),
        PassChainOutcome::Exhausted(terminal) => Ok((false, terminal)),
    }
}

fn evaluate_pass(
    ctx: EvalCtx<'_>,
    attempt: Attempt<'_>,
    input: &SubmitInput,
) -> Result<SubmitEvaluation, AcddError> {
    let EvalCtx {
        snapshot,
        profile,
        obs,
        ..
    } = ctx;
    let Attempt {
        node,
        gate,
        claim_revision,
    } = attempt;
    let current_tree = obs.current_tree.as_ref().ok_or_else(|| {
        AcddError::new(
            ErrorCode::TaskCandidateMismatch,
            format!(
                "submit --action pass on '{}' requires current_tree observation",
                node.node_id
            ),
        )
    })?;

    // 1. Scope barrier check.
    let admitted_scope = container_scope(snapshot, node);
    let violations = detect_scope_violations(
        snapshot,
        profile,
        obs,
        Membrane::policy_for_node(snapshot, node, gate, &admitted_scope),
    );
    if !violations.is_empty() {
        return Err(AcddError::new(
            ErrorCode::OutOfScopeChanges,
            format!(
                "cannot submit '{}': working tree has out-of-scope changes: {}",
                node.node_id,
                violations.join(", ")
            ),
        ));
    }

    // 2. `need:` predecessor accepted_tree check.
    let required_predecessor_trees =
        match check_need_predecessors(snapshot, node, gate, current_tree, obs)? {
            NeedPredecessorCheck::Ok(reqs) => reqs,
            NeedPredecessorCheck::Stale(eval) => return Ok(*eval),
        };

    // 3. `save.immutable: true` check (`current_tree == claim_tree`, modulo `handoff.allowed_scope`).
    let path_policy = crate::machine::verify::effective_path_policy(snapshot, obs);
    Membrane::check_immutable_drift(node, gate, current_tree, &obs.changed_paths, &path_policy)?;

    // 4. Trace freshness + `current_tree` check.
    Resonator::verify_pass_trace(
        snapshot,
        node,
        gate,
        claim_revision,
        current_tree,
        input.expected_execution_digest.as_ref(),
    )?;

    // 5. Proof evidence validation (`review` / `CustomSchema`) + `accepted_snapshot`.
    let new_artifacts =
        collect_pass_proof_artifacts(snapshot, profile, node, gate, current_tree, input, obs)?;

    // 6. Compute node, dependency, blackboard, and run transitions.
    let watch_ids = vec![node.node_id.as_str()];
    let mut transition = TransitionPlan {
        new_artifacts,
        ..TransitionPlan::new(build_preconditions(snapshot, &watch_ids, Some(node)))
    };

    let mut complete_patch =
        NodeStatusPatch::status_only(node.node_id.as_str(), NodeStatus::Completed);
    complete_patch.accepted_tree = PatchField::Set(current_tree.clone());
    complete_patch.accepted_definition_digest = PatchField::Set(gate.definition_digest.clone());
    complete_patch.worker_id = PatchField::Set(input.worker_id.clone());
    complete_patch.active_span_id = PatchField::Clear;
    transition.push_node_patch(complete_patch);
    let mut sink = TransitionSink {
        watch_ids,
        plan: &mut transition,
    };

    let closes_container = profile.gate_closes_container(snapshot, node, gate)?;
    let is_leaf_swarm_gate = node.task_ref.is_some() && gate.is_leaf_swarm();
    let (activated_pass_target, pass_terminal) =
        try_advance_pass_chain(ctx, attempt, closes_container, &mut sink)?;

    if let Some(eval) = settle_parallel_parent(ctx, attempt, &mut sink)? {
        return Ok(eval);
    }

    // Handle receipt closure & unified upward parent_id container/shard/run propagation.
    let start_node = if closes_container {
        match find_shard_root(snapshot, node) {
            Some(sr) => {
                close_shard_root(ctx, node, sr, current_tree, Some(input), &mut sink)?;
                Some(sr)
            }
            None => {
                handle_root_receipt_completion(
                    snapshot,
                    obs,
                    node,
                    gate,
                    current_tree,
                    input,
                    sink.plan,
                )?;
                None
            }
        }
    } else {
        pass_terminal
    };
    let should_propagate = closes_container
        || (!activated_pass_target && (gate.pass.is_none() || !is_leaf_swarm_gate));
    if should_propagate {
        if let PropagationOutcome::Early(eval) = propagate_container_completion(
            ctx,
            start_node.unwrap_or(node),
            attempt,
            current_tree,
            input,
            &mut sink,
        )? {
            return Ok(*eval);
        }
    }

    let watch_ids = sink.watch_ids;
    transition
        .preconditions
        .expect_snapshot_versions(snapshot, &watch_ids);
    transition
        .preconditions
        .require_predecessor_trees(required_predecessor_trees);
    transition.push_claim_patch(ClaimOutcomePatch {
        node_id: node.node_id.clone(),
        claim_revision,
        outcome: ClaimOutcome::Passed,
        ended_at: obs.now_utc.clone(),
    });
    Ok(SubmitEvaluation::Apply(transition))
}

fn settle_parallel_parent<'a>(
    ctx: EvalCtx<'a>,
    attempt: Attempt<'a>,
    sink: &mut TransitionSink<'_, 'a>,
) -> Result<Option<SubmitEvaluation>, AcddError> {
    let trailing = [attempt.node.node_id.as_str()];
    parallel::settle_parallel_node(ctx, attempt, attempt.node, &trailing, sink)
}

fn handle_root_receipt_completion(
    snapshot: &RunGraphSnapshot,
    obs: &ValidatedObservations,
    node: &GateNodeRecord,
    gate: &MachineGateDef,
    current_tree: &TreeOid,
    input: &SubmitInput,
    transition: &mut TransitionPlan,
) -> Result<(), AcddError> {
    if is_post_task_root_node(snapshot, node) {
        if !all_non_cancelled_tasks_completed(snapshot) {
            return Err(AcddError::new(
                ErrorCode::GateVerificationFailed,
                "cannot close root receipt gate before all non-cancelled tasks complete",
            ));
        }
        check_post_task_integration_barrier(snapshot, obs)?;
    }

    let receipt_payload = RootReceiptPayload {
        run_id: &snapshot.run.run_id,
        node_cursor: &input.node_cursor,
        gate_id: &gate.id,
        worker_id: &input.worker_id,
        claim_revision: node.claim_revision,
        contract_revision: node.contract_revision,
        candidate_tree: current_tree.as_str(),
        committed_oid: input.snapshot_commit.as_ref(),
        accepted_at: &obs.now_utc,
        rollup: RootReceiptRollup {
            verified_invariants: RootReceiptInvariants {
                applicable: &input.verified_invariants,
                verified: &input.verified_invariants,
            },
            review_summary: &input.summary,
        },
    };
    transition.push_artifact(make_gate_artifact(
        snapshot,
        node,
        ArtifactKind::Receipt,
        &receipt_payload,
        input,
        obs,
        "root receipt",
    )?);

    if gate.pass.is_none() && node.parent_id.is_none() {
        transition.complete_run(&obs.now_utc);
    }
    Ok(())
}

/// Pure helper to compute blackboard status patches when closing a container at `receipt: true`.
pub fn plan_container_blackboard_cleanup(
    snapshot: &RunGraphSnapshot,
    container_node_id: &str,
    items: &[crate::types::BlackboardRecord],
) -> Vec<BlackboardStatusPatch> {
    let owned_node_ids: BTreeSet<&str> = snapshot
        .nodes
        .iter()
        .filter(|n| {
            n.node_id.as_str() == container_node_id
                || n.parent_id.as_ref().map(|p| p.as_str()) == Some(container_node_id)
        })
        .map(|n| n.node_id.as_str())
        .collect();

    let mut patches = Vec::new();
    for item in items {
        let Some(id) = item.id else {
            continue;
        };
        if !matches!(
            item.status,
            BlackboardStatus::Open | BlackboardStatus::Acknowledged
        ) {
            continue;
        }
        let in_container = item
            .node_id
            .as_ref()
            .is_some_and(|nid| owned_node_ids.contains(nid.as_str()));
        if !in_container {
            continue;
        }
        let new_status = match item.topic {
            BlackboardTopic::Notes | BlackboardTopic::Draft => BlackboardStatus::Resolved,
            BlackboardTopic::Deferred => BlackboardStatus::CarriedOver,
            _ => continue,
        };
        patches.push(BlackboardStatusPatch {
            id,
            status: new_status,
        });
    }
    patches
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::{GateArtifactRecord, StoragePreconditions};
    use acdd_core::contracts::ids::{NodeId, RunId};

    #[test]
    fn prepared_submit_finalize_stamps_commit_oid_without_reevaluating() {
        let tree = TreeOid::new("a".repeat(40)).expect("tree oid");
        let commit = CommitOid::new("b".repeat(40)).expect("commit oid");
        let run_id = RunId::new("r-two-phase").expect("run id");
        let node_id = NodeId::new("root:handoff").expect("node id");

        let mut plan = TransitionPlan::new(StoragePreconditions {
            expected_run_generation: 1,
            expected_node_versions: Vec::new(),
            expected_claim_revision: None,
            expected_contract_revision: None,
            expected_worker_id: None,
            required_predecessor_trees: Vec::new(),
        });
        plan.push_artifact(GateArtifactRecord {
            run_id,
            node_id,
            claim_revision: 1,
            kind: ArtifactKind::Receipt,
            payload_json: serde_json::json!({
                "gate_id": "handoff",
                "committed_oid": null,
            })
            .to_string(),
            snapshot_commit: None,
            created_at: "2026-12-28T00:00:00.000Z".to_owned(),
        });

        let prepared = PreparedSubmit {
            plan,
            expected_tree: Some(tree.clone()),
            swarm_eval: SwarmSubmitEvaluation {
                evaluation: SubmitEvaluation::Apply(TransitionPlan::new(StoragePreconditions {
                    expected_run_generation: 1,
                    expected_node_versions: Vec::new(),
                    expected_claim_revision: None,
                    expected_contract_revision: None,
                    expected_worker_id: None,
                    required_predecessor_trees: Vec::new(),
                })),
                added_nodes: Vec::new(),
                added_dependencies: Vec::new(),
                seq_order_updates: Vec::new(),
                shard_inputs: Vec::new(),
                supervisor_interventions: Vec::new(),
            },
        };
        assert_eq!(prepared.expected_tree.as_ref(), Some(&tree));

        let (final_plan, _swarm_eval) = prepared
            .finalize_with_commit_oid(Some(&commit))
            .expect("finalize with commit oid");
        let art = &final_plan.new_artifacts[0];
        assert_eq!(art.snapshot_commit.as_ref(), Some(&commit));
        let decoded: serde_json::Value =
            serde_json::from_str(&art.payload_json).expect("decode receipt json");
        assert_eq!(
            decoded.get("committed_oid").and_then(|v| v.as_str()),
            Some(commit.as_str())
        );
    }
}
