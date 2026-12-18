//! Active-run state, claim/verify/submit, and blackboard MCP tool request schemas.

use crate::format::OutputFormat;
use acdd_core::contracts::ids::{RunName, SubtaskRef, TaskRef, WorkerId};
use acdd_core::response::Detail;
use acdd_state::types::{RejectionFindings, SubmitAction};
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::Value;
use std::path::PathBuf;

// An empty schema object accepts any JSON value and stays valid for MCP clients.
fn any_json_schema(_: &mut schemars::SchemaGenerator) -> schemars::Schema {
    serde_json::Map::new().into()
}

pub(super) fn output_format_schema(_: &mut schemars::SchemaGenerator) -> schemars::Schema {
    let mut schema = serde_json::Map::new();
    schema.insert("type".into(), Value::String("string".into()));
    schema.insert("enum".into(), serde_json::json!(["markdown", "json"]));
    schema.into()
}

/// Worktree routing selector or boolean `create_worktree` flag for `acdd_state(action: "start")`.
#[derive(Debug, Clone, Deserialize, JsonSchema)]
#[serde(untagged)]
pub enum WorktreeInput {
    /// Boolean flag used by `acdd_state(action: "start")` (`worktree: true` creates a managed run worktree).
    Flag(bool),
    /// Explicit worktree path or unique name selector (empty selects the server root).
    Selector(String),
}

impl WorktreeInput {
    pub(in crate::mcp::tools) fn as_selector(&self) -> Option<&str> {
        match self {
            Self::Flag(_) => None,
            Self::Selector(s) => Some(s.as_str()),
        }
    }

    pub(in crate::mcp::tools) fn as_flag(&self) -> Option<bool> {
        match self {
            Self::Flag(b) => Some(*b),
            Self::Selector(_) => None,
        }
    }
}

/// Supported active-run actions for the canonical `acdd_state` MCP tool.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum McpStateAction {
    /// Save, restore, or clear task checkpoints.
    Snapshot,
    /// Read-only status of the active run (`StateQuery::Status`).
    Status,
    /// Read-only paginated list of runs and tombstones (`StateQuery::List`).
    List,
    /// Read-only details for a run or specific node cursor (`StateQuery::Show`).
    Show,
    /// Read-only ready node cursors and topological execution waves (`StateQuery::Next`).
    Next,
    /// Read-only aggregate state observability metrics and Prometheus text (`StateQuery::Observability`).
    Observability,
    /// Read-only budgeted gate context refresh (`StateQuery::Context`).
    Context,
    /// Start a new `Run` from a spec file or ephemeral `--goal` (`StateCommand::Start`).
    Start,
    /// Extend a task's admitted write scope (`StateCommand::ExtendScope`).
    ExtendScope,
    /// Reopen a gate or task container (`StateCommand::Reopen`).
    Reopen,
    /// Synchronize spec edits and optional workflow rebind into an active `Run` (`StateCommand::Sync`).
    Sync,
    /// Update a subtask's status and mandatory terminal evidence (`StateCommand::Subtask`).
    Subtask,
    /// Clear/cancel an active `Run` into `run_tombstones` (`StateCommand::Clear`).
    Clear,
    /// Execute automated DAG waves (`StateCommand::Run`).
    Run,
    /// Atomically claim the next ready shard/gate (`swarm_claim`).
    SwarmClaim,
    /// Read-only `< 5 ms` operational swarm status pulse (`StateQuery::SwarmPulse`).
    SwarmPulse,
    /// Bounded wait until swarm/container settles or `timeout_seconds` expires (`StateQuery::SwarmWait`).
    SwarmWait,
}

impl McpStateAction {
    pub(in crate::mcp::tools) fn is_read_only(self) -> bool {
        matches!(
            self,
            Self::Status
                | Self::List
                | Self::Show
                | Self::Next
                | Self::Observability
                | Self::Context
                | Self::SwarmPulse
                | Self::SwarmWait
        )
    }
}

/// Canonical `acdd_state` MCP tool input covering 9 active-run `StateCommand` actions and 8 read-only `StateQuery` actions.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct StateInput {
    /// State action (`status`, `list`, `show`, `next`, `context`, `observability`, `start`, `extend_scope`, `reopen`, `sync`, `subtask`, `snapshot`, `clear`, `run`, `swarm_claim`, `swarm_pulse`, `swarm_wait`).
    pub action: McpStateAction,
    /// Snapshot operation: save, restore, or clear.
    pub snapshot_action: Option<acdd_state::usecases::SnapshotAction>,
    /// Clear all run checkpoints.
    pub all: Option<bool>,
    /// Snapshot revision.
    pub rev: Option<u32>,
    /// Standalone snapshot label.
    pub name: Option<String>,
    /// Delete refs older than `<N><s|m|h|d|w>`.
    pub older_than: Option<String>,
    /// When true, `snapshot` clears refs.
    pub delete: Option<bool>,
    /// Optional run ID or run name selector.
    pub run: Option<String>,
    /// Target node cursor (`<gate>`, `<task_ref>`, `<task_ref>.<gate>`).
    pub node: Option<String>,
    /// Path or ID of the primary spec (`start`; mutually exclusive with `goal`).
    pub spec_path: Option<String>,
    /// Ordered 0..N spec paths or IDs (`start`; mutually exclusive with `goal`).
    pub spec_paths: Option<Vec<String>>,
    /// Ephemeral goal text materializing `.acdd/run/<run_id>/spec.md` (`start`).
    pub goal: Option<String>,
    /// Optional explicit run name override (`start`).
    pub run_name: Option<RunName>,
    /// Optional workflow override (`start`).
    pub workflow: Option<String>,
    /// Optional initial scope globs for ephemeral `goal` runs (`start`).
    pub scope: Option<Vec<String>>,
    /// Target integration base branch/ref for worktree isolation runs (`start`).
    pub target_base: Option<String>,
    /// Create a managed run worktree under `.worktrees/<run_name>` (`start`).
    pub create_worktree: Option<bool>,
    /// Force `in_place` isolation for this run (`start`).
    pub in_place: Option<bool>,
    /// Explicit worktree path override (`start`).
    pub worktree_path: Option<PathBuf>,
    /// Optional structured run inputs JSON (`start`; `input.*` in `when:` / `swarm.over`).
    #[serde(default)]
    #[schemars(schema_with = "any_json_schema")]
    pub inputs: Option<Value>,
    /// Optional triggering event payload JSON (`start`; `event.*` in `when:`).
    #[serde(default)]
    #[schemars(schema_with = "any_json_schema")]
    pub event: Option<Value>,
    /// Additional repository-relative paths or globs to admit (`extend_scope`).
    pub paths: Option<Vec<String>>,
    /// Justification/cancellation reason (`extend_scope`, `reopen`, `clear`).
    pub reason: Option<String>,
    /// Optional worker identity check (`extend_scope`).
    pub worker_id: Option<WorkerId>,
    /// Cascade-stale downstream dependent tasks (`reopen`).
    pub cascade: Option<bool>,
    /// Rebind non-completed gates against the latest resolved workflow (`sync`).
    pub rebind_workflow: Option<bool>,
    /// Rebind `target_base_commit` to the current commit of `target_base` after rebasing the run branch (`sync`).
    pub rebind_base: Option<bool>,
    /// Target task reference (`subtask`, `snapshot`).
    pub task_ref: Option<TaskRef>,
    /// Target subtask reference (`subtask`).
    pub subtask_ref: Option<SubtaskRef>,
    /// Status filter (`list`: `active | completed | cancelled`) or new subtask status (`subtask`: `pending | in_progress | completed | cancelled`).
    pub status: Option<String>,
    /// Alias for `status` on `subtask`.
    pub subtask_status: Option<String>,
    /// Required non-empty evidence when `subtask` status is `completed` or `cancelled`.
    pub evidence: Option<String>,
    /// Explicitly permit committing/integrating onto `main` / `master` (`run`).
    pub allow_main: Option<bool>,
    /// Force cleanup of dirty managed worktrees (`clear`).
    pub force: Option<bool>,
    /// Maximum concurrent wave jobs (`run`).
    pub jobs: Option<usize>,
    /// Dry-run mode computing waves without mutating state (`run`).
    pub dry_run: Option<bool>,
    /// Optional workspace filter (`list`).
    pub workspace: Option<String>,
    /// Include closed `run_tombstones` (`list`).
    pub include_tombstones: Option<bool>,
    /// Page size (`1..=100`) (`list`, `next`).
    pub limit: Option<usize>,
    /// Zero-based page offset (`list`).
    pub offset: Option<usize>,
    /// Optional `runs.generation` pin for stable pagination (`list`).
    pub generation: Option<u64>,
    /// Include Prometheus 0.0.4 text output (`observability`).
    pub include_prometheus: Option<bool>,
    /// Include `run.profile_json` on node-level `show` (`false` by default to omit ~25 KiB bloat).
    pub include_profile: Option<bool>,
    /// Include parsed JSON payloads for persisted gate artifacts (`proof | findings | receipt | all`) on `show`.
    pub artifact: Option<acdd_state::usecases::ArtifactSelector>,
    /// Context detail budget (`compact` default <= 24 KiB, or `full` up to 48 KiB) on `context`.
    pub detail: Option<acdd_core::response::Detail>,
    /// Optional container cursor filter (`swarm_claim`, `swarm_pulse`, `swarm_wait`).
    pub container: Option<String>,
    /// Mandatory bounded wait timeout in seconds (`swarm_wait`, `> 0`).
    pub timeout_seconds: Option<u64>,
    /// Worktree routing selector (or boolean `true` on `action="start"` to create a managed worktree).
    pub worktree: Option<WorktreeInput>,
    /// Output format: markdown (default) or json.
    #[serde(default)]
    #[schemars(schema_with = "output_format_schema")]
    pub format: Option<OutputFormat>,
}

/// Canonical `acdd_claim` MCP tool input (`StateCommand::Claim`).
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ClaimInput {
    /// Optional run ID or run name selector.
    pub run: Option<String>,
    /// Target node cursor (`<gate>`, `<task_ref>`, `<task_ref>.<gate>`), or omit to auto-select the next ready node.
    pub node: Option<String>,
    /// Claiming worker identity.
    pub worker_id: WorkerId,
    /// Force take-over of an existing active claim.
    #[serde(default)]
    pub force: bool,
    /// Explicitly authorize stealing an active claim from another host/remote session.
    #[serde(default)]
    pub steal_remote: bool,
    /// Worktree selector.
    pub worktree: Option<String>,
    /// Context detail budget (`compact` default <= 24 KiB, or `full` up to 48 KiB).
    #[serde(default)]
    pub detail: Option<Detail>,
    /// Output format: markdown (default) or json.
    #[serde(default)]
    #[schemars(schema_with = "output_format_schema")]
    pub format: Option<OutputFormat>,
}

/// Canonical `acdd_verify` MCP tool input (`StateCommand::Verify`).
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct VerifyInput {
    /// Optional run ID or run name selector.
    pub run: Option<String>,
    /// Target node cursor (`<gate>`, `<task_ref>.<gate>`).
    pub node: String,
    /// Optional claiming worker identity check.
    pub worker_id: Option<WorkerId>,
    /// Optional `--test` filter target passed to `{test_filter}` and `code.seam`.
    pub test_target: Option<String>,
    /// Optional expected `claim_revision`.
    pub claim_revision: Option<u32>,
    /// Worktree selector.
    pub worktree: Option<String>,
    /// Output format: markdown (default) or json.
    #[serde(default)]
    #[schemars(schema_with = "output_format_schema")]
    pub format: Option<OutputFormat>,
}

/// Canonical `acdd_submit` MCP tool input (`StateCommand::Submit`).
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SubmitInput {
    /// Optional run ID or run name selector.
    pub run: Option<String>,
    /// Target node cursor (`<gate>`, `<task_ref>.<gate>`).
    pub node: String,
    /// Submission action (`pass` or `reject`).
    pub action: SubmitAction,
    /// Submitting worker identity.
    pub worker_id: WorkerId,
    /// Optional expected `claim_revision`.
    pub claim_revision: Option<u32>,
    /// Optional `--test` target forwarded to scoped verification contracts (`submit` requires a prior fresh `verify` trace on `command:`/`call:`/`checks:` gates).
    pub test_target: Option<String>,
    /// Structured rejection findings required for `action: "reject"` (supports optional `kind` defaulting to `"defect"`).
    pub rejection_findings: Option<RejectionFindings>,
    /// Custom schema JSON evidence (`proof: blueprint`, `proof: review`, or custom `proofs:` schema).
    #[serde(default)]
    #[schemars(schema_with = "any_json_schema")]
    pub custom_evidence: Option<Value>,
    /// Verified invariant identifiers attested by this submission.
    #[serde(default)]
    pub verified_invariants: Vec<String>,
    /// Optional human-readable summary for receipt rollups.
    pub summary: Option<String>,
    /// Explicitly permit committing onto `main` / `master`.
    #[serde(default)]
    pub allow_main: bool,
    /// Worktree selector.
    pub worktree: Option<String>,
    /// Output format: markdown (default) or json.
    #[serde(default)]
    #[schemars(schema_with = "output_format_schema")]
    pub format: Option<OutputFormat>,
}

/// Blackboard operation (`read`, `post`, or `wait`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum McpBlackboardAction {
    /// Read paginated blackboard entries over `StateQueryEngine` (`SQLITE_OPEN_READ_ONLY`).
    Read,
    /// Post a new message to the run blackboard (`StateCommand::BlackboardPost`).
    Post,
    /// Zero-token bounded wait for matching blackboard entries (`StateQuery::BlackboardWait`).
    Wait,
}

/// Canonical `acdd_blackboard` MCP tool input (`StateQuery::BlackboardRead` + `StateCommand::BlackboardPost` + `StateQuery::BlackboardWait`).
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct BlackboardInput {
    /// Blackboard action (`read`, `post`, or `wait`).
    pub action: McpBlackboardAction,
    /// Optional run ID or run name selector.
    pub run: Option<String>,
    /// Optional source node cursor filter (`read`) or source node (`post`).
    pub node: Option<String>,
    /// Optional target recipient node cursor (`read` filter or `post` target).
    pub recipient_node: Option<String>,
    /// Optional subtask reference (`post`).
    pub subtask_ref: Option<SubtaskRef>,
    /// Optional gate label (`post`).
    pub gate: Option<String>,
    /// Author identity (`post`; defaults to `"mcp"` when omitted).
    pub author: Option<String>,
    /// Topic (`draft | notes | findings | blockers | decisions | deferred`; required for `post`, optional filter for `read`).
    pub topic: Option<String>,
    /// Optional status filter for `read` (`open | acknowledged | resolved | carried_over`).
    pub status: Option<String>,
    /// Message text or JSON payload (required for `post`).
    pub payload: Option<String>,
    /// Page size (`1..=100`, default `50`) for `read`.
    pub limit: Option<usize>,
    /// Zero-based page offset for `read`.
    pub offset: Option<usize>,
    /// Optional `runs.generation` pin for stable `read` pagination.
    pub generation: Option<u64>,
    /// Optional container thread cursor (`thread_id`) for `read` or `wait`.
    pub thread_id: Option<String>,
    /// Return entries strictly newer than this monotonic sequence number (`seq > since_seq`).
    pub since_seq: Option<i64>,
    /// Optional `@mention` recipient filter (`@worker-a`, `@coordinator`, `@agent:<name>`, `@all`).
    pub recipient: Option<String>,
    /// Filter exclusively to matching `@mention` entries (defaults to `true` on `wait`, `false` on `read`).
    pub mentions_only: Option<bool>,
    /// Mandatory bounded wait timeout in seconds for `wait` (`> 0`).
    pub timeout_seconds: Option<u64>,
    /// Worktree selector.
    pub worktree: Option<String>,
    /// Output format: markdown (default) or json.
    #[serde(default)]
    #[schemars(schema_with = "output_format_schema")]
    pub format: Option<OutputFormat>,
}
