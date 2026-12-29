//! Pure archive Markdown input construction and closure rollup rendering.

use crate::types::{
    ArtifactKind, BlackboardRecord, BlackboardStatus, BlackboardTopic, GateNodeRecord, NodeKind,
    NodeStatus, RunGraphSnapshot, TraceStatus,
};
use crate::usecases::dto::SubmitReq;
use acdd_core::contracts::ids::{CommitOid, GateId, NodeCursor, TaskRef, TreeOid};
use acdd_core::errors::AcddError;
use acdd_core::spec::{
    ArchiveRenderInput, ArchiveTaskUpdate, ClosureSummary, InvariantsState, Receipt, ReceiptRollup,
    SpecStatus, Subtask,
};
use serde::Serialize;
use std::collections::BTreeMap;

/// Typed `metrics_summary` payload written into archive closure summaries.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct ArchiveMetricsSummary {
    pub schema_version: u32,
    pub tasks_total: usize,
    pub tasks_completed: usize,
    pub tasks_cancelled: usize,
    pub task_receipts_count: usize,
    pub total_claims: usize,
    pub total_traces: usize,
    pub passed_traces: usize,
    pub failed_traces: usize,
    pub total_review_cycles: u64,
    pub decisions_count: usize,
    pub deferred_findings_count: usize,
}

#[derive(Serialize)]
struct NeedProofEntry<'a> {
    check_results: &'a [crate::types::CheckResultRecord],
}

pub(super) fn collect_need_check_results(
    snapshot: &RunGraphSnapshot,
    node: &GateNodeRecord,
    profile: &crate::machine::inputs::MachineProfileInput,
) -> Result<BTreeMap<String, serde_json::Value>, AcddError> {
    let mut out = BTreeMap::new();
    let gate_def = crate::machine::graph::resolve_gate_def_in_snapshot(snapshot, profile, node)?;
    for req in &gate_def.need {
        for selector in req.selectors() {
            for pred in crate::machine::submit::resolve_need_targets(snapshot, node, selector)? {
                let Some(trace) = snapshot
                    .traces
                    .iter()
                    .filter(|tr| {
                        tr.node_id == pred.node_id
                            && tr.status == TraceStatus::Passed
                            && tr.claim_revision == pred.claim_revision
                            && tr.contract_revision == pred.contract_revision
                    })
                    .max_by_key(|tr| tr.trace_row_id.unwrap_or(0))
                else {
                    continue;
                };
                if trace.check_results.is_empty() {
                    continue;
                }
                let val = serde_json::to_value(NeedProofEntry {
                    check_results: &trace.check_results,
                })
                .map_err(|err| {
                    AcddError::new(
                        acdd_core::errors::ErrorCode::WorkflowSchemaInvalid,
                        format!("failed serializing check_results for receipt: {err}"),
                    )
                })?;
                let key = NodeCursor::from_node_id(pred.node_id.as_str())?.to_string();
                out.insert(key, val);
            }
        }
    }
    Ok(out)
}

pub(super) fn build_provisional_receipt(
    snapshot: &RunGraphSnapshot,
    node: &GateNodeRecord,
    profile: &crate::machine::inputs::MachineProfileInput,
    current_tree: &TreeOid,
    committed_oid: Option<CommitOid>,
    now_utc: &str,
    req: &SubmitReq,
) -> Result<Receipt, AcddError> {
    Ok(Receipt {
        run_id: snapshot.run.run_id.clone(),
        node_cursor: NodeCursor::from_node_id(node.node_id.as_str())?,
        gate_id: GateId::new(node.gate_id.as_str())?,
        worker_id: req.worker_id.clone(),
        claim_revision: node.claim_revision,
        contract_revision: node.contract_revision,
        candidate_tree: current_tree.clone(),
        committed_oid,
        accepted_at: now_utc.to_owned(),
        need_proofs: collect_need_check_results(snapshot, node, profile)?,
        rollup: Some(ReceiptRollup {
            verified_invariants: InvariantsState {
                applicable: req.verified_invariants.clone(),
                verified: req.verified_invariants.clone(),
            },
            decisions: Vec::new(),
            deferred_findings: Vec::new(),
            review_summary: req.summary.clone(),
        }),
    })
}

fn push_unique_string(target: &mut Vec<String>, candidate: &str) {
    let trimmed = candidate.trim();
    if !trimmed.is_empty() && !target.iter().any(|existing| existing == trimmed) {
        target.push(trimmed.to_owned());
    }
}

fn collect_rollup_notes(
    rollup: Option<&ReceiptRollup>,
    decisions: &mut Vec<String>,
    deferred_findings: &mut Vec<String>,
) {
    if let Some(rollup) = rollup {
        rollup
            .decisions
            .iter()
            .for_each(|d| push_unique_string(decisions, d));
        rollup
            .deferred_findings
            .iter()
            .for_each(|d| push_unique_string(deferred_findings, d));
    }
}

fn latest_task_receipt(
    snapshot: &RunGraphSnapshot,
    task_node: &GateNodeRecord,
    tref: &TaskRef,
) -> Option<Receipt> {
    let prefix = format!("task:{tref}:");
    let task_gates: BTreeMap<&str, &GateNodeRecord> = snapshot
        .nodes
        .iter()
        .filter(|g| {
            g.kind == NodeKind::Gate
                && (g.task_ref.as_ref() == Some(tref) || g.node_id.as_str().starts_with(&prefix))
        })
        .map(|g| (g.node_id.as_str(), g))
        .collect();
    snapshot
        .artifacts
        .iter()
        .enumerate()
        .filter_map(|(idx, a)| {
            if a.kind != ArtifactKind::Receipt || !a.node_id.as_str().starts_with(&prefix) {
                return None;
            }
            let seq_order = if let Some(gate_node) = task_gates.get(a.node_id.as_str()) {
                if !matches!(
                    gate_node.status,
                    NodeStatus::Completed | NodeStatus::InProgress
                ) || (gate_node.claim_revision > 0
                    && a.claim_revision < gate_node.claim_revision)
                {
                    return None;
                }
                gate_node.seq_order
            } else if task_gates.is_empty() && task_node.status == NodeStatus::Completed {
                0
            } else {
                return None;
            };
            let rec = serde_json::from_str::<Receipt>(&a.payload_json).ok()?;
            Some((
                (seq_order, a.claim_revision, a.created_at.as_str(), idx),
                rec,
            ))
        })
        .max_by(|(k_a, _), (k_b, _)| k_a.cmp(k_b))
        .map(|(_, rec)| rec)
}

fn push_unique_items(target: &mut Vec<String>, items: &[String]) {
    for item in items {
        if !target.contains(item) {
            target.push(item.clone());
        }
    }
}

fn collect_blackboard_notes(
    items: &[BlackboardRecord],
    decisions: &mut Vec<String>,
    deferred_findings: &mut Vec<String>,
) {
    for item in items {
        if item.topic == BlackboardTopic::Decisions {
            push_unique_string(decisions, &item.payload);
        } else if item.topic == BlackboardTopic::Deferred
            && matches!(
                item.status,
                BlackboardStatus::Open | BlackboardStatus::CarriedOver
            )
        {
            push_unique_string(deferred_findings, &item.payload);
        }
    }
}

pub(super) fn build_archive_render_input(
    snapshot: &RunGraphSnapshot,
    closing_receipt: Option<&Receipt>,
    blackboard_items: &[BlackboardRecord],
    closed_commit: Option<CommitOid>,
    now_utc: &str,
    summary: Option<&str>,
) -> ArchiveRenderInput {
    let mut tasks = BTreeMap::new();
    let mut task_receipts = BTreeMap::new();
    let mut all_applicable = Vec::new();
    let mut all_verified = Vec::new();
    let mut decisions = Vec::new();
    let mut deferred_findings = Vec::new();

    for node in &snapshot.nodes {
        if !node.is_shard_root() {
            continue;
        }
        let Some(ref tref) = node.task_ref else {
            continue;
        };
        let status = match node.status {
            NodeStatus::Completed => SpecStatus::Completed,
            NodeStatus::Cancelled => SpecStatus::Cancelled,
            NodeStatus::InProgress => SpecStatus::Active,
            _ => SpecStatus::Planned,
        };
        push_unique_items(&mut all_applicable, &node.invariants.applicable);
        push_unique_items(&mut all_verified, &node.invariants.verified);
        let subtasks: Vec<Subtask> = snapshot
            .subtasks
            .iter()
            .filter(|s| s.node_id == node.node_id)
            .map(|s| Subtask {
                subtask_ref: s.subtask_ref.clone(),
                title: s.title.clone(),
                status: s.status,
                evidence: s.evidence.clone(),
            })
            .collect();

        let task_receipt = latest_task_receipt(snapshot, node, tref);
        if let Some(ref rec) = task_receipt {
            collect_rollup_notes(rec.rollup.as_ref(), &mut decisions, &mut deferred_findings);
            task_receipts.insert(tref.clone(), rec.clone());
        }

        tasks.insert(
            tref.clone(),
            ArchiveTaskUpdate {
                status,
                extended_scope: node.extended_scope.clone(),
                subtasks,
                receipt: task_receipt,
            },
        );
    }

    if let Some(closing) = closing_receipt {
        collect_rollup_notes(
            closing.rollup.as_ref(),
            &mut decisions,
            &mut deferred_findings,
        );
    }

    collect_blackboard_notes(blackboard_items, &mut decisions, &mut deferred_findings);

    let tasks_total = tasks.len();
    let tasks_completed = tasks
        .values()
        .filter(|t| t.status == SpecStatus::Completed)
        .count();
    let tasks_cancelled = tasks
        .values()
        .filter(|t| t.status == SpecStatus::Cancelled)
        .count();
    let total_review_cycles: u64 = snapshot
        .nodes
        .iter()
        .map(|n| u64::from(n.cycle_count))
        .sum::<u64>()
        + u64::from(snapshot.run.root_cycle_count);
    let passed_traces = snapshot
        .traces
        .iter()
        .filter(|t| t.status == TraceStatus::Passed)
        .count();
    let failed_traces = snapshot
        .traces
        .iter()
        .filter(|t| {
            matches!(
                t.status,
                TraceStatus::Failed | TraceStatus::TimedOut | TraceStatus::ScopeViolation
            )
        })
        .count();

    let metrics = ArchiveMetricsSummary {
        schema_version: 1,
        tasks_total,
        tasks_completed,
        tasks_cancelled,
        task_receipts_count: task_receipts.len(),
        total_claims: snapshot.claims.len(),
        total_traces: snapshot.traces.len(),
        passed_traces,
        failed_traces,
        total_review_cycles,
        decisions_count: decisions.len(),
        deferred_findings_count: deferred_findings.len(),
    };
    let metrics_summary = serde_json::to_value(&metrics)
        .ok()
        .and_then(|v| v.as_object().cloned())
        .map(|obj| obj.into_iter().collect())
        .unwrap_or_default();

    ArchiveRenderInput {
        closure: ClosureSummary {
            status: SpecStatus::Completed,
            closed_at: now_utc.to_owned(),
            target_base: snapshot.run.target_base.clone(),
            target_base_commit: snapshot.run.target_base_commit.clone(),
            closed_commit,
            task_receipts,
            rollup: ReceiptRollup {
                verified_invariants: InvariantsState {
                    applicable: all_applicable,
                    verified: all_verified,
                },
                decisions,
                deferred_findings,
                review_summary: summary.map(str::to_owned),
            },
            metrics_summary,
        },
        tasks,
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    pub(crate) use crate::types::sample_snapshot;
    use acdd_core::contracts::ids::RunId;

    #[test]
    fn closure_rollup_collects_decisions_deferred_and_metrics() {
        let run_id = RunId::new("run-submit-unit").expect("run_id");
        let snapshot = sample_snapshot(&run_id);

        // Closure rollup populates decisions, deferred_findings, and metrics_summary.
        let bb = vec![
            BlackboardRecord {
                id: Some(1),
                run_id: run_id.clone(),
                node_id: Some(acdd_core::contracts::ids::NodeId::new("task:T1").unwrap()),
                recipient_node_id: None,
                subtask_ref: None,
                gate: None,
                author: "w1".to_owned(),
                topic: BlackboardTopic::Decisions,
                status: BlackboardStatus::Open,
                payload: "D-blackboard".to_owned(),
                created_at: "2026-01-01T00:02:00Z".to_owned(),
                mentions: Vec::new(),
                thread_id: None,
                seq: 1,
            },
            BlackboardRecord {
                id: Some(2),
                run_id: run_id.clone(),
                node_id: None,
                recipient_node_id: None,
                subtask_ref: None,
                gate: None,
                author: "w1".to_owned(),
                topic: BlackboardTopic::Deferred,
                status: BlackboardStatus::CarriedOver,
                payload: "F-deferred".to_owned(),
                created_at: "2026-01-01T00:03:00Z".to_owned(),
                mentions: Vec::new(),
                thread_id: None,
                seq: 2,
            },
        ];
        let archive = build_archive_render_input(
            &snapshot,
            None,
            &bb,
            None,
            "2026-01-01T00:05:00Z",
            Some("LGTM"),
        );
        assert_eq!(
            archive.closure.rollup.decisions,
            vec!["D-receipt".to_owned(), "D-blackboard".to_owned()]
        );
        assert_eq!(
            archive.closure.rollup.deferred_findings,
            vec!["F-receipt".to_owned(), "F-deferred".to_owned()]
        );
        assert_eq!(archive.closure.metrics_summary["schema_version"], 1);
        assert_eq!(archive.closure.metrics_summary["tasks_completed"], 1);
        assert_eq!(archive.closure.metrics_summary["total_review_cycles"], 3);
    }
}
