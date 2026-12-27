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

/// Worktree selector or boolean `create_worktree` flag for `start`.
#[derive(Debug, Clone, Deserialize, JsonSchema)]
#[serde(untagged)]
pub enum WorktreeInput {
    /// Create managed worktree (`start`).
    Flag(bool),
    /// Worktree path/name.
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

/// `acdd_state` actions.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum McpStateAction {
    Snapshot,
    Status,
    List,
    Show,
    Next,
    Observability,
    Context,
    Start,
    ExtendScope,
    Reopen,
    Sync,
    Subtask,
    Clear,
    Run,
    SwarmClaim,
    SwarmPulse,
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

/// `acdd_state` input.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct StateInput {
    /// State action.
    pub action: McpStateAction,
    /// save|restore|clear.
    pub snapshot_action: Option<acdd_state::usecases::SnapshotAction>,
    /// Clear all checkpoints.
    pub all: Option<bool>,
    /// Snapshot revision.
    pub rev: Option<u32>,
    /// Snapshot label.
    pub name: Option<String>,
    /// Age filter `<N><s|m|h|d|w>`.
    pub older_than: Option<String>,
    /// Delete snapshot refs.
    pub delete: Option<bool>,
    /// Run ID or name.
    pub run: Option<String>,
    /// Node cursor (`<gate>`, `<task_ref>`, `<task_ref>.<gate>`).
    pub node: Option<String>,
    /// Primary spec path/ID (`start`).
    pub spec_path: Option<String>,
    /// Spec paths/IDs (`start`).
    pub spec_paths: Option<Vec<String>>,
    /// Ephemeral goal text (`start`).
    pub goal: Option<String>,
    /// Run name (`start`).
    pub run_name: Option<RunName>,
    /// Workflow override (`start`).
    pub workflow: Option<String>,
    /// Initial scope globs (`start`).
    pub scope: Option<Vec<String>>,
    /// Target base branch/ref (`start`).
    pub target_base: Option<String>,
    /// Create managed worktree (`start`).
    pub create_worktree: Option<bool>,
    /// Force in_place isolation (`start`).
    pub in_place: Option<bool>,
    /// Explicit worktree path (`start`).
    pub worktree_path: Option<PathBuf>,
    /// Run inputs JSON (`start`).
    #[serde(default)]
    #[schemars(schema_with = "any_json_schema")]
    pub inputs: Option<Value>,
    /// Trigger event JSON (`start`).
    #[serde(default)]
    #[schemars(schema_with = "any_json_schema")]
    pub event: Option<Value>,
    /// Paths/globs to admit (`extend_scope`).
    pub paths: Option<Vec<String>>,
    /// Reason (`extend_scope`, `reopen`, `clear`).
    pub reason: Option<String>,
    /// Worker ID (`extend_scope`).
    pub worker_id: Option<WorkerId>,
    /// Cascade-stale dependents (`reopen`).
    pub cascade: Option<bool>,
    /// Rebind workflow (`sync`).
    pub rebind_workflow: Option<bool>,
    /// Rebind target_base_commit (`sync`).
    pub rebind_base: Option<bool>,
    /// Task ref (`subtask`, `snapshot`).
    pub task_ref: Option<TaskRef>,
    /// Subtask ref (`subtask`).
    pub subtask_ref: Option<SubtaskRef>,
    /// Status filter (`list`) or subtask status (`subtask`).
    pub status: Option<String>,
    #[schemars(skip)]
    pub subtask_status: Option<String>,
    /// Terminal evidence (`subtask`).
    pub evidence: Option<String>,
    /// Allow committing onto main/master (`run`).
    pub allow_main: Option<bool>,
    /// Force dirty worktree cleanup (`clear`).
    pub force: Option<bool>,
    /// Max concurrent jobs (`run`).
    pub jobs: Option<usize>,
    /// Dry-run waves (`run`).
    pub dry_run: Option<bool>,
    /// Workspace filter (`list`).
    pub workspace: Option<String>,
    /// Include tombstones (`list`).
    pub include_tombstones: Option<bool>,
    /// Page size (`list`, `next`).
    pub limit: Option<usize>,
    /// Page offset (`list`).
    pub offset: Option<usize>,
    /// Generation pin (`list`).
    pub generation: Option<u64>,
    /// Include Prometheus text (`observability`).
    pub include_prometheus: Option<bool>,
    /// Include run.profile_json (`show`).
    pub include_profile: Option<bool>,
    /// Gate artifact payload (`show`).
    pub artifact: Option<acdd_state::usecases::ArtifactSelector>,
    /// compact or full (`context`).
    pub detail: Option<acdd_core::response::Detail>,
    /// Container filter (`swarm_*`).
    pub container: Option<String>,
    /// Wait timeout seconds (`swarm_wait`).
    pub timeout_seconds: Option<u64>,
    /// Worktree path/name (or bool for `start`).
    pub worktree: Option<WorktreeInput>,
    /// markdown or json.
    #[serde(default)]
    #[schemars(schema_with = "output_format_schema")]
    pub format: Option<OutputFormat>,
}

/// `acdd_claim` input.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ClaimInput {
    /// Run ID or name.
    pub run: Option<String>,
    /// Node cursor (omit to auto-select next ready).
    pub node: Option<String>,
    /// Worker ID.
    pub worker_id: WorkerId,
    /// Force claim take-over.
    #[serde(default)]
    pub force: bool,
    /// Allow stealing remote claim.
    #[serde(default)]
    pub steal_remote: bool,
    /// Worktree path/name.
    pub worktree: Option<String>,
    /// compact or full.
    #[serde(default)]
    pub detail: Option<Detail>,
    /// markdown or json.
    #[serde(default)]
    #[schemars(schema_with = "output_format_schema")]
    pub format: Option<OutputFormat>,
}

/// `acdd_verify` input.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct VerifyInput {
    /// Run ID or name.
    pub run: Option<String>,
    /// Node cursor.
    pub node: String,
    /// Worker ID check.
    pub worker_id: Option<WorkerId>,
    /// `--test` filter target.
    pub test_target: Option<String>,
    /// Expected claim_revision.
    pub claim_revision: Option<u32>,
    /// Worktree path/name.
    pub worktree: Option<String>,
    /// markdown or json.
    #[serde(default)]
    #[schemars(schema_with = "output_format_schema")]
    pub format: Option<OutputFormat>,
}

/// `acdd_submit` input.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SubmitInput {
    /// Run ID or name.
    pub run: Option<String>,
    /// Node cursor.
    pub node: String,
    /// pass or reject.
    pub action: SubmitAction,
    /// Worker ID.
    pub worker_id: WorkerId,
    /// Expected claim_revision.
    pub claim_revision: Option<u32>,
    /// `--test` filter target.
    pub test_target: Option<String>,
    /// Rejection findings (required for reject).
    pub rejection_findings: Option<RejectionFindings>,
    /// Custom schema JSON evidence.
    #[serde(default)]
    #[schemars(schema_with = "any_json_schema")]
    pub custom_evidence: Option<Value>,
    /// Attested invariant IDs.
    #[serde(default)]
    pub verified_invariants: Vec<String>,
    /// Receipt summary.
    pub summary: Option<String>,
    /// Allow committing onto main/master.
    #[serde(default)]
    pub allow_main: bool,
    /// Worktree path/name.
    pub worktree: Option<String>,
    /// markdown or json.
    #[serde(default)]
    #[schemars(schema_with = "output_format_schema")]
    pub format: Option<OutputFormat>,
}

/// Blackboard action.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum McpBlackboardAction {
    Read,
    Post,
    Wait,
}

/// `acdd_blackboard` input.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct BlackboardInput {
    /// read|post|wait.
    pub action: McpBlackboardAction,
    /// Run ID or name.
    pub run: Option<String>,
    /// Source node cursor.
    pub node: Option<String>,
    /// Target node cursor.
    pub recipient_node: Option<String>,
    /// Subtask ref (`post`).
    pub subtask_ref: Option<SubtaskRef>,
    /// Gate label (`post`).
    pub gate: Option<String>,
    /// Author ID (`post`).
    pub author: Option<String>,
    /// draft|notes|findings|blockers|decisions|deferred.
    pub topic: Option<String>,
    /// open|acknowledged|resolved|carried_over (`read`).
    pub status: Option<String>,
    /// Message payload (`post`).
    pub payload: Option<String>,
    /// Page size (`read`).
    pub limit: Option<usize>,
    /// Page offset (`read`).
    pub offset: Option<usize>,
    /// Generation pin (`read`).
    pub generation: Option<u64>,
    /// Thread cursor (`read`, `wait`).
    pub thread_id: Option<String>,
    /// Return entries with `seq > since_seq`.
    pub since_seq: Option<i64>,
    /// `@mention` filter.
    pub recipient: Option<String>,
    /// Only `@mention` entries.
    pub mentions_only: Option<bool>,
    /// Wait timeout seconds (`wait`).
    pub timeout_seconds: Option<u64>,
    /// Worktree path/name.
    pub worktree: Option<String>,
    /// markdown or json.
    #[serde(default)]
    #[schemars(schema_with = "output_format_schema")]
    pub format: Option<OutputFormat>,
}
