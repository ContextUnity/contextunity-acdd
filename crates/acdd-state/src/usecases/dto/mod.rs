//! Strictly-typed Request/Response DTOs and command/query enums for `StateEngine` and `StateQueryEngine`.

mod command_output;
mod query;
mod query_output;
pub use command_output::*;
pub use query::*;
pub use query_output::*;

use crate::types::{BlackboardTopic, RejectionFindings, SubmitAction};
use acdd_core::contracts::ids::{RunName, SubtaskRef, TaskRef, WorkerId};
use acdd_core::spec::SubtaskStatus;
pub use acdd_core::spec::{
    DraftReq, DraftResp, RoadmapDepEntry, RoadmapReq, RoadmapResp, RoadmapSpecEntry,
    RoadmapTaskEntry, RoadmapWave, ValidateDiagnostic, ValidateResp,
};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::path::PathBuf;

/// Request payload for starting a new `Run` from a spec file or ephemeral `--goal`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct StartReq {
    /// Path or spec ID of the primary spec (mutually exclusive with `goal`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub spec_path: Option<String>,
    /// Ordered 0..N spec paths or IDs (`specs[0]` primary, `specs[1..]` attached secondary specs).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub spec_paths: Vec<String>,
    /// Ephemeral goal text materializing `.acdd/run/<run_id>/spec.md` (`is_ephemeral = true`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub goal: Option<String>,
    /// Optional explicit run name override.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub run_name: Option<RunName>,
    /// Optional workflow override (`base | code | documentation | <path>`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub workflow: Option<String>,
    /// Optional initial scope globs (used for `--goal` ephemeral runs).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub scope: Vec<String>,
    /// Target base branch/ref for worktree isolation runs.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target_base: Option<String>,
    /// Create a managed run worktree under `.worktrees/<run_name>`.
    #[serde(default)]
    pub worktree: bool,
    /// Force `in_place` isolation for this run.
    #[serde(default)]
    pub in_place: bool,
    /// Explicit worktree path override.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub worktree_path: Option<PathBuf>,
    /// Optional structured run inputs JSON (`input.*` in `when:` / `swarm.over` and `ClaimResp.inputs`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub inputs: Option<serde_json::Value>,
    /// Optional triggering event payload JSON (`event.*` in `when:`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub event: Option<serde_json::Value>,
}

impl StartReq {
    /// Moves the run `inputs` and triggering `event` payloads out of the request.
    pub fn take_payloads(&mut self) -> (Option<serde_json::Value>, Option<serde_json::Value>) {
        (self.inputs.take(), self.event.take())
    }
}

/// Request payload for claiming or re-claiming a ready/active node.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ClaimReq {
    /// Optional run ID or name selector.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub run: Option<String>,
    /// Target node cursor (`<gate>`, `<task_ref>`, `<task_ref>.<gate>`, or `None` to auto-select next ready node).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub node: Option<String>,
    /// Claiming worker identity.
    pub worker_id: WorkerId,
    /// Optional explicit session fingerprint override.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session_fingerprint: Option<String>,
    /// Force take-over of an existing active claim.
    #[serde(default)]
    pub force: bool,
    /// Explicitly authorize stealing an active claim from another host/remote session.
    #[serde(default)]
    pub steal_remote: bool,
    /// Explicit worktree path override.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub worktree: Option<PathBuf>,
    /// Context detail budget (`compact` = 24 KiB default, `full` = 48 KiB).
    #[serde(default)]
    pub detail: acdd_core::response::Detail,
}

/// Request payload for container-scoped swarm claim (`swarm claim`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SwarmClaimReq {
    /// Core claim parameters (`run`, `node`, `worker_id`, `force`, `worktree`, `detail`).
    #[serde(flatten)]
    pub claim: ClaimReq,
    /// Optional container cursor to scope ready-gate selection inside CAS retry.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub container: Option<String>,
}

/// Request payload for running gate verification (`command`, `call`, `checks`, scope barrier).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct VerifyReq {
    /// Optional run ID or name selector.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub run: Option<String>,
    /// Target node cursor.
    pub node: String,
    /// Optional claiming worker identity check.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub worker_id: Option<WorkerId>,
    /// Optional `--test` filter target.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub test_target: Option<String>,
    /// Optional expected `claim_revision`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub claim_revision: Option<u32>,
    /// Explicit worktree path override.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub worktree: Option<PathBuf>,
}

/// Request payload for submitting a gate decision (`pass` or `reject`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SubmitReq {
    /// Optional run ID or name selector.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub run: Option<String>,
    /// Target node cursor.
    pub node: String,
    /// Submission action (`pass` or `reject`).
    pub action: SubmitAction,
    /// Submitting worker identity.
    pub worker_id: WorkerId,
    /// Optional expected `claim_revision`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub claim_revision: Option<u32>,
    /// Optional `--test` target forwarded if `submit` auto-triggers `verify`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub test_target: Option<String>,
    /// Structured rejection findings required for `action == Reject`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rejection_findings: Option<RejectionFindings>,
    /// Custom schema JSON evidence (`proof: blueprint`, `proof: review`, or custom `proofs:` schema).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub custom_evidence: Option<Value>,
    /// Verified invariant identifiers attested by this submission.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub verified_invariants: Vec<String>,
    /// Optional human-readable summary for receipt rollups.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub summary: Option<String>,
    /// Explicitly permit committing onto `main` / `master`.
    #[serde(default)]
    pub allow_main: bool,
    /// Explicit worktree path override.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub worktree: Option<PathBuf>,
}

/// Request payload for extending a task's admitted write scope (`extend_scope`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ExtendScopeReq {
    /// Optional run ID or name selector.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub run: Option<String>,
    /// Target task or task-gate cursor.
    pub node: String,
    /// Additional repository-relative paths or globs to admit.
    pub paths: Vec<String>,
    /// Non-empty justification for the scope extension.
    pub reason: String,
    /// Optional worker identity check.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub worker_id: Option<WorkerId>,
}

/// Request payload for reopening a gate or task container (`reopen`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ReopenReq {
    /// Optional run ID or name selector.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub run: Option<String>,
    /// Target gate or task container cursor.
    pub node: String,
    /// Cascade-stale `in_progress`/`completed` downstream dependent tasks.
    #[serde(default)]
    pub cascade: bool,
    /// Optional operator reason recorded on the blackboard.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
}

/// Request payload for synchronizing spec edits (and optional workflow rebind) into an active `Run`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SyncReq {
    /// Optional run ID or name selector.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub run: Option<String>,
    /// Rebind non-completed gates against the latest resolved workflow (`--rebind-workflow`).
    #[serde(default)]
    pub rebind_workflow: bool,
    /// Rebind `runs.target_base_commit` to the current commit of `runs.target_base` after rebasing the run branch (`--rebind-base`).
    #[serde(default)]
    pub rebind_base: bool,
}

/// Request payload for updating a subtask status and mandatory terminal evidence.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SubtaskReq {
    /// Optional run ID or name selector.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub run: Option<String>,
    /// Owning task reference.
    pub task_ref: TaskRef,
    /// Target subtask reference.
    pub subtask_ref: SubtaskRef,
    /// New subtask status (`pending`, `in_progress`, `completed`, `cancelled`).
    pub status: SubtaskStatus,
    /// Required non-empty evidence when `status` is `completed` or `cancelled`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub evidence: Option<String>,
}

/// Request payload for posting a message to the run blackboard (`blackboard post`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct BlackboardPostReq {
    /// Optional run ID or name selector.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub run: Option<String>,
    /// Optional source node cursor.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub node: Option<String>,
    /// Optional target recipient node cursor.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub recipient_node: Option<String>,
    /// Optional subtask reference.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub subtask_ref: Option<SubtaskRef>,
    /// Optional gate label.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gate: Option<String>,
    /// Author identity.
    pub author: String,
    /// Blackboard topic (`draft | notes | findings | blockers | decisions | deferred`).
    pub topic: BlackboardTopic,
    /// Message text or JSON payload.
    pub payload: String,
}

/// Request payload for clearing/cancelling an active `Run` (`acdd clear`).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ClearReq {
    /// Optional run ID or name selector.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub run: Option<String>,
    /// Optional cancellation reason recorded in the tombstone.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    /// Force cleanup of dirty managed worktrees.
    #[serde(default)]
    pub force: bool,
    /// Purge an already-cleared tombstone (`terminal_status = 'cleared'`) instead of clearing an active run.
    #[serde(default)]
    pub purge: bool,
}

/// Request payload for automated wave orchestration (`acdd run`).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RunReq {
    /// Optional run ID or name selector.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub run: Option<String>,
    /// Maximum concurrent wave jobs (`--jobs N`; clamped to `1` for `in_place`).
    #[serde(default)]
    pub jobs: Option<usize>,
    /// Explicitly permit commits/integration onto `main` / `master`.
    #[serde(default)]
    pub allow_main: bool,
    /// Dry-run mode computing waves without mutating state.
    #[serde(default)]
    pub dry_run: bool,
}

/// Request payload for invoking an external `DomainProvider` plugin tool (`acdd tool <domain>_<name>`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct CallPluginToolReq {
    /// Full plugin tool name (`<domain>_<name>`).
    pub tool_name: String,
    /// JSON arguments validated against `DomainToolDef.input_schema`.
    #[serde(default)]
    pub args: Value,
    /// Optional active run selector.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub run: Option<String>,
    /// Optional active node cursor.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub node: Option<String>,
    /// Optional target worktree override.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub worktree: Option<PathBuf>,
}

/// Snapshot operation on an active run.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum SnapshotAction {
    /// Capture the task's current files.
    Save,
    /// Restore a task checkpoint.
    Restore,
    /// Delete checkpoint refs.
    Clear,
    /// List checkpoint refs.
    List,
}

/// Request for an active run's task checkpoints.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SnapshotReq {
    /// Optional active run ID or name.
    pub run: Option<String>,
    /// Operation to execute.
    pub action: SnapshotAction,
    /// Task to address for task-scoped operations.
    pub task_ref: Option<TaskRef>,
    /// Clear all checkpoints belonging to the run.
    #[serde(default)]
    pub all: bool,
    /// Override the save revision or select an exact restore / delete revision.
    pub revision: Option<u32>,
    /// Standalone label under `refs/acdd/snapshots/_adhoc/<name>/`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// Git worktree that owns the snapshot refs and file restore.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub worktree: Option<PathBuf>,
    /// Delete refs older than `<N><s|m|h|d|w>`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub older_than: Option<String>,
}

/// Mutating and plugin commands executed by [`super::StateEngine`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub enum StateCommand {
    /// Start a new `Run` from a spec file or ephemeral `--goal`.
    Start(StartReq),
    /// Draft a sequentially numbered spec document in a configured collection.
    Draft(DraftReq),
    /// Claim or re-claim a ready/active node.
    Claim(ClaimReq),
    /// Atomically claim the next ready shard/gate (optionally scoped to `container`).
    SwarmClaim(SwarmClaimReq),
    /// Execute gate verification (`command`, `call`, `checks`, scope barrier).
    Verify(VerifyReq),
    /// Submit `pass` or `reject` for a claimed node.
    Submit(Box<SubmitReq>),
    /// Extend a task's admitted write scope.
    ExtendScope(ExtendScopeReq),
    /// Reopen a gate or task container (with optional `--cascade`).
    Reopen(ReopenReq),
    /// Synchronize spec edits (and optional `--rebind-workflow`) into an active `Run`.
    Sync(SyncReq),
    /// Update a task's subtask status and terminal evidence.
    Subtask(SubtaskReq),
    /// Post a message to the run blackboard.
    BlackboardPost(BlackboardPostReq),
    /// Clear/cancel an active `Run` into `run_tombstones(terminal_status = 'cleared')`.
    Clear(ClearReq),
    /// Save, restore, or clear task checkpoints.
    Snapshot(SnapshotReq),
    /// Execute automated DAG waves (`acdd run`).
    Run(RunReq),
    /// Invoke an external `DomainProvider` plugin tool (`<domain>_<name>`).
    CallPluginTool(CallPluginToolReq),
}
