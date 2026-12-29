//! `Resonator` gate optic: target-node freshness, trace verification, `need:` tree matching,
//! and proof `max_net_loc` validation.

use crate::machine::inputs::{MachineGateDef, MachineProofKind};
use crate::types::{
    CandidateTree, GateNodeRecord, GateTraceRecord, NodeStatus, PredecessorTreeExpectation,
    RunGraphSnapshot, TraceStatus,
};
use crate::workflow::SavePolicy;
use acdd_core::contracts::ids::TreeOid;
use acdd_core::errors::{AcddError, ErrorCode};
use serde_json::Value;

/// Pure `Resonator` optic facade for target-node freshness and proof checks.
pub(crate) struct Resonator;

impl Resonator {
    /// Whether `gate` requires a fresh passing verification trace before `submit --action pass`.
    pub(crate) fn needs_trace(gate: &MachineGateDef) -> bool {
        matches!(
            gate.proof,
            MachineProofKind::Command | MachineProofKind::Call
        ) || !gate.checks.is_empty()
            || gate.command.is_some()
            || gate.call.is_some()
    }

    /// Select the latest trace strictly bound to `node`'s identity, revisions, and `current_tree`.
    pub(crate) fn select_fresh_trace<'a>(
        snapshot: &'a RunGraphSnapshot,
        node: &GateNodeRecord,
        claim_revision: u32,
        required_status: TraceStatus,
        current_tree: &TreeOid,
    ) -> Option<&'a GateTraceRecord> {
        snapshot
            .traces
            .iter()
            .filter(|t| {
                t.node_id == node.node_id
                    && t.claim_revision == claim_revision
                    && t.contract_revision == node.contract_revision
                    && t.status == required_status
                    && &t.candidate_tree_before == current_tree
                    && t.candidate_tree_after.as_ref() == Some(current_tree)
            })
            .max_by_key(|t| t.trace_row_id.unwrap_or(0))
    }

    /// Verify that a fresh passing verification trace exists and matches target-node digest and tree.
    pub(crate) fn verify_pass_trace(
        snapshot: &RunGraphSnapshot,
        node: &GateNodeRecord,
        gate: &MachineGateDef,
        claim_revision: u32,
        current_tree: &TreeOid,
        expected_execution_digest: Option<&String>,
    ) -> Result<(), AcddError> {
        if !Self::needs_trace(gate) {
            return Ok(());
        }

        let trace = snapshot
            .traces
            .iter()
            .filter(|t| {
                t.node_id == node.node_id
                    && t.claim_revision == claim_revision
                    && t.status == TraceStatus::Passed
            })
            .max_by_key(|t| t.trace_row_id.unwrap_or(0))
            .ok_or_else(|| {
                AcddError::new(
                    ErrorCode::TaskProofUnobserved,
                    format!(
                        "missing fresh '{}' verification trace for '{}' at claim_revision {}",
                        TraceStatus::Passed,
                        node.node_id,
                        claim_revision
                    ),
                )
            })?;

        if trace.contract_revision != node.contract_revision {
            return Err(AcddError::new(
                ErrorCode::TaskProofUnobserved,
                format!(
                    "trace contract_revision {} is stale (current contract_revision: {})",
                    trace.contract_revision, node.contract_revision
                ),
            ));
        }

        if let Some(expected_digest) = expected_execution_digest {
            if &trace.execution_digest != expected_digest {
                return Err(AcddError::new(
                    ErrorCode::TaskProofUnobserved,
                    format!(
                        "trace execution_digest '{}' does not match current '{}'",
                        trace.execution_digest, expected_digest
                    ),
                ));
            }
        }

        if gate.save != SavePolicy::None {
            let tree_after_ok = trace.candidate_tree_after.as_ref() == Some(current_tree);
            if &trace.candidate_tree_before != current_tree || !tree_after_ok {
                return Err(AcddError::new(
                    ErrorCode::TaskProofUnobserved,
                    format!(
                        "trace candidate trees ({} -> {:?}) do not match current_tree '{}'",
                        trace.candidate_tree_before, trace.candidate_tree_after, current_tree
                    ),
                ));
            }
        }
        Ok(())
    }

    /// Resolve the live Git tree to compare `need:` predecessors against, falling back when state-only.
    pub(crate) fn resolve_live_tree<'a>(
        current_tree: &'a TreeOid,
        fallback_predecessor_tree: Option<&'a TreeOid>,
    ) -> Option<&'a TreeOid> {
        match CandidateTree::from_tree_oid(Some(current_tree)) {
            CandidateTree::StateOnly => fallback_predecessor_tree,
            CandidateTree::Tree(_) => Some(current_tree),
        }
    }

    /// Match a completed `need:` predecessor's `accepted_tree` against `live_tree`.
    pub(crate) fn check_target_need_match(
        pred: &GateNodeRecord,
        live_tree: Option<&TreeOid>,
    ) -> Option<PredecessorTreeExpectation> {
        if pred.status != NodeStatus::Completed {
            return None;
        }
        let pred_tree = pred.accepted_tree.as_ref()?;
        let matches = match CandidateTree::from_tree_oid(Some(pred_tree)) {
            CandidateTree::StateOnly => true,
            CandidateTree::Tree(_) => live_tree == Some(pred_tree),
        };
        matches.then(|| PredecessorTreeExpectation {
            node_id: pred.node_id.clone(),
            expected_accepted_tree: pred_tree.clone(),
        })
    }

    /// Validate a task proof slice's optional `max_net_loc` budget is a positive integer.
    pub(crate) fn validate_task_max_net_loc(
        schema_name: &str,
        tref: &str,
        slice_val: &Value,
    ) -> Result<(), AcddError> {
        if let Some(loc_val) = slice_val.get("max_net_loc") {
            if !loc_val.as_i64().is_some_and(|n| n >= 1) {
                return Err(AcddError::new(
                    ErrorCode::WorkflowSchemaInvalid,
                    format!("proof.{schema_name}.tasks.{tref}.max_net_loc must be >= 1"),
                ));
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::{IsolationMode, NodeKind, RunRecord, RunStatus};
    use crate::workflow::schema::SaveOptions;
    use acdd_core::contracts::ids::{GateId, NodeGateId, NodeId, ProfileId, RunId, RunName};
    use acdd_core::spec::InvariantsState;
    use serde_json::json;

    fn oid(ch: char) -> TreeOid {
        TreeOid::new(std::iter::repeat_n(ch, 40).collect::<String>()).expect("valid tree oid")
    }

    fn base_node(id: &str) -> GateNodeRecord {
        GateNodeRecord {
            run_id: RunId::new("run-1").expect("run id"),
            node_id: NodeId::new(id).expect("valid node id"),
            parent_id: None,
            kind: NodeKind::Gate,
            task_ref: None,
            gate_id: NodeGateId::new("build").expect("valid gate id"),
            seq_order: 1,
            status: NodeStatus::Completed,
            node_version: 1,
            isolation: IsolationMode::InPlace,
            attempt: 1,
            cycle_count: 0,
            max_attempts: 3,
            claim_revision: 3,
            contract_revision: 2,
            worker_id: None,
            session_fingerprint: None,
            branch: None,
            worktree: None,
            baseline_commit: None,
            claim_tree: None,
            accepted_tree: Some(oid('a')),
            accepted_definition_digest: None,
            tags: Vec::new(),
            invariants: InvariantsState::default(),
            scope: Vec::new(),
            extended_scope: Vec::new(),
            active_span_id: None,
            last_session_id: None,
            reuse_count: 0,
            last_context_tokens: None,
        }
    }

    fn empty_snapshot() -> RunGraphSnapshot {
        RunGraphSnapshot {
            run: RunRecord {
                run_id: RunId::new("run-1").expect("run id"),
                run_name: RunName::new("run-1").expect("run name"),
                collection: None,
                workspace: "/tmp/ws".to_owned(),
                profile_id: ProfileId::new("code").expect("profile id"),
                profile_json: "{}".to_owned(),
                spec_path: None,
                spec_id: None,
                spec_digest: "d".to_owned(),
                attached_specs: Vec::new(),
                is_ephemeral: false,
                isolation: IsolationMode::InPlace,
                target_base: None,
                target_base_commit: None,
                branch: None,
                worktree: None,
                trace_id: "0123456789abcdef0123456789abcdef"
                    .parse()
                    .expect("trace id"),
                status: RunStatus::Active,
                cancellation_reason: None,
                root_cycle_count: 0,
                generation: 1,
                created_at: "2026-01-01T00:00:00Z".to_owned(),
                completed_at: None,
            },
            nodes: Vec::new(),
            dependencies: Vec::new(),
            subtasks: Vec::new(),
            claims: Vec::new(),
            traces: Vec::new(),
            artifacts: Vec::new(),
        }
    }

    fn trace_for(node: &GateNodeRecord, tree: &TreeOid, digest: &str) -> GateTraceRecord {
        GateTraceRecord {
            trace_row_id: Some(1),
            run_id: node.run_id.clone(),
            node_id: node.node_id.clone(),
            claim_revision: node.claim_revision,
            contract_revision: node.contract_revision,
            execution_digest: digest.to_owned(),
            idempotency_key: None,
            command_id: None,
            command_line: None,
            action_id: None,
            test_target: None,
            status: TraceStatus::Passed,
            exit_code: Some(0),
            passed_tests: Vec::new(),
            failed_tests: Vec::new(),
            check_results: Vec::new(),
            candidate_tree_before: tree.clone(),
            candidate_tree_after: Some(tree.clone()),
            log_relpath: "log.txt".to_owned(),
            started_at: "2026-01-01T00:00:00Z".to_owned(),
            finished_at: Some("2026-01-01T00:00:01Z".to_owned()),
        }
    }

    #[test]
    fn resonator_select_fresh_trace_rejects_predecessor_and_drift() {
        let target = base_node("task:t1:build");
        let pred = base_node("task:t0:build");
        let tree_a = oid('a');
        let tree_b = oid('b');
        let mut snap = empty_snapshot();
        snap.traces.push(trace_for(&pred, &tree_a, "d-pred"));

        assert!(
            Resonator::select_fresh_trace(&snap, &target, 3, TraceStatus::Passed, &tree_a)
                .is_none()
        );

        snap.traces.push(trace_for(&target, &tree_b, "d-drift"));
        assert!(
            Resonator::select_fresh_trace(&snap, &target, 3, TraceStatus::Passed, &tree_a)
                .is_none()
        );

        let mut ok_trace = trace_for(&target, &tree_a, "d-ok");
        ok_trace.trace_row_id = Some(2);
        snap.traces.push(ok_trace);
        let selected =
            Resonator::select_fresh_trace(&snap, &target, 3, TraceStatus::Passed, &tree_a)
                .expect("target trace must match");
        assert_eq!(selected.execution_digest, "d-ok");
        let f = Resonator::select_fresh_trace;
        let (p, mut bad) = (TraceStatus::Passed, target.clone());
        bad.contract_revision = 9;
        assert!(
            f(&snap, &target, 4, p, &tree_a).is_none() && f(&snap, &bad, 3, p, &tree_a).is_none()
        );
        snap.traces.last_mut().expect("ok").candidate_tree_before = tree_b;
        assert!(f(&snap, &target, 3, p, &tree_a).is_none());
    }

    #[test]
    fn resonator_verify_pass_trace_checks_salted_digest_and_tree() {
        let target = base_node("task:t1:build");
        let tree_a = oid('a');
        let tree_b = oid('b');
        let mut snap = empty_snapshot();
        snap.traces.push(trace_for(&target, &tree_a, "salt-ok"));
        let mut gate = MachineGateDef::minimal(GateId::new("build").expect("gate id"));
        gate.proof = MachineProofKind::Command;
        gate.save = SavePolicy::Commit(SaveOptions::default());

        assert!(Resonator::verify_pass_trace(
            &snap,
            &target,
            &gate,
            3,
            &tree_a,
            Some(&"salt-ok".to_owned()),
        )
        .is_ok());

        let digest_err = Resonator::verify_pass_trace(
            &snap,
            &target,
            &gate,
            3,
            &tree_a,
            Some(&"salt-bad".to_owned()),
        )
        .expect_err("mismatched execution digest must fail");
        assert_eq!(digest_err.code, ErrorCode::TaskProofUnobserved);
        assert!(digest_err.message.contains("execution_digest"));

        let tree_err = Resonator::verify_pass_trace(
            &snap,
            &target,
            &gate,
            3,
            &tree_b,
            Some(&"salt-ok".to_owned()),
        )
        .expect_err("drifted candidate tree must fail");
        assert_eq!(tree_err.code, ErrorCode::TaskProofUnobserved);
        assert!(tree_err.message.contains("candidate trees"));
        let (ok, f) = ("salt-ok".to_owned(), Resonator::verify_pass_trace);
        let mut st = target.clone();
        st.contract_revision = 9;
        gate.save = SavePolicy::None;
        assert!(f(&snap, &target, &gate, 3, &tree_b, Some(&ok)).is_ok());
        let e1 = f(&snap, &st, &gate, 3, &tree_a, Some(&ok)).unwrap_err();
        assert!(e1.message.contains("contract"));
        snap.traces[0].status = TraceStatus::Failed;
        let e2 = f(&snap, &target, &gate, 3, &tree_a, Some(&ok)).unwrap_err();
        assert!(e2.message.contains("missing"));
    }

    #[test]
    fn resonator_need_match_and_max_net_loc_enforce_contracts() {
        let zero = oid('0');
        let tree_a = oid('a');
        let tree_b = oid('b');
        let mut pred = base_node("task:t0:build");

        assert_eq!(
            Resonator::resolve_live_tree(&zero, Some(&tree_a)),
            Some(&tree_a)
        );
        assert_eq!(
            Resonator::resolve_live_tree(&tree_b, Some(&tree_a)),
            Some(&tree_b)
        );
        assert!(Resonator::check_target_need_match(&pred, Some(&tree_a)).is_some());
        assert!(Resonator::check_target_need_match(&pred, Some(&tree_b)).is_none());

        pred.accepted_tree = Some(zero);
        assert!(Resonator::check_target_need_match(&pred, Some(&tree_b)).is_some());
        pred.status = NodeStatus::InProgress;
        assert!(Resonator::check_target_need_match(&pred, Some(&tree_b)).is_none());

        assert!(
            Resonator::validate_task_max_net_loc("bp", "t1", &json!({"max_net_loc": 10})).is_ok()
        );
        assert!(
            Resonator::validate_task_max_net_loc("bp", "t1", &json!({"max_net_loc": 0})).is_err()
        );
    }
}
