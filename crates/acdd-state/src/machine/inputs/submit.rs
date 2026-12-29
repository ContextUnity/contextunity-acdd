//! Pure submission input and evaluation models.

use crate::types::{
    GateNodeRecord, RejectionFindings, StoragePreconditions, SubmitAction, TaskDependencyRecord,
    TransitionPlan,
};
use acdd_core::contracts::ids::{CommitOid, NodeCursor, WorkerId};
use acdd_core::errors::AcddError;
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// Input parameters for `evaluate_submit`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SubmitInput {
    /// Target claimed node cursor.
    pub node_cursor: NodeCursor,
    /// Submission action (`pass` or `reject`).
    pub action: SubmitAction,
    /// Submitting worker identity.
    pub worker_id: WorkerId,
    /// Optional caller-asserted claim revision.
    pub claim_revision: Option<u32>,
    /// Expected `execution_digest` computed from current gate inputs for trace freshness.
    pub expected_execution_digest: Option<String>,
    /// Structured rejection findings required when `action == SubmitAction::Reject`.
    pub rejection_findings: Option<RejectionFindings>,
    /// Custom schema JSON evidence for `proof: CustomSchema(...)` (e.g. `blueprint`, `review`) gates.
    pub custom_evidence: Option<Value>,
    /// Invariant identifiers verified by this submission.
    pub verified_invariants: Vec<String>,
    /// Optional commit OID created by `save.post`.
    pub snapshot_commit: Option<CommitOid>,
    /// Optional closure summary text for receipt rollups.
    pub summary: Option<String>,
}

/// Pure result returned by `evaluate_submit`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum SubmitEvaluation {
    /// Transition plan ready for atomic `StateTx::apply_transition_plan`.
    Apply(TransitionPlan),
    /// Predecessor `need:` nodes drifted and must be marked `stale` before failing with `TASK_CANDIDATE_MISMATCH`.
    MarkStaleAndReject {
        /// Predecessor node IDs whose `accepted_tree` drifted from `current_tree`.
        stale_node_ids: Vec<String>,
        /// CAS preconditions for `StateTx::mark_nodes_stale`.
        preconditions: StoragePreconditions,
        /// Canonical `TASK_CANDIDATE_MISMATCH` error returned after marking stale.
        error: AcddError,
    },
}

/// Extended submit evaluation including atomic `swarm:` shard materialization and
/// persistent `swarm.supervisor` intervention counts.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SwarmSubmitEvaluation {
    /// Core `SubmitEvaluation` (`Apply` or `MarkStaleAndReject`).
    pub evaluation: SubmitEvaluation,
    /// Newly materialized `swarm:` `Task` and `TaskGate` nodes.
    pub added_nodes: Vec<GateNodeRecord>,
    /// Newly materialized intra-swarm `depends_on` edges.
    pub added_dependencies: Vec<TaskDependencyRecord>,
    /// Per-shard `inputs` JSON payloads keyed by `node_id`.
    pub shard_inputs: Vec<(String, Value)>,
    /// Atomic `seq_order` updates for existing nodes shifted past newly materialized shards.
    #[serde(default)]
    pub seq_order_updates: Vec<(String, u32)>,
    /// Updated `supervisor_interventions` counts keyed by container `node_id`.
    pub supervisor_interventions: Vec<(String, u32)>,
}
