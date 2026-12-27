//! Predecessor `need:` tree verification, `any_of` groups, selector resolution, and `independent_from` checks.

use crate::machine::graph::build_preconditions;
use crate::machine::inputs::{MachineGateDef, SubmitEvaluation};
use crate::types::{
    ClaimOutcome, GateNodeRecord, NodeStatus, PredecessorTreeExpectation, RunGraphSnapshot,
    ValidatedObservations,
};
use crate::workflow::schema::NeedRequirement;
use acdd_core::contracts::ids::{GateId, GateSelector, NodeCursor, TreeOid, WorkerId};
use acdd_core::errors::{AcddError, ErrorCode};

pub(super) enum NeedPredecessorCheck {
    Ok(Vec<PredecessorTreeExpectation>),
    Stale(Box<SubmitEvaluation>),
}

fn find_all_tasks_gate_nodes<'a>(
    snapshot: &'a RunGraphSnapshot,
    gates: &[GateId],
) -> Vec<&'a GateNodeRecord> {
    let suffix = gates
        .iter()
        .map(|g| g.as_str())
        .collect::<Vec<_>>()
        .join(".");
    snapshot
        .nodes
        .iter()
        .filter(|n| n.is_shard_root() && n.status != NodeStatus::Cancelled)
        .filter_map(|task_node| {
            let nid = format!("task:{}:{suffix}", task_node.task_ref.as_ref()?);
            snapshot.nodes.iter().find(|n| n.node_id.as_str() == nid)
        })
        .collect()
}

pub(super) fn enforce_independent_from(
    snapshot: &RunGraphSnapshot,
    node: &GateNodeRecord,
    gate: &MachineGateDef,
    worker_id: &WorkerId,
) -> Result<(), AcddError> {
    for selector in &gate.independent_from {
        let targets = match selector {
            GateSelector::Local(gates) => vec![resolve_local_selector(snapshot, node, gates)?],
            GateSelector::AllTasksGate(gates) => find_all_tasks_gate_nodes(snapshot, gates),
        };
        for target in targets {
            if latest_accepted_or_current_worker(snapshot, target).as_ref() == Some(worker_id) {
                return Err(AcddError::new(
                    ErrorCode::TaskReviewNotIndependent,
                    format!(
                        "worker '{worker_id}' cannot satisfy independent_from '{selector}' on '{}' because they authored '{}'",
                        node.node_id, target.node_id
                    ),
                ));
            }
        }
    }
    Ok(())
}

fn latest_accepted_or_current_worker(
    snapshot: &RunGraphSnapshot,
    target: &GateNodeRecord,
) -> Option<WorkerId> {
    if let Some(claim) = snapshot
        .claims
        .iter()
        .filter(|c| c.node_id == target.node_id && c.outcome == ClaimOutcome::Passed)
        .max_by_key(|c| c.claim_revision)
    {
        return Some(claim.worker_id.clone());
    }
    target.worker_id.clone()
}

fn scoped_selector_candidates(cursor: NodeCursor, gates: &[GateId]) -> Vec<String> {
    let mut out = Vec::new();
    match cursor {
        NodeCursor::Task {
            task,
            gates: mut cur_gates,
        } => {
            cur_gates.pop();
            if !cur_gates.is_empty() {
                cur_gates.extend(gates.iter().cloned());
                // allow-discard: skip invalid candidate cursor
                out.extend(NodeCursor::task(task.clone(), cur_gates).to_node_id().ok());
            }
            // allow-discard: skip invalid candidate cursor
            out.extend(NodeCursor::task(task, gates.to_vec()).to_node_id().ok());
        }
        NodeCursor::Root(mut cur_gates) => {
            cur_gates.pop();
            if !cur_gates.is_empty() {
                cur_gates.extend(gates.iter().cloned());
                out.extend(
                    NodeCursor::root(cur_gates)
                        .and_then(|c| c.to_node_id())
                        .ok(),
                );
            }
        }
    }
    out
}

fn resolve_local_selector<'a>(
    snapshot: &'a RunGraphSnapshot,
    node: &GateNodeRecord,
    gates: &[GateId],
) -> Result<&'a GateNodeRecord, AcddError> {
    let mut candidates = NodeCursor::from_node_id(node.node_id.as_str())
        .map(|cursor| scoped_selector_candidates(cursor, gates))
        .unwrap_or_default();
    candidates.extend(
        NodeCursor::root(gates.to_vec())
            .and_then(|c| c.to_node_id())
            .ok(),
    );
    if let Some(found) = candidates
        .into_iter()
        .find_map(|nid| snapshot.nodes.iter().find(|n| n.node_id.as_str() == nid))
    {
        return Ok(found);
    }
    let joined = gates
        .iter()
        .map(|g| g.as_str())
        .collect::<Vec<_>>()
        .join(".");
    Err(AcddError::new(
        ErrorCode::WorkflowSchemaInvalid,
        format!(
            "selector '{joined}' referenced from '{}' does not match any gate node",
            node.node_id
        ),
    ))
}

pub(crate) fn resolve_need_targets<'a>(
    snapshot: &'a RunGraphSnapshot,
    node: &GateNodeRecord,
    selector: &GateSelector,
) -> Result<Vec<&'a GateNodeRecord>, AcddError> {
    match selector {
        GateSelector::Local(gates) => Ok(vec![resolve_local_selector(snapshot, node, gates)?]),
        GateSelector::AllTasksGate(gates) => {
            let out = find_all_tasks_gate_nodes(snapshot, gates);
            if out.is_empty() {
                return Err(AcddError::new(
                    ErrorCode::WorkflowSchemaInvalid,
                    format!("need selector '{selector}' matched no task gates"),
                ));
            }
            Ok(out)
        }
    }
}

fn is_zero_tree(tree: &TreeOid) -> bool {
    tree.as_str().bytes().all(|b| b == b'0')
}

fn need_predecessor_expectation(
    pred: &GateNodeRecord,
    live_tree: Option<&TreeOid>,
) -> Option<PredecessorTreeExpectation> {
    if pred.status != NodeStatus::Completed {
        return None;
    }
    let pred_tree = pred.accepted_tree.as_ref()?;
    (is_zero_tree(pred_tree) || live_tree == Some(pred_tree)).then(|| PredecessorTreeExpectation {
        node_id: pred.node_id.clone(),
        expected_accepted_tree: pred_tree.clone(),
    })
}

type AnyOfGroupCheck<'a> = (Vec<&'a str>, Vec<PredecessorTreeExpectation>, Vec<String>);

fn check_any_of_group<'a>(
    snapshot: &'a RunGraphSnapshot,
    node: &GateNodeRecord,
    any_of: &[GateSelector],
    current_tree: &TreeOid,
    live_tree: Option<&TreeOid>,
) -> Result<AnyOfGroupCheck<'a>, AcddError> {
    let mut watch = Vec::new();
    let mut matched = Vec::new();
    let mut drifted = Vec::new();
    for selector in any_of {
        for pred in resolve_need_targets(snapshot, node, selector)? {
            watch.push(pred.node_id.as_str());
            match need_predecessor_expectation(pred, live_tree) {
                Some(exp) => matched.push(exp),
                None if pred.status == NodeStatus::Completed => {
                    drifted.push(pred.node_id.as_str().to_owned());
                }
                None => {}
            }
        }
    }
    if matched.is_empty() && drifted.is_empty() {
        return Err(AcddError::new(
            ErrorCode::TaskCandidateMismatch,
            format!(
                "none of the any_of predecessors [{}] completed on current tree '{current_tree}'",
                watch.join(", ")
            ),
        ));
    }
    Ok((watch, matched, drifted))
}

pub(super) fn check_need_predecessors(
    snapshot: &RunGraphSnapshot,
    node: &GateNodeRecord,
    gate: &MachineGateDef,
    current_tree: &TreeOid,
    obs: &ValidatedObservations,
) -> Result<NeedPredecessorCheck, AcddError> {
    let mut required_predecessor_trees = Vec::new();
    let mut stale_node_ids = Vec::new();
    let mut stale_watch_ids = Vec::new();
    let live_tree = if is_zero_tree(current_tree) {
        obs.predecessor_live_tree.as_ref()
    } else {
        Some(current_tree)
    };
    for req in &gate.need {
        match req {
            NeedRequirement::Single(selector) => {
                for pred in resolve_need_targets(snapshot, node, selector)? {
                    stale_watch_ids.push(pred.node_id.as_str());
                    match need_predecessor_expectation(pred, live_tree) {
                        Some(expectation) => required_predecessor_trees.push(expectation),
                        None => stale_node_ids.push(pred.node_id.as_str().to_owned()),
                    }
                }
            }
            NeedRequirement::AnyOf { any_of } => {
                let (watch, matched, drifted) =
                    check_any_of_group(snapshot, node, any_of, current_tree, live_tree)?;
                stale_watch_ids.extend(watch);
                if matched.is_empty() {
                    stale_node_ids.extend(drifted);
                } else {
                    required_predecessor_trees.extend(matched);
                }
            }
        }
    }
    if stale_node_ids.is_empty() {
        return Ok(NeedPredecessorCheck::Ok(required_predecessor_trees));
    }
    stale_node_ids.sort();
    stale_node_ids.dedup();
    let preconditions = build_preconditions(snapshot, &stale_watch_ids, None);
    Ok(NeedPredecessorCheck::Stale(Box::new(
        SubmitEvaluation::MarkStaleAndReject {
            error: AcddError::new(
                ErrorCode::TaskCandidateMismatch,
                format!(
                    "predecessor node(s) [{}] drifted from current tree '{}' and were marked stale",
                    stale_node_ids.join(", "),
                    current_tree
                ),
            ),
            stale_node_ids,
            preconditions,
        },
    )))
}
