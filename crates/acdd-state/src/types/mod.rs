//! Canonical domain enums, database record models, query/pagination DTOs, and transition plan contracts.

mod enums;
mod queries;
mod records;
mod transition_events;
mod transitions;

pub use enums::*;
pub use queries::*;
pub use records::*;
pub use transition_events::*;
pub use transitions::*;

/// Session reuse decision surfaced during dispatch and claim.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SessionAction {
    /// Start a fresh agent session (resetting `last_session_id` and `reuse_count`).
    Fresh,
    /// Reuse the prior agent session (`last_session_id`).
    Reuse,
}

#[cfg(test)]
pub(crate) fn sample_snapshot(run_id: &acdd_core::contracts::ids::RunId) -> RunGraphSnapshot {
    use acdd_core::contracts::ids::{
        GateId, NodeCursor, NodeGateId, NodeId, ProfileId, RunName, SubtaskRef, TaskRef, TreeOid,
        WorkerId,
    };
    use acdd_core::spec::{InvariantsState, Receipt, ReceiptRollup, SubtaskStatus};
    use std::collections::BTreeMap;

    RunGraphSnapshot {
        run: RunRecord {
            run_id: run_id.clone(),
            run_name: RunName::new("submit-test").expect("run_name"),
            collection: None,
            workspace: "/tmp/ws".to_owned(),
            profile_id: ProfileId::new("code").unwrap(),
            profile_json: "{}".to_owned(),
            spec_path: None,
            spec_id: None,
            spec_digest: "dig".to_owned(),
            attached_specs: Vec::new(),
            is_ephemeral: false,
            isolation: IsolationMode::Worktree,
            target_base: Some("main".to_owned()),
            target_base_commit: None,
            branch: Some("run/submit-test".to_owned()),
            worktree: Some("/tmp/wt".to_owned()),
            trace_id: "0123456789abcdef0123456789abcdef"
                .parse()
                .expect("valid trace id"),
            status: RunStatus::Active,
            cancellation_reason: None,
            root_cycle_count: 1,
            generation: 1,
            created_at: "2026-01-01T00:00:00Z".to_owned(),
            completed_at: None,
        },
        nodes: vec![
            GateNodeRecord {
                run_id: run_id.clone(),
                node_id: NodeId::new("task:T1").unwrap(),
                parent_id: None,
                kind: NodeKind::Container,
                task_ref: Some(TaskRef::new("T1").expect("task_ref")),
                gate_id: NodeGateId::task_container(),
                seq_order: 1,
                status: NodeStatus::Completed,
                node_version: 1,
                isolation: IsolationMode::Worktree,
                attempt: 1,
                cycle_count: 2,
                max_attempts: 3,
                claim_revision: 1,
                contract_revision: 1,
                worker_id: Some(WorkerId::new("w1").expect("worker_id")),
                session_fingerprint: None,
                branch: None,
                worktree: None,
                baseline_commit: None,
                claim_tree: None,
                accepted_tree: None,
                accepted_definition_digest: None,
                tags: vec![],
                invariants: InvariantsState::default(),
                scope: vec![],
                extended_scope: vec![],
                active_span_id: None,
                last_session_id: None,
                reuse_count: 0,
                last_context_tokens: None,
            },
            GateNodeRecord {
                run_id: run_id.clone(),
                node_id: NodeId::new("task:T1:deliver").unwrap(),
                parent_id: Some(NodeId::new("task:T1").unwrap()),
                kind: NodeKind::Gate,
                task_ref: Some(TaskRef::new("T1").expect("task_ref")),
                gate_id: NodeGateId::new("deliver").unwrap(),
                seq_order: 2,
                status: NodeStatus::InProgress,
                node_version: 1,
                isolation: IsolationMode::Worktree,
                attempt: 1,
                cycle_count: 0,
                max_attempts: 3,
                claim_revision: 1,
                contract_revision: 1,
                worker_id: Some(WorkerId::new("w1").expect("worker_id")),
                session_fingerprint: None,
                branch: None,
                worktree: None,
                baseline_commit: None,
                claim_tree: None,
                accepted_tree: None,
                accepted_definition_digest: None,
                tags: vec![],
                invariants: InvariantsState::default(),
                scope: vec![],
                extended_scope: vec![],
                active_span_id: None,
                last_session_id: None,
                reuse_count: 0,
                last_context_tokens: None,
            },
        ],
        dependencies: vec![],
        claims: vec![],
        traces: vec![],
        artifacts: vec![GateArtifactRecord {
            run_id: run_id.clone(),
            node_id: NodeId::new("task:T1:deliver").unwrap(),
            claim_revision: 1,
            kind: ArtifactKind::Receipt,
            payload_json: serde_json::to_string(&Receipt {
                run_id: run_id.clone(),
                node_cursor: NodeCursor::task(
                    TaskRef::new("T1").expect("task_ref"),
                    vec![GateId::new("deliver").expect("gate_id")],
                ),
                gate_id: GateId::new("deliver").expect("gate_id"),
                worker_id: WorkerId::new("w1").expect("worker_id"),
                claim_revision: 1,
                contract_revision: 1,
                candidate_tree: TreeOid::new("0".repeat(40)).expect("tree"),
                committed_oid: None,
                accepted_at: "2026-01-01T00:01:00Z".to_owned(),
                need_proofs: BTreeMap::new(),
                rollup: Some(ReceiptRollup {
                    verified_invariants: InvariantsState::default(),
                    decisions: vec!["D-receipt".to_owned()],
                    deferred_findings: vec!["F-receipt".to_owned()],
                    review_summary: None,
                }),
            })
            .expect("receipt json"),
            snapshot_commit: None,
            created_at: "2026-01-01T00:01:00Z".to_owned(),
        }],
        subtasks: vec![SubtaskRecord {
            run_id: run_id.clone(),
            node_id: NodeId::new("task:T1").unwrap(),
            subtask_ref: SubtaskRef::new("S1").expect("subtask_ref"),
            seq_order: 1,
            title: "Sub".to_owned(),
            status: SubtaskStatus::Completed,
            evidence: Some("done".to_owned()),
            updated_at: "2026-01-01T00:01:00Z".to_owned(),
        }],
    }
}
