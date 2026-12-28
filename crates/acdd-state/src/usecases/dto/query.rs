use crate::types::{ArtifactKind, BlackboardStatus, BlackboardTopic, RunStatus};
use acdd_core::contracts::ids::WorkerId;
use acdd_core::errors::{AcddError, ErrorCode};
use acdd_core::spec::types::ValidateReq;
use acdd_core::spec::RoadmapReq;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// Read-only query request for `StateQuery::Status`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct StatusReq {
    /// Optional run ID or name selector.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub run: Option<String>,
}

/// Read-only query request for `StateQuery::List`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ListReq {
    /// Optional workspace filter.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub workspace: Option<String>,
    /// Optional run status filter.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub status: Option<RunStatus>,
    /// Include closed tombstones.
    #[serde(default)]
    pub include_tombstones: bool,
    /// Page size (`1..=100`, default `50`).
    #[serde(default)]
    pub limit: Option<usize>,
    /// Zero-based page offset.
    #[serde(default)]
    pub offset: usize,
    /// Optional `runs.generation` pin for stable pagination.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub generation: Option<u64>,
}

/// Artifact filter for `StateQuery::Show`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ArtifactSelector {
    /// Submitted proof payload (`proof`).
    Proof,
    /// Structured rejection findings payload (`findings`).
    Findings,
    /// Acceptance/closure receipt payload (`receipt`).
    Receipt,
    /// All persisted proof, findings, and receipt artifacts (`all`).
    All,
}

impl ArtifactSelector {
    /// Whether this selector includes `kind`.
    pub const fn matches_kind(self, kind: ArtifactKind) -> bool {
        match self {
            Self::Proof => matches!(kind, ArtifactKind::Proof),
            Self::Findings => matches!(kind, ArtifactKind::Findings),
            Self::Receipt => matches!(kind, ArtifactKind::Receipt),
            Self::All => matches!(
                kind,
                ArtifactKind::Proof | ArtifactKind::Findings | ArtifactKind::Receipt
            ),
        }
    }
}

impl std::str::FromStr for ArtifactSelector {
    type Err = AcddError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s {
            "proof" => Ok(Self::Proof),
            "findings" => Ok(Self::Findings),
            "receipt" => Ok(Self::Receipt),
            "all" => Ok(Self::All),
            other => Err(AcddError::new(
                ErrorCode::WorkflowSchemaInvalid,
                format!(
                    "invalid artifact selector '{other}'; expected one of: proof, findings, receipt, all"
                ),
            )),
        }
    }
}

/// Read-only query request for `StateQuery::Show`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ShowReq {
    /// Optional run ID or name selector.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub run: Option<String>,
    /// Target node cursor (`None` returns run-level summary).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub node: Option<String>,
    /// Optional artifact selector (`proof | findings | receipt | all`) to include parsed payloads.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub artifact: Option<ArtifactSelector>,
    /// Include `run.profile_json` on node-level `show` (omitted by default to avoid ~25 KiB bloat).
    #[serde(default)]
    pub include_profile: bool,
}

/// Read-only query request for `StateQuery::Context`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ContextReq {
    /// Optional run ID or name selector.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub run: Option<String>,
    /// Target gate cursor (`None` auto-selects the single active claimed or ready gate).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub node: Option<String>,
    /// Optional worker filter when auto-selecting or validating an active claim.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub worker_id: Option<WorkerId>,
    /// Response detail budget (`compact` default <= 24 KiB, or `full` up to 48 KiB).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail: Option<acdd_core::response::Detail>,
}

/// Read-only query request for `StateQuery::Next`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct NextReq {
    /// Optional run ID or name selector.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub run: Option<String>,
    /// Optional limit on returned ready cursors.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub limit: Option<usize>,
}

/// Read-only query request for `StateQuery::BlackboardRead`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct BlackboardReadReq {
    /// Optional run ID or name selector.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub run: Option<String>,
    /// Optional filter by source node cursor.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub node: Option<String>,
    /// Optional filter by recipient node cursor.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub recipient_node: Option<String>,
    /// Optional topic filter.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub topic: Option<BlackboardTopic>,
    /// Optional status filter.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub status: Option<BlackboardStatus>,
    /// Page size (`1..=100`, default `50`).
    #[serde(default)]
    pub limit: Option<usize>,
    /// Zero-based page offset.
    #[serde(default)]
    pub offset: usize,
    /// Optional `runs.generation` pin for stable pagination.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub generation: Option<u64>,
    /// Optional thread cursor filter (`thread_id`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thread_id: Option<acdd_core::contracts::ids::ThreadId>,
    /// Optional monotonic sequence lower bound (`seq > since_seq`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub since_seq: Option<i64>,
    /// Optional `@mention` recipient filter (e.g. `@worker-a`, `@agent:builder`, `@all`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub recipient: Option<String>,
    /// When `true`, return only entries matching `@mention` recipients.
    #[serde(default)]
    pub mentions_only: bool,
}

/// Read-only query request for `StateQuery::BlackboardWait`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct BlackboardWaitQueryReq {
    /// Optional run ID or name selector.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub run: Option<String>,
    /// Core wait parameters (`since_seq`, `mentions_only`, `thread_id`, `recipient`, `timeout_seconds`).
    #[serde(flatten)]
    pub wait: acdd_core::BlackboardWaitReq,
}

/// Read-only query request for `StateQuery::SwarmPulse`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SwarmPulseReq {
    /// Optional run ID or name selector.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub run: Option<String>,
    /// Optional container cursor filter.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub container: Option<String>,
}

/// Read-only bounded wait request for `StateQuery::SwarmWait`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SwarmWaitReq {
    /// Optional run ID or name selector.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub run: Option<String>,
    /// Optional container cursor filter.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub container: Option<String>,
    /// Mandatory bounded wait timeout in seconds (`> 0`).
    pub timeout_seconds: u64,
}

/// Read-only query request for `StateQuery::Observability`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ObservabilityReq {
    /// Whether to include Prometheus 0.0.4 text output.
    #[serde(default)]
    pub include_prometheus: bool,
}

/// All read-only state queries executed directly over `dyn StateReader` by [`super::super::StateQueryEngine`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub enum StateQuery {
    /// Inspect status of an active run.
    Status(StatusReq),
    /// Paginate runs and closed tombstones.
    List(ListReq),
    /// Show details for a run or specific node cursor.
    Show(ShowReq),
    /// List ready node cursors and topological execution waves.
    Next(NextReq),
    /// Paginate blackboard entries for a run.
    BlackboardRead(BlackboardReadReq),
    /// Bounded zero-token wait for matching blackboard entries (`since_seq`, `mentions_only`).
    BlackboardWait(BlackboardWaitQueryReq),
    /// Read-only operational swarm pulse (`SwarmPulseResp`, `< 5 ms`).
    SwarmPulse(SwarmPulseReq),
    /// Bounded operational wait until swarm/container settles or timeout expires.
    SwarmWait(SwarmWaitReq),
    /// Aggregate observability snapshot (and optional Prometheus text).
    Observability(ObservabilityReq),
    /// Validate workspace specs, config, profiles, and dependencies.
    Validate(ValidateReq),
    /// Assemble a budgeted `ClaimResp` without mutating claim state.
    Context(ContextReq),
    /// Compute cross-collection roadmap, dependency waves, priority, overlaps, and task drill-down.
    Roadmap(RoadmapReq),
}
