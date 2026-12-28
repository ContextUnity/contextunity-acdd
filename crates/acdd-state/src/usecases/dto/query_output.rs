use crate::types::{
    ArtifactKind, BlackboardRecord, GateNodeRecord, IsolationMode, ListRunsPage,
    ObservabilitySnapshot, ReviewCycles, RunRecord, SubtaskRecord,
};
use crate::workflow::GateDispatchInfo;
use acdd_core::contracts::ids::{CommitOid, RunId};
use acdd_core::spec::SpecStatus;
use acdd_core::spec::{RoadmapResp, ValidateResp};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// Read-only response returned by `StateQuery::Status`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StatusResp {
    /// Resolved `Run` record (`None` if no active run or DB missing).
    pub run: Option<RunRecord>,
    /// All `gate_nodes` in the run.
    pub nodes: Vec<GateNodeRecord>,
    /// Ready node cursors.
    pub ready_nodes: Vec<String>,
    /// Spec status summary if available.
    pub spec_status: Option<SpecStatus>,
    /// Cumulative rejected build/review cycles keyed by task node ID.
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub review_cycles: std::collections::BTreeMap<String, ReviewCycles>,
}

/// Read-only response returned by `StateQuery::List`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ListResp {
    /// Paginated runs and tombstones.
    pub page: ListRunsPage,
}

/// Summary (and optionally parsed JSON payload) of a persisted gate artifact in [`ShowResp`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct GateArtifactEntry {
    /// Node ID that produced this artifact.
    pub node_id: acdd_core::contracts::ids::NodeId,
    /// Artifact category (`proof`, `findings`, or `receipt`).
    pub kind: ArtifactKind,
    /// Claim revision associated with this artifact.
    pub claim_revision: u32,
    /// UTC ISO-8601 creation timestamp.
    pub created_at: String,
    /// Optional Git commit OID recorded when persisted.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub snapshot_commit: Option<CommitOid>,
    /// Canonical JSON payload length in bytes.
    pub payload_bytes: usize,
    /// Full parsed JSON payload (populated only when `artifact` matches).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub payload: Option<Value>,
}

/// Read-only response returned by `StateQuery::Show`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ShowResp {
    /// Resolved `Run` record (`profile_json` is omitted on node-level `show` unless `include_profile` is true).
    pub run: RunRecord,
    /// Requested node record (if `node` specified).
    pub node: Option<GateNodeRecord>,
    /// Subtasks belonging to the node (if task).
    pub subtasks: Vec<SubtaskRecord>,
    /// Persisted `proof` / `findings` / `receipt` artifact metadata (and parsed payloads when selected).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub gate_artifacts: Vec<GateArtifactEntry>,
    /// Optional budgeted context preview when showing a gate node.
    pub context_preview: Option<Value>,
    /// Cumulative rejected build/review cycles of the shown task or task gate.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub review_cycles: Option<ReviewCycles>,
}

/// Read-only response returned by `StateQuery::Next`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct NextResp {
    /// Active run identifier (`None` when no active run exists).
    pub run_id: Option<RunId>,
    /// Effective isolation mode.
    pub isolation: Option<IsolationMode>,
    /// Ready node cursors ordered by topological wave and `seq_order`.
    pub ready_cursors: Vec<String>,
    /// Parallel waves grouped for non-overlapping execution.
    pub waves: Vec<Vec<String>>,
    /// Coordinator dispatch metadata for each cursor in `ready_cursors`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub ready_gates: Vec<GateDispatchInfo>,
}

/// Response payload returned by `StateQuery::BlackboardWait`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct BlackboardWaitResp {
    /// Active run identifier.
    pub run_id: RunId,
    /// Matching blackboard entries with `seq > since_seq`.
    pub items: Vec<BlackboardRecord>,
    /// Highest observed `seq` in `items` (or `since_seq` if empty).
    pub last_seq: i64,
    /// `true` when the wait exited on timeout with no matching messages.
    pub timed_out: bool,
}

/// Read-only response returned by `StateQuery::BlackboardRead`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct BlackboardReadResp {
    /// Run identifier.
    pub run_id: RunId,
    /// Blackboard items on the page.
    pub items: Vec<BlackboardRecord>,
    /// Total matching items.
    pub total: usize,
    /// Observed run generation.
    pub generation: u64,
    /// Applied page limit.
    pub limit: usize,
    /// Applied page offset.
    pub offset: usize,
}

/// Read-only response returned by `StateQuery::Observability`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ObservabilityResp {
    /// Aggregate state metrics snapshot.
    pub snapshot: ObservabilitySnapshot,
    /// Optional Prometheus 0.0.4 text exposition payload.
    pub prometheus_text: Option<String>,
}

/// Typed output returned by [`super::StateQueryEngine::query`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum StateQueryOutput {
    /// Output of `Status`.
    Status(Box<StatusResp>),
    /// Output of `List`.
    List(ListResp),
    /// Output of `Show`.
    Show(Box<ShowResp>),
    /// Output of `Next`.
    Next(NextResp),
    /// Output of `BlackboardRead`.
    BlackboardRead(BlackboardReadResp),
    /// Output of `BlackboardWait`.
    BlackboardWait(BlackboardWaitResp),
    /// Output of `SwarmPulse` and `SwarmWait`.
    SwarmPulse(acdd_core::SwarmPulseResp),
    /// Output of `Observability`.
    Observability(ObservabilityResp),
    /// Output of `Validate`.
    Validate(ValidateResp),
    /// Output of `Context` (`ClaimResp` assembled read-only).
    Context(Box<crate::context::ClaimResp>),
    /// Output of `Roadmap`.
    Roadmap(Box<RoadmapResp>),
}

impl StateQueryOutput {
    /// Serialize the inner query payload directly to an untagged [`serde_json::Value`].
    pub fn into_untagged_json(self) -> serde_json::Result<serde_json::Value> {
        match self {
            Self::Status(resp) => serde_json::to_value(resp),
            Self::List(resp) => serde_json::to_value(resp),
            Self::Show(resp) => serde_json::to_value(resp),
            Self::Next(resp) => serde_json::to_value(resp),
            Self::BlackboardRead(resp) => serde_json::to_value(resp),
            Self::BlackboardWait(resp) => serde_json::to_value(resp),
            Self::SwarmPulse(resp) => serde_json::to_value(resp),
            Self::Observability(resp) => serde_json::to_value(resp),
            Self::Validate(resp) => serde_json::to_value(resp),
            Self::Context(resp) => serde_json::to_value(resp),
            Self::Roadmap(resp) => serde_json::to_value(resp),
        }
    }
}
