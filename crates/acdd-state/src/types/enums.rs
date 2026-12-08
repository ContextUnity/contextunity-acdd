//! Canonical string enums, review/rejection payloads, and trace check result DTOs.

use acdd_core::errors::{AcddError, ErrorCode};
use schemars::JsonSchema;
use serde::de::{self, Deserializer};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fmt;
use std::str::FromStr;

macro_rules! define_string_enum {
    ($(#[$meta:meta])* $name:ident, { $($(#[$vmeta:meta])* $variant:ident => $wire:literal),+ $(,)? }) => {
        $(#[$meta])*
        #[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, JsonSchema)]
        pub enum $name {
            $(
                $(#[$vmeta])*
                #[serde(rename = $wire)]
                $variant,
            )+
        }

        impl $name {
            /// Return the canonical lowercase wire/SQL string representation.
            pub const fn as_str(&self) -> &'static str {
                match self {
                    $(Self::$variant => $wire,)+
                }
            }
        }

        impl fmt::Display for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str(self.as_str())
            }
        }

        impl FromStr for $name {
            type Err = AcddError;

            fn from_str(s: &str) -> Result<Self, Self::Err> {
                match s {
                    $($wire => Ok(Self::$variant),)+
                    other => Err(AcddError::new(
                        ErrorCode::WorkflowSchemaInvalid,
                        format!("invalid {} value '{}'", stringify!($name), other),
                    )),
                }
            }
        }
    };
}

define_string_enum!(
    /// Lifecycle status of a `Run` row in `runs`.
    RunStatus,
    {
        /// Run is actively accepting gate claims, verifications, and submissions.
        Active => "active",
        /// Run completed all gates and archived cleanly.
        Completed => "completed",
        /// Run was cancelled or cleared before completion.
        Cancelled => "cancelled",
    }
);

define_string_enum!(
    /// Structural kind of a node in `gate_nodes`.
    NodeKind,
    {
        /// Structural container node (`root:<container>`, `tasks#<idx>`, shard root, or nested container).
        Container => "container",
        /// Executable gate node (root-level or inside a shard/nested container).
        Gate => "gate",
    }
);

define_string_enum!(
    /// Execution status of a node in `gate_nodes`.
    NodeStatus,
    {
        /// Waiting on predecessors or dependencies.
        Pending => "pending",
        /// Ready to be claimed or executed.
        Ready => "ready",
        /// Actively claimed or executing.
        InProgress => "in_progress",
        /// Accepted and complete.
        Completed => "completed",
        /// Invalidated by candidate drift, reopen cascade, or rollback.
        Stale => "stale",
        /// Exceeded `max_attempts` or cycle budget; requires operator intervention/reopen.
        Escalated => "escalated",
        /// Cancelled by spec sync or operator action.
        Cancelled => "cancelled",
    }
);

define_string_enum!(
    /// Outcome of a `gate_claims` lease record.
    ClaimOutcome,
    {
        /// Currently active lease (`ended_at IS NULL`).
        Active => "active",
        /// Claim closed via passing submission.
        Passed => "passed",
        /// Claim closed via rejection submission.
        Rejected => "rejected",
        /// Claim replaced via `--force` take-over.
        Superseded => "superseded",
        /// Claim invalidated by `acdd reopen`.
        Reopened => "reopened",
        /// Claim cancelled by spec sync or run clear.
        Cancelled => "cancelled",
    }
);

define_string_enum!(
    /// Execution outcome of a `gate_traces` verification or action run.
    TraceStatus,
    {
        /// Command or mutating domain action is currently executing (`finished_at IS NULL`).
        Running => "running",
        /// Command/checks satisfied `proof: command` or `call` contract.
        Passed => "passed",
        /// Command/contract exited with an unexpected status or missing target test.
        Failed => "failed",
        /// Process exceeded `max_command_timeout_seconds` and was killed.
        TimedOut => "timed_out",
        /// One or more `checks:` domain verifiers failed.
        CheckFailed => "check_failed",
        /// Working-tree changes violated `is_agent_writable` for the admitted scope.
        ScopeViolation => "scope_violation",
        /// Process aborted externally or interrupted before normal completion.
        Aborted => "aborted",
    }
);

define_string_enum!(
    /// Artifact payload category stored in `gate_artifacts`.
    ArtifactKind,
    {
        /// Typed proof JSON payload submitted at gate acceptance.
        Proof => "proof",
        /// Structured rejection findings linked to a rejected submission.
        Findings => "findings",
        /// Gate or closure receipt rollup payload.
        Receipt => "receipt",
        /// Immutable accepted `GateDef` snapshot preserved across `sync --rebind-profile`.
        AcceptedSnapshot => "accepted_snapshot",
    }
);

define_string_enum!(
    /// Collaboration topic for `blackboard` messages.
    BlackboardTopic,
    {
        /// Exploratory design or scratch note cleared at container receipt.
        Draft => "draft",
        /// Non-obvious technical context note cleared at container receipt.
        Notes => "notes",
        /// Review or verification findings payload.
        Findings => "findings",
        /// Blocker requiring resolution before progress.
        Blockers => "blockers",
        /// Architectural or implementation decision record.
        Decisions => "decisions",
        /// Deferred follow-up carried over from container to run closure.
        Deferred => "deferred",
    }
);

define_string_enum!(
    /// Resolution lifecycle status of a `blackboard` entry.
    BlackboardStatus,
    {
        /// Newly posted and unresolved.
        Open => "open",
        /// Seen by a recipient without full resolution yet.
        Acknowledged => "acknowledged",
        /// Resolved or closed at container receipt.
        Resolved => "resolved",
        /// Deferred item promoted to run level or archive closure.
        CarriedOver => "carried_over",
    }
);

define_string_enum!(
    /// Severity level for structured review findings.
    FindingSeverity,
    {
        /// Release-blocking correctness, security, or invariant breach.
        Critical => "critical",
        /// Significant defect requiring remediation before acceptance.
        High => "high",
        /// Moderate defect or maintainability concern.
        Medium => "medium",
        /// Minor improvement or polish item.
        Low => "low",
    }
);

define_string_enum!(
    /// Workspace isolation strategy configured in `git.isolation`.
    IsolationMode,
    {
        /// Tasks execute directly in the primary workspace without separate task worktrees.
        InPlace => "in_place",
        /// Tasks execute in dedicated Git worktrees.
        Worktree => "worktree",
    }
);

define_string_enum!(
    /// Git worktree lifecycle ownership configured in `git.worktrees`.
    WorktreeLifecycle,
    {
        /// Operator or external tool manages worktrees manually.
        Manual => "manual",
        /// Engine creates and cleans up run/task worktrees automatically.
        Managed => "managed",
    }
);

define_string_enum!(
    /// Persistence action configured in `save` / `save.post`.
    SaveAction,
    {
        /// No Git commit is created.
        None => "none",
        /// Create a scoped Git commit on the node's branch.
        Commit => "commit",
        /// Save a parentless scoped Git checkpoint.
        Snapshot => "snapshot",
    }
);

#[allow(clippy::derivable_impls)]
impl Default for SaveAction {
    fn default() -> Self {
        Self::None
    }
}

define_string_enum!(
    /// Gate submission decision passed to `acdd submit --action`.
    SubmitAction,
    {
        /// Accept the gate and advance downstream transitions.
        Pass => "pass",
        /// Reject the gate with structured findings and route to `fail:`.
        Reject => "reject",
    }
);

define_string_enum!(
    /// Final disposition recorded in `run_tombstones.terminal_status`.
    TerminalStatus,
    {
        /// Run closed cleanly through its terminal archive/handoff gate.
        Completed => "completed",
        /// Run was force-cleared before completion; never satisfies dependencies.
        Cleared => "cleared",
    }
);

/// Individual structured finding item required when rejecting a review gate.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct FindingItem {
    /// Finding severity classification.
    pub severity: FindingSeverity,
    /// Optional repository-relative path affected by the finding.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    /// Concrete defect description.
    pub message: String,
    /// Actionable remediation required before re-submission.
    pub remediation: String,
}

/// Validated non-empty identifier classifying a gate rejection finding (defaults to `"defect"`).
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, JsonSchema)]
#[serde(transparent)]
#[schemars(transparent)]
pub struct RejectionKind(String);

impl RejectionKind {
    /// Construct and validate a rejection kind (`^[A-Za-z0-9][A-Za-z0-9_-]{0,63}$`).
    pub fn new(raw: impl Into<String>) -> Result<Self, AcddError> {
        let s = raw.into();
        acdd_core::ids::validate_standard_ident(&s, "rejection_kind")
            .map_err(|err| AcddError::new(ErrorCode::WorkflowSchemaInvalid, err.to_string()))?;
        Ok(Self(s))
    }

    /// Return the default `"defect"` rejection kind.
    pub fn defect() -> Self {
        Self("defect".to_owned())
    }

    /// Return `"architectural_drift"` for tests and fixtures.
    #[cfg(any(test, feature = "test-support"))]
    pub fn architectural_drift() -> Self {
        Self("architectural_drift".to_owned())
    }

    /// Return the validated rejection kind as a string slice.
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl Default for RejectionKind {
    fn default() -> Self {
        Self::defect()
    }
}

impl fmt::Display for RejectionKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl FromStr for RejectionKind {
    type Err = AcddError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Self::new(s)
    }
}

impl<'de> Deserialize<'de> for RejectionKind {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        let raw = String::deserialize(deserializer)?;
        Self::new(raw).map_err(de::Error::custom)
    }
}

/// Structured findings payload required for `submit --action reject`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RejectionFindings {
    /// Classification of the rejection (defaults to `"defect"`).
    #[serde(default)]
    pub kind: RejectionKind,
    /// Concise summary of why the gate was rejected.
    pub summary: String,
    /// Optional blackboard message ID referencing the posted discussion/findings thread.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub blackboard_message_id: Option<i64>,
    /// One or more structured finding items.
    pub items: Vec<FindingItem>,
}

/// Per-contour review attestation inside `ReviewEvidence`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ReviewContourResult {
    /// Whether this contour applied to the reviewed diff/artifacts.
    pub applicable: bool,
    /// Concrete verification evidence (must be non-empty on `pass`).
    pub evidence: String,
}

/// Typed evidence payload required for `proof: review` submissions.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ReviewEvidence {
    /// Review outcome matching the submission action.
    pub decision: SubmitAction,
    /// Map keyed 1:1 by the gate's declared `contours`.
    pub contours: BTreeMap<String, ReviewContourResult>,
    /// Concise review summary.
    pub summary: String,
    /// Optional non-blocking notes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub notes: Option<String>,
}

/// Recorded outcome of a single `DomainProvider::run_check` invocation inside a trace.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct CheckResultRecord {
    /// Domain identifier (e.g. `"code"`, `"docs"`).
    pub domain: String,
    /// Check identifier within the domain (e.g. `"seam"`, `"links"`).
    pub check: String,
    /// Whether the check passed.
    pub passed: bool,
    /// Human-readable check summary.
    pub summary: String,
    /// Diagnostic lines when `passed == false`.
    #[serde(default)]
    pub diagnostics: Vec<String>,
    /// Optional live salt folded into `execution_digest`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub execution_digest_salt: Option<String>,
}
