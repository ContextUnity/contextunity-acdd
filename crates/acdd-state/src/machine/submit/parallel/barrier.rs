//! Consolidated parallel barrier failure and declarative `fail:` routing.

use super::findings::{
    build_findings_artifact, node_has_barrier_pending, parse_findings_artifact, FindingsMeta,
    StoredFindingsArtifact,
};
use super::helpers::subtree_activation_limit;
use crate::machine::graph::{
    active_claim_for_node, build_preconditions, resolve_gate_def_in_snapshot,
};
use crate::machine::inputs::{
    MachineFailRouting, MachineGateDef, MachineProfileInput, SubmitEvaluation,
};
use crate::machine::submit::eval_ctx::{Attempt, EvalCtx, TransitionSink};
use crate::machine::swarm::SwarmEvalContext;
use crate::machine::tree::gate_def::resolve_relative_gate_target;
use crate::machine::tree::linear::pick_next_non_recovery;
use crate::machine::tree::patch::{is_precompleted_skip, reset_subtree};
use crate::types::{
    ArtifactKind, ClaimOutcome, ClaimOutcomePatch, GateNodeRecord, NodeKind, NodeStatus,
    NodeStatusPatch, RejectionFindings, RejectionKind, RunGraphSnapshot, TransitionPlan,
};
use acdd_core::errors::{AcddError, ErrorCode};
use std::collections::BTreeSet;

fn reset_barrier_subtree<'a>(
    snapshot: &'a RunGraphSnapshot,
    profile: &MachineProfileInput,
    node: &'a GateNodeRecord,
    status: NodeStatus,
    (current_attempt, reset_counters): ((&str, u32), bool),
    watch_ids: &mut Vec<&'a str>,
    plan: &mut TransitionPlan,
) -> Result<(), AcddError> {
    if is_precompleted_skip(snapshot, &plan.node_patches, node) {
        return Ok(());
    }
    let mut patch = crate::machine::clear_claim_patch(node.node_id.as_str(), status, true);
    if node_has_barrier_pending(snapshot, node) {
        patch.claim_revision = Some(node.claim_revision + 1);
    }
    if node.node_id.as_str() == current_attempt.0 {
        patch.attempt = Some(current_attempt.1);
    }
    if reset_counters {
        patch.attempt = Some(0);
        patch.cycle_count = Some(0);
    }
    crate::machine::tree::patch::upsert_patch(watch_ids, plan, node.node_id.as_str(), patch, None);

    if node.kind != NodeKind::Container {
        return Ok(());
    }

    let limit = if status == NodeStatus::Ready {
        subtree_activation_limit(snapshot, profile, node)?
    } else {
        0
    };
    let mut grandchildren: Vec<&GateNodeRecord> = snapshot
        .nodes
        .iter()
        .filter(|n| n.parent_id.as_ref().map(|p| p.as_str()) == Some(node.node_id.as_str()))
        .collect();
    grandchildren.sort_by_key(|n| n.seq_order);
    let mut active = 0usize;
    for grandchild in grandchildren {
        if is_precompleted_skip(snapshot, &plan.node_patches, grandchild) {
            continue;
        }
        let grand_status = if active < limit {
            active += 1;
            NodeStatus::Ready
        } else {
            NodeStatus::Pending
        };
        reset_barrier_subtree(
            snapshot,
            profile,
            grandchild,
            grand_status,
            (current_attempt, reset_counters),
            watch_ids,
            plan,
        )?;
    }
    Ok(())
}

fn cancel_node_active_claim(
    snapshot: &RunGraphSnapshot,
    node: &GateNodeRecord,
    now_utc: &str,
    plan: &mut TransitionPlan,
) {
    if let Some(active) = active_claim_for_node(snapshot, node.node_id.as_str()) {
        plan.push_claim_patch(ClaimOutcomePatch {
            node_id: node.node_id.clone(),
            claim_revision: active.claim_revision,
            outcome: ClaimOutcome::Cancelled,
            ended_at: now_utc.to_owned(),
        });
    }
}

fn settle_escalated_subtree<'a>(
    snapshot: &'a RunGraphSnapshot,
    node: &'a GateNodeRecord,
    settled_status: NodeStatus,
    completed_ids: &[&str],
    now_utc: &str,
    watch_ids: &mut Vec<&'a str>,
    plan: &mut TransitionPlan,
) {
    if completed_ids.contains(&node.node_id.as_str()) {
        return;
    }
    if !matches!(
        node.status,
        NodeStatus::Completed | NodeStatus::Cancelled | NodeStatus::Escalated
    ) {
        watch_ids.push(node.node_id.as_str());
        plan.push_node_patch(crate::machine::clear_claim_patch(
            node.node_id.as_str(),
            settled_status,
            false,
        ));
        cancel_node_active_claim(snapshot, node, now_utc, plan);
    }
    if node.kind == NodeKind::Container {
        for child in &snapshot.nodes {
            if child.parent_id.as_ref().map(|p| p.as_str()) == Some(node.node_id.as_str()) {
                settle_escalated_subtree(
                    snapshot,
                    child,
                    NodeStatus::Cancelled,
                    completed_ids,
                    now_utc,
                    watch_ids,
                    plan,
                );
            }
        }
    }
}

/// How a failed parallel barrier re-admits its children and parent.
enum ResetMode<'a> {
    /// Re-enter exactly `target` inside the barrier; the parent stays ready.
    Target(&'a str),
    /// The `fail:` route exits the barrier; the parent returns to pending with its claim cleared.
    Exit,
    /// Re-admit up to `limit` children; the parent stays ready.
    Window(usize),
}

fn compute_child_reset_status(
    child_id: &str,
    ready_target_id: Option<&str>,
    max_ready: Option<usize>,
    active: &mut usize,
) -> NodeStatus {
    if let Some(tid) = ready_target_id {
        return if child_id == tid {
            NodeStatus::Ready
        } else {
            NodeStatus::Pending
        };
    }
    if max_ready.is_some_and(|limit| *active < limit) {
        *active += 1;
        return NodeStatus::Ready;
    }
    NodeStatus::Pending
}

fn reset_parallel_children_and_parent<'a>(
    ctx: EvalCtx<'a>,
    parent_node: &'a GateNodeRecord,
    children: &[&'a GateNodeRecord],
    current_attempt: (&str, u32),
    new_parent_cycle: u32,
    (mode, reset_child_counters): (ResetMode<'_>, bool),
    sink: &mut TransitionSink<'_, 'a>,
) -> Result<(), AcddError> {
    let (watch_ids, plan) = sink.split();
    let (parent_status, clear_parent_claim, ready_target_id, max_ready) = match mode {
        ResetMode::Target(id) => (NodeStatus::Ready, false, Some(id), None),
        ResetMode::Exit => (NodeStatus::Pending, true, None, None),
        ResetMode::Window(limit) => (NodeStatus::Ready, false, None, Some(limit)),
    };
    let mut active = 0usize;
    for child in children {
        if is_precompleted_skip(ctx.snapshot, &plan.node_patches, child) {
            continue;
        }
        let status = compute_child_reset_status(
            child.node_id.as_str(),
            ready_target_id,
            max_ready,
            &mut active,
        );
        reset_barrier_subtree(
            ctx.snapshot,
            ctx.profile,
            child,
            status,
            (current_attempt, reset_child_counters),
            watch_ids,
            plan,
        )?;
    }
    let mut parent_patch = if clear_parent_claim {
        crate::machine::clear_claim_patch(parent_node.node_id.as_str(), parent_status, true)
    } else {
        NodeStatusPatch::status_only(parent_node.node_id.as_str(), parent_status)
    };
    parent_patch.cycle_count = Some(new_parent_cycle);
    plan.push_node_patch(parent_patch);
    Ok(())
}

type BarrierBranch<'a> = (
    &'a GateNodeRecord,
    Option<&'a MachineGateDef>,
    StoredFindingsArtifact,
);

fn collect_barrier_failure_branches<'a>(
    snapshot: &'a RunGraphSnapshot,
    profile: &'a MachineProfileInput,
    parent_node: &GateNodeRecord,
    current: Attempt<'a>,
    current_rejection: Option<&RejectionFindings>,
) -> Result<Vec<BarrierBranch<'a>>, AcddError> {
    let mut branches = Vec::new();
    for n in snapshot.nodes.iter().filter(|n| {
        n.parent_id.as_ref().map(|p| p.as_str()) == Some(parent_node.node_id.as_str())
            && n.node_id != current.node.node_id
            && node_has_barrier_pending(snapshot, n)
    }) {
        let Some(parsed) = snapshot
            .artifacts
            .iter()
            .filter(|a| {
                a.node_id == n.node_id
                    && a.claim_revision == n.claim_revision
                    && a.kind == ArtifactKind::Findings
            })
            .max_by_key(|a| a.created_at.as_str())
            .and_then(|a| parse_findings_artifact(&a.payload_json))
        else {
            continue;
        };
        let gate_def = if n.is_shard_root() {
            None
        } else {
            Some(resolve_gate_def_in_snapshot(snapshot, profile, n)?)
        };
        branches.push((n, gate_def, parsed));
    }
    if let Some(rej) = current_rejection {
        branches.push((
            current.node,
            Some(current.gate),
            StoredFindingsArtifact {
                findings: rej.clone(),
                reset_worker_context: false,
                reset_gate_id: None,
                barrier_pending: false,
            },
        ));
    }
    branches.sort_by_key(|(n, _, _)| n.seq_order);
    Ok(branches)
}

fn choose_barrier_fail_route<'a>(
    ctx: EvalCtx<'a>,
    parent_node: &'a GateNodeRecord,
    parent_gate: &'a MachineGateDef,
    branches: &[BarrierBranch<'a>],
) -> Result<(RejectionKind, Option<ResolvedFailRoute<'a>>), AcddError> {
    let mut consolidated_kind = branches
        .first()
        .map(|(_, _, stored)| stored.findings.kind.clone())
        .unwrap_or_else(RejectionKind::defect);
    let chosen = match &parent_gate.fail {
        Some(routing @ MachineFailRouting::Routes(routes)) => routes
            .iter()
            .find(|r| branches.iter().any(|(_, _, s)| s.findings.kind == r.kind))
            .map(|r| (parent_node, routing, r.kind.clone()))
            .or_else(|| {
                (!branches.is_empty()).then(|| (parent_node, routing, consolidated_kind.clone()))
            }),
        Some(routing @ MachineFailRouting::Scalar(_)) => {
            (!branches.is_empty()).then(|| (parent_node, routing, consolidated_kind.clone()))
        }
        None => {
            let mut candidates: Vec<_> = branches
                .iter()
                .filter_map(|(cn, cg, s)| {
                    let r = cg.and_then(|g| g.fail.as_ref())?;
                    let (_, rc) = r.resolve(&s.findings.kind)?;
                    Some((*cn, r, s.findings.kind.clone(), rc))
                })
                .collect();
            candidates.sort_by_key(|(_, _, _, rc)| !*rc);
            candidates
                .into_iter()
                .next()
                .map(|(cn, r, k, _)| (cn, r, k))
        }
    };
    let resolved_fail = chosen
        .map(|(anchor, routing, kind)| {
            consolidated_kind = kind;
            resolve_fail_route(
                ctx.snapshot,
                ctx.profile,
                anchor,
                routing,
                &consolidated_kind,
                ctx.swarm_ctx,
            )
        })
        .transpose()?;
    Ok((consolidated_kind, resolved_fail))
}

fn settle_escalated_trailing<'a>(
    current_node_id: &str,
    accepted_tree: &Option<acdd_core::contracts::ids::TreeOid>,
    completed_trailing: &[&'a str],
    sink: &mut TransitionSink<'_, 'a>,
) {
    for &cid in completed_trailing {
        if cid == current_node_id {
            continue;
        }
        sink.watch(cid);
        let mut cpatch = NodeStatusPatch::status_only(cid, NodeStatus::Completed);
        cpatch.accepted_tree = Some(accepted_tree.clone());
        sink.plan.push_node_patch(cpatch);
    }
}

fn apply_escalated_barrier_settlement<'a>(
    ctx: EvalCtx<'a>,
    parent_node: &GateNodeRecord,
    children: &[&'a GateNodeRecord],
    current_node: &GateNodeRecord,
    escalation_state: (bool, u32, u32),
    completed_trailing: &[&'a str],
    sink: &mut TransitionSink<'_, 'a>,
) {
    let (has_current_rejection, new_attempt, new_parent_cycle) = escalation_state;
    let mut parent_patch = crate::machine::clear_claim_patch(
        parent_node.node_id.as_str(),
        NodeStatus::Escalated,
        false,
    );
    parent_patch.cycle_count = Some(new_parent_cycle);
    sink.plan.push_node_patch(parent_patch);

    let accepted_tree = ctx
        .obs
        .current_tree
        .clone()
        .or_else(|| current_node.claim_tree.clone());
    settle_escalated_trailing(
        current_node.node_id.as_str(),
        &accepted_tree,
        completed_trailing,
        sink,
    );

    for child in children {
        if child.node_id == current_node.node_id {
            let cur_patch = if has_current_rejection {
                let mut p = crate::machine::clear_claim_patch(
                    current_node.node_id.as_str(),
                    NodeStatus::Escalated,
                    false,
                );
                p.attempt = Some(new_attempt);
                p
            } else {
                let mut p = NodeStatusPatch::status_only(
                    current_node.node_id.as_str(),
                    NodeStatus::Completed,
                );
                p.accepted_tree = Some(accepted_tree.clone());
                p
            };
            sink.plan.push_node_patch(cur_patch);
            continue;
        }
        if completed_trailing.contains(&child.node_id.as_str())
            || matches!(
                child.status,
                NodeStatus::Completed | NodeStatus::Cancelled | NodeStatus::Escalated
            )
        {
            continue;
        }
        let settled_status = if node_has_barrier_pending(ctx.snapshot, child) {
            NodeStatus::Escalated
        } else {
            NodeStatus::Cancelled
        };
        let (watch_ids, plan) = sink.split();
        settle_escalated_subtree(
            ctx.snapshot,
            child,
            settled_status,
            completed_trailing,
            &ctx.obs.now_utc,
            watch_ids,
            plan,
        );
    }
}

fn resolve_barrier_exhaustion<'a>(
    snapshot: &'a RunGraphSnapshot,
    profile: &'a MachineProfileInput,
    (parent_node, parent_gate): (&'a GateNodeRecord, &'a MachineGateDef),
    current: Attempt<'a>,
    (has_current_rejection, new_attempt, new_parent_cycle): (bool, u32, u32),
) -> Result<(bool, Option<&'a GateNodeRecord>), AcddError> {
    let mut any_parked_exhausted = false;
    let mut parked_target: Option<(&GateNodeRecord, &str)> = None;
    for n in snapshot.nodes.iter().filter(|n| {
        n.parent_id.as_ref().map(|p| p.as_str()) == Some(parent_node.node_id.as_str())
            && n.node_id != current.node.node_id
            && node_has_barrier_pending(snapshot, n)
            && !n.is_shard_root()
    }) {
        let g = resolve_gate_def_in_snapshot(snapshot, profile, n)?;
        if n.attempt >= g.max_attempts {
            any_parked_exhausted = true;
            parked_target = g.on_exhausted.as_deref().map(|tid| (n, tid));
            break;
        }
    }
    let cur_exhausted = has_current_rejection && new_attempt >= current.gate.max_attempts;
    let attempts_exhausted =
        cur_exhausted || any_parked_exhausted || new_parent_cycle >= parent_gate.max_attempts;
    let candidate = parent_gate
        .on_exhausted
        .as_deref()
        .map(|tid| (parent_node, tid))
        .or_else(|| {
            cur_exhausted
                .then_some(current.gate.on_exhausted.as_deref())
                .flatten()
                .map(|tid| (current.node, tid))
        })
        .or(parked_target);
    crate::machine::submit::exhaustion::resolve_exhaustion_decision(
        snapshot,
        profile,
        current.node,
        crate::machine::submit::exhaustion::ExhaustionMode::ReviewRejection,
        attempts_exhausted,
        candidate,
    )
}

pub(crate) fn finalize_parallel_barrier_failure(
    ctx: EvalCtx<'_>,
    (parent_node, parent_gate): (&GateNodeRecord, &MachineGateDef),
    current: Attempt<'_>,
    current_outcome: ClaimOutcome,
    current_rejection: Option<&RejectionFindings>,
    completed_trailing: &[&str],
) -> Result<SubmitEvaluation, AcddError> {
    let EvalCtx {
        snapshot,
        profile,
        obs,
        swarm_ctx,
    } = ctx;
    let Attempt {
        node: current_node,
        gate: _,
        claim_revision: current_claim_revision,
    } = current;

    let branches = collect_barrier_failure_branches(
        snapshot,
        profile,
        parent_node,
        current,
        current_rejection,
    )?;
    let summaries: Vec<String> = branches
        .iter()
        .map(|(n, _, s)| format!("[{}] {}", n.gate_id, s.findings.summary))
        .collect();
    let items: Vec<_> = branches
        .iter()
        .flat_map(|(_, _, s)| s.findings.items.iter().cloned())
        .collect();
    let blackboard_message_id = branches
        .iter()
        .find_map(|(_, _, s)| s.findings.blackboard_message_id);

    let (consolidated_kind, mut resolved_fail) =
        choose_barrier_fail_route(ctx, parent_node, parent_gate, &branches)?;
    let new_attempt = current_node.attempt + u32::from(current_rejection.is_some());
    let mut new_parent_cycle = parent_node.cycle_count + 1;
    let (escalated, exhaustion_target) = resolve_barrier_exhaustion(
        snapshot,
        profile,
        (parent_node, parent_gate),
        current,
        (current_rejection.is_some(), new_attempt, new_parent_cycle),
    )?;
    let mut reset_child_counters = false;
    if let Some(ex_target) = exhaustion_target {
        resolved_fail = Some(ResolvedFailRoute {
            fail_id: &ex_target.gate_id,
            target: ex_target,
            reset_context: true,
        });
        new_parent_cycle = 0;
        reset_child_counters = true;
    }
    let effective_attempt = if reset_child_counters { 0 } else { new_attempt };
    let is_reset_context = resolved_fail.as_ref().is_some_and(|r| r.reset_context);

    let consolidated_findings = RejectionFindings {
        kind: consolidated_kind,
        summary: summaries.join("; "),
        blackboard_message_id,
        items,
    };
    let reset_anchor = resolved_fail
        .as_ref()
        .filter(|r| {
            r.target.parent_id.as_ref().map(|p| p.as_str()) != Some(parent_node.node_id.as_str())
        })
        .and_then(|r| {
            std::iter::successors(Some(parent_node), |cur| {
                cur.parent_id
                    .as_ref()
                    .and_then(|pid| snapshot.nodes.iter().find(|n| n.node_id == *pid))
            })
            .find(|anc| anc.parent_id == r.target.parent_id)
        })
        .unwrap_or(parent_node);
    let consolidated_artifact = build_findings_artifact(
        &snapshot.run.run_id,
        parent_node.node_id.as_str(),
        parent_node.claim_revision,
        &consolidated_findings,
        FindingsMeta {
            reset_worker_context: is_reset_context,
            reset_gate_id: resolved_fail
                .as_ref()
                .map(|r| compute_reset_gate_id(snapshot, profile, reset_anchor, r, swarm_ctx))
                .transpose()?
                .flatten(),
            barrier_pending: Some(false),
            trace_row_id: None,
        },
        &obs.now_utc,
    )?;

    let mut plan = TransitionPlan::new(build_preconditions(snapshot, &[], Some(current_node)));
    let mut sink = TransitionSink {
        watch_ids: vec![current_node.node_id.as_str(), parent_node.node_id.as_str()],
        plan: &mut plan,
    };
    let mut children: Vec<&GateNodeRecord> = snapshot
        .nodes
        .iter()
        .filter(|n| n.parent_id.as_ref().map(|p| p.as_str()) == Some(parent_node.node_id.as_str()))
        .collect();
    children.sort_by_key(|n| n.seq_order);

    sink.plan.push_claim_patch(ClaimOutcomePatch {
        node_id: current_node.node_id.clone(),
        claim_revision: current_claim_revision,
        outcome: current_outcome,
        ended_at: obs.now_utc.clone(),
    });
    sink.plan.push_artifact(consolidated_artifact);

    if escalated {
        apply_escalated_barrier_settlement(
            ctx,
            parent_node,
            &children,
            current_node,
            (current_rejection.is_some(), new_attempt, new_parent_cycle),
            completed_trailing,
            &mut sink,
        );
    } else if let Some(ref resolved) = resolved_fail {
        if resolved.target.parent_id.as_ref().map(|p| p.as_str())
            == Some(parent_node.node_id.as_str())
        {
            reset_parallel_children_and_parent(
                ctx,
                parent_node,
                &children,
                (current_node.node_id.as_str(), effective_attempt),
                new_parent_cycle,
                (
                    ResetMode::Target(resolved.target.node_id.as_str()),
                    reset_child_counters,
                ),
                &mut sink,
            )?;
        } else {
            let (watch_ids, plan) = sink.split();
            crate::machine::verify::reset_fail_target_and_intermediates(
                snapshot,
                profile,
                reset_anchor,
                resolved.fail_id.as_str(),
                true,
                watch_ids,
                plan,
            )?;
            let (watch_ids, plan) = sink.split();
            reset_reentry_before_anchor(
                snapshot,
                profile,
                reset_anchor,
                resolved,
                swarm_ctx,
                watch_ids,
                plan,
            )?;
            reset_parallel_children_and_parent(
                ctx,
                parent_node,
                &children,
                (current_node.node_id.as_str(), effective_attempt),
                new_parent_cycle,
                (ResetMode::Exit, reset_child_counters),
                &mut sink,
            )?;
        }
    } else {
        let limit = parent_gate.max_concurrency.unwrap_or(children.len()).max(1);
        reset_parallel_children_and_parent(
            ctx,
            parent_node,
            &children,
            (current_node.node_id.as_str(), effective_attempt),
            new_parent_cycle,
            (ResetMode::Window(limit), reset_child_counters),
            &mut sink,
        )?;
    }

    let watch_ids = sink.watch_ids;
    plan.preconditions
        .expect_snapshot_versions(snapshot, &watch_ids);
    Ok(SubmitEvaluation::Apply(plan))
}

/// Resolved declarative `fail:` target node and `reset_context` flag.
pub(in crate::machine) struct ResolvedFailRoute<'a> {
    pub(in crate::machine) fail_id: &'a acdd_core::contracts::ids::NodeGateId,
    pub(in crate::machine) target: &'a GateNodeRecord,
    pub(in crate::machine) reset_context: bool,
}

fn is_fail_target_excluded(
    snapshot: &RunGraphSnapshot,
    profile: &MachineProfileInput,
    node: &GateNodeRecord,
    swarm_ctx: Option<&SwarmEvalContext<'_>>,
) -> Result<bool, AcddError> {
    if is_precompleted_skip(snapshot, &[], node) || node.status == NodeStatus::Cancelled {
        return Ok(true);
    }
    let (Some(sctx), Ok(gd)) = (
        swarm_ctx.filter(|_| node.status == NodeStatus::Pending),
        resolve_gate_def_in_snapshot(snapshot, profile, node),
    ) else {
        return Ok(false);
    };
    if !crate::machine::swarm::eval_node_when(snapshot, profile, node, gd, sctx, None, None)? {
        return Ok(true);
    }
    let mut children = snapshot
        .nodes
        .iter()
        .filter(|c| c.parent_id.as_ref().map(|p| p.as_str()) == Some(node.node_id.as_str()))
        .peekable();
    if node.kind == NodeKind::Container && gd.swarm.is_none() && children.peek().is_some() {
        return children.try_fold(true, |acc, c| {
            Ok(acc && is_fail_target_excluded(snapshot, profile, c, swarm_ctx)?)
        });
    }
    Ok(false)
}

/// Resolve `kind` against `routing` relative to `anchor_node`, failing closed if `routing` is a
/// route map without an entry for `kind`, and falling back to an available route if the primary
/// target is missing or excluded by `when:`.
pub(in crate::machine::submit) fn resolve_fail_route<'a>(
    snapshot: &'a RunGraphSnapshot,
    profile: &MachineProfileInput,
    anchor_node: &GateNodeRecord,
    routing: &'a MachineFailRouting,
    kind: &RejectionKind,
    swarm_ctx: Option<&SwarmEvalContext<'_>>,
) -> Result<ResolvedFailRoute<'a>, AcddError> {
    let err = |msg: String| AcddError::new(ErrorCode::WorkflowSchemaInvalid, msg);
    let anchor_id = &anchor_node.node_id;
    let resolve_direct =
        |fail_id: &'a str, reset_context: bool| -> Result<ResolvedFailRoute<'a>, AcddError> {
            let target =
                resolve_relative_gate_target(snapshot, anchor_node, fail_id).ok_or_else(|| {
                    err(format!(
                        "fail target '{fail_id}' not found in container of '{anchor_id}'"
                    ))
                })?;
            if is_fail_target_excluded(snapshot, profile, target, swarm_ctx)? {
                return Err(err(format!(
                "fail target '{fail_id}' in container of '{anchor_id}' is excluded by when:/skip"
            )));
            }
            Ok(ResolvedFailRoute {
                fail_id: &target.gate_id,
                target,
                reset_context,
            })
        };
    match routing {
        MachineFailRouting::Scalar(target_id) => resolve_direct(target_id.as_str(), false),
        MachineFailRouting::Routes(routes) => {
            let route = routes.iter().find(|r| &r.kind == kind).ok_or_else(|| {
                err(format!(
                    "rejection kind '{kind}' on '{anchor_id}' is not declared in fail route map"
                ))
            })?;
            if let Ok(found) = resolve_direct(route.to.as_str(), route.reset_context) {
                return Ok(found);
            }
            routes
                .iter()
                .filter(|r| !r.reset_context)
                .chain(routes.iter().filter(|r| r.reset_context))
                .find_map(|r| {
                    resolve_direct(r.to.as_str(), route.reset_context || r.reset_context).ok()
                })
                .ok_or_else(|| {
                    err(format!(
                        "fail target '{}' not found in container of '{anchor_id}'",
                        route.to
                    ))
                })
        }
    }
}

fn resolve_reentry_gate<'a>(
    snapshot: &'a RunGraphSnapshot,
    profile: &MachineProfileInput,
    anchor_node: &GateNodeRecord,
    resolved: &ResolvedFailRoute<'a>,
    swarm_ctx: Option<&SwarmEvalContext<'_>>,
) -> Result<Option<&'a GateNodeRecord>, AcddError> {
    if resolved.target.parent_id != anchor_node.parent_id
        || resolved.target.seq_order <= anchor_node.seq_order
    {
        return Ok(None);
    }
    let mut cur = resolved.target;
    let mut seen = BTreeSet::from([cur.node_id.as_str()]);
    for _ in 0..snapshot.nodes.len() {
        let tg = resolve_gate_def_in_snapshot(snapshot, profile, cur)?;
        let next = if let Some(next_id) = tg.pass.as_deref() {
            let Some(next) = resolve_relative_gate_target(snapshot, cur, next_id) else {
                return Ok(None);
            };
            next
        } else if cur.node_id != resolved.target.node_id {
            let Some(next) =
                pick_next_non_recovery(snapshot, profile, cur, |n| n.parent_id == cur.parent_id)?
            else {
                return Ok(None);
            };
            next
        } else {
            return Ok(None);
        };
        if !seen.insert(next.node_id.as_str())
            || next.status == NodeStatus::Cancelled
            || next.node_id == anchor_node.node_id
        {
            return Ok(None);
        }
        if !is_fail_target_excluded(snapshot, profile, next, swarm_ctx)?
            && next.parent_id == anchor_node.parent_id
            && next.seq_order < anchor_node.seq_order
        {
            return Ok(Some(next));
        }
        cur = next;
    }
    Ok(None)
}

/// Determine the `reset_gate_id` whose cached worker context must be discarded, preferring the
/// earlier re-entry gate when the route targets a post-anchor recovery gate with an earlier
/// continuation edge.
pub(in crate::machine::submit) fn compute_reset_gate_id<'a>(
    snapshot: &'a RunGraphSnapshot,
    profile: &MachineProfileInput,
    anchor_node: &GateNodeRecord,
    resolved: &ResolvedFailRoute<'a>,
    swarm_ctx: Option<&SwarmEvalContext<'_>>,
) -> Result<Option<&'a acdd_core::contracts::ids::NodeGateId>, AcddError> {
    if !resolved.reset_context {
        return Ok(None);
    }
    let target = resolve_reentry_gate(snapshot, profile, anchor_node, resolved, swarm_ctx)?
        .unwrap_or(resolved.target);
    Ok(Some(&target.gate_id))
}

/// Reset an earlier re-entry gate and intermediate siblings (`< anchor_node.seq_order`) to
/// `Pending` when routing to a recovery sibling placed after `anchor_node`.
pub(in crate::machine) fn reset_reentry_before_anchor<'a>(
    snapshot: &'a RunGraphSnapshot,
    profile: &MachineProfileInput,
    anchor_node: &'a GateNodeRecord,
    resolved: &ResolvedFailRoute<'a>,
    swarm_ctx: Option<&SwarmEvalContext<'_>>,
    watch_ids: &mut Vec<&'a str>,
    plan: &mut TransitionPlan,
) -> Result<(), AcddError> {
    let Some(fb) = resolve_reentry_gate(snapshot, profile, anchor_node, resolved, swarm_ctx)?
    else {
        return Ok(());
    };
    for prev in snapshot.nodes.iter().filter(|p| {
        p.parent_id == fb.parent_id
            && p.seq_order >= fb.seq_order
            && p.seq_order < anchor_node.seq_order
            && p.node_id != resolved.target.node_id
            && p.node_id != anchor_node.node_id
    }) {
        reset_subtree(
            snapshot,
            prev,
            NodeStatus::Pending,
            true,
            Some(anchor_node.node_id.as_str()),
            watch_ids,
            plan,
        );
    }
    Ok(())
}
