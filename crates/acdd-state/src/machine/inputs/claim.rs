//! Pure claim admission input and decision models.

use crate::types::{GateClaimRecord, TransitionPlan};
use acdd_core::contracts::ids::{CommitOid, NodeCursor, TreeOid, WorkerId};
use acdd_core::platform::telemetry::SpanId;
use serde::{Deserialize, Serialize};

/// Input parameters for `admit_claim`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ClaimInput {
    /// Target node cursor.
    pub node_cursor: NodeCursor,
    /// Claiming worker identity.
    pub worker_id: WorkerId,
    /// Claiming session fingerprint (`host_id:pid:start_time`).
    pub session_fingerprint: Option<String>,
    /// Worktree path bound to the claim.
    pub worktree: String,
    /// Optional branch bound to the claim.
    pub branch: Option<String>,
    /// Optional baseline commit OID for diffing.
    pub baseline_commit: Option<CommitOid>,
    /// Candidate tree OID observed at claim time.
    pub claim_tree: TreeOid,
    /// W3C 16-hex span ID generated for this claim.
    pub span_id: SpanId,
    /// Whether `--force` takeover was requested.
    pub force: bool,
    /// Whether `--steal-remote` was explicitly authorized by the operator.
    pub steal_remote: bool,
    /// Liveness probe for the previous local claim PID (`Some(false)` means dead).
    pub previous_local_pid_alive: Option<bool>,
}

/// Pure result returned by `admit_claim`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum ClaimDecision {
    /// Re-claim from the identical `(worker_id, session_fingerprint, worktree)` is idempotent.
    Idempotent(GateClaimRecord),
    /// New active claim admission with CAS preconditions and node/claim updates.
    Admit {
        /// New claim row to insert via `StateTx::admit_claim`.
        claim: crate::types::ClaimInsertInput,
        /// Equivalent transition plan capturing preconditions and node updates.
        transition: Box<TransitionPlan>,
    },
}
