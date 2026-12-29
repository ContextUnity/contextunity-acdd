//! Versioned transition event records reduced deterministically by `machine::impulse`.

use super::enums::{NodeStatus, TerminalStatus};
use acdd_core::contracts::ids::{NodeId, RunId, WorkerId};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// Current wire/persistence schema version for [`TransitionEventEnvelope`].
const TRANSITION_EVENT_SCHEMA_VERSION: u32 = 1;

/// Closed domain event emitted when a state transition commits.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum TransitionEvent {
    /// A gate node was claimed.
    Claimed {
        /// Target node ID.
        node_id: NodeId,
        /// Assigned claim revision.
        claim_revision: u32,
        /// Claiming worker ID.
        worker_id: WorkerId,
        /// Admitted scope entries.
        scope: Vec<String>,
    },
    /// Lazy-scope paths were auto-admitted.
    ScopeAutoAdmitted {
        /// Target node ID.
        node_id: NodeId,
        /// Newly admitted relative paths.
        paths: Vec<String>,
    },
    /// Verification finished for a claim.
    Verified {
        /// Target node ID.
        node_id: NodeId,
        /// Claim revision verified.
        claim_revision: u32,
        /// RFC-8785 execution digest.
        execution_digest: String,
        /// Whether verification passed.
        passed: bool,
    },
    /// A gate submission passed.
    Passed {
        /// Target node ID.
        node_id: NodeId,
        /// Claim revision submitted.
        claim_revision: u32,
        /// Resulting node status.
        new_status: NodeStatus,
    },
    /// A gate submission was rejected.
    Rejected {
        /// Target node ID.
        node_id: NodeId,
        /// Claim revision rejected.
        claim_revision: u32,
        /// Resulting node status.
        new_status: NodeStatus,
    },
    /// A gate parked at a synchronization barrier.
    BarrierParked {
        /// Target node ID.
        node_id: NodeId,
        /// Reason the barrier parked.
        reason: String,
    },
    /// A gate exhausted its retry/review budget.
    Exhausted {
        /// Target node ID.
        node_id: NodeId,
        /// Attempt count reached.
        attempts: u32,
    },
    /// A container or gate settled to a terminal status.
    Settled {
        /// Target node ID.
        node_id: NodeId,
        /// Final settled status.
        final_status: NodeStatus,
    },
    /// A run reached a terminal status.
    RunCompleted {
        /// Terminal disposition.
        terminal_status: TerminalStatus,
    },
}

/// Versioned envelope carrying a single [`TransitionEvent`] with monotonic `write_seq`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct TransitionEventEnvelope {
    /// Envelope schema version.
    pub schema_version: u32,
    /// Monotonic write sequence number.
    pub write_seq: u64,
    /// Owning run identifier.
    pub run_id: RunId,
    /// Committed transition event payload.
    pub event: TransitionEvent,
}

impl TransitionEventEnvelope {
    /// Construct a `schema_version = 1` envelope for `event`.
    pub fn new(write_seq: u64, run_id: RunId, event: TransitionEvent) -> Self {
        Self {
            schema_version: TRANSITION_EVENT_SCHEMA_VERSION,
            write_seq,
            run_id,
            event,
        }
    }
}
