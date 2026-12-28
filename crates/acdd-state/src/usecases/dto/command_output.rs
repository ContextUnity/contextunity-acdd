use crate::context::{BudgetStatus, ClaimResp};
use crate::runner::WaveExecutionReport;
use crate::types::{
    BlackboardRecord, CheckResultRecord, RunRecord, RunStatus, RunTombstoneRecord, SubmitAction,
    SubtaskRecord, TraceStatus,
};
use crate::workflow::GateDispatchInfo;
use acdd_core::contracts::ids::{CommitOid, NodeCursor, RunId};
use acdd_core::ports::DomainToolOutput;
use acdd_core::spec::DraftResp;
use acdd_core::spec::Receipt;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// Response payload returned by `StateCommand::Start`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct StartResp {
    /// Created `Run` record.
    pub run: RunRecord,
    /// Initial ready node cursors.
    pub ready_nodes: Vec<String>,
    /// Materialized spec path (`spec_path` or `.acdd/run/<run_id>/spec.md` when ephemeral).
    pub materialized_spec_path: Option<String>,
    /// Sequential coordinator dispatch plan across all executable workflow gates.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub gate_plan: Vec<GateDispatchInfo>,
}

/// Response payload returned by `StateCommand::Verify`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct VerifyResp {
    /// Run identifier.
    pub run_id: RunId,
    /// Verified node cursor.
    pub node_cursor: NodeCursor,
    /// Active claim revision.
    pub claim_revision: u32,
    /// Recorded trace status.
    pub trace_status: TraceStatus,
    /// Computed RFC-8785 SHA-256 execution digest.
    pub execution_digest: String,
    /// Process exit code if a command ran.
    pub exit_code: Option<i32>,
    /// Domain check outcomes recorded.
    pub check_results: Vec<CheckResultRecord>,
    /// Log path relative to `.acdd/run/<run_id>/`.
    pub log_relpath: String,
    /// Whether verification succeeded (`true` means trace is valid for `submit --action pass`).
    pub passed: bool,
    /// Live production net-LOC budget of a budget-enforced task gate after the run.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub budget: Option<BudgetStatus>,
    /// Non-fatal post-commit warnings (e.g., trace log append failure).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub warnings: Vec<String>,
}

/// Response payload returned by `StateCommand::Submit`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct SubmitResp {
    /// Run identifier.
    pub run_id: RunId,
    /// Submitted node cursor.
    pub node_cursor: NodeCursor,
    /// Applied submission action.
    pub action: SubmitAction,
    /// Updated node status after submission.
    pub new_node_status: crate::types::NodeStatus,
    /// Updated run status (`Completed` if terminal archive/handoff gate closed).
    pub run_status: RunStatus,
    /// Created/recovered commit OID if `save.post == commit`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub committed_oid: Option<CommitOid>,
    /// Receipt emitted if `receipt: true`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub receipt: Option<Receipt>,
    /// Archive path if archived.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub archive_path: Option<String>,
    /// Repository-relative path to the materialized gate report when `save.report` is set.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub report_path: Option<String>,
    /// Newly unblocked/ready node cursors.
    pub unblocked_nodes: Vec<String>,
    /// Non-fatal post-commit warnings (e.g., trace log append failure).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub warnings: Vec<String>,
}

/// Response payload returned by `StateCommand::ExtendScope`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ExtendScopeResp {
    /// Run identifier.
    pub run_id: RunId,
    /// Target node cursor.
    pub node_cursor: NodeCursor,
    /// New `contract_revision`.
    pub contract_revision: u32,
    /// Effective full admitted scope (`scope ∪ extended_scope`).
    pub admitted_scope: Vec<String>,
}

/// Response payload returned by `StateCommand::Reopen`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ReopenResp {
    /// Run identifier.
    pub run_id: RunId,
    /// Reopened node cursor.
    pub node_cursor: NodeCursor,
    /// Nodes transitioned or reset by the reopen operation.
    pub affected_nodes: Vec<String>,
}

/// Response payload returned by `StateCommand::Sync`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct SyncResp {
    /// Run identifier.
    pub run_id: RunId,
    /// Updated `spec_digest`.
    pub spec_digest: String,
    /// Whether `rebind_workflow` was applied.
    pub rebound_workflow: bool,
    /// Whether `rebind_base` was applied.
    #[serde(default)]
    pub rebound_base: bool,
    /// Updated `target_base_commit` when `rebind_base` was applied.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target_base_commit: Option<CommitOid>,
    /// Number of newly added nodes.
    pub added_nodes: usize,
    /// Number of updated/affected nodes.
    pub updated_nodes: usize,
}

/// Response payload returned by `StateCommand::Subtask`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct SubtaskResp {
    /// Updated subtask row.
    pub subtask: SubtaskRecord,
}

/// Response payload returned by `StateCommand::BlackboardPost`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct BlackboardPostResp {
    /// Persisted blackboard entry with assigned `id`.
    pub entry: BlackboardRecord,
}

/// Response payload returned by `StateCommand::Clear`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ClearResp {
    /// Recorded tombstone with `terminal_status = cleared`.
    pub tombstone: RunTombstoneRecord,
    /// Snapshot refs and worktrees cleaned up.
    pub cleaned_items: Vec<String>,
}

/// Response payload returned by `StateCommand::Run`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RunResp {
    /// Run identifier.
    pub run_id: RunId,
    /// Wave execution report.
    pub report: WaveExecutionReport,
}

/// Response payload returned by `StateCommand::CallPluginTool`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CallPluginToolResp {
    /// Qualified plugin tool name invoked.
    pub tool_name: String,
    /// Output emitted by the `DomainProvider`.
    pub output: DomainToolOutput,
}

/// Outcome of a checkpoint operation.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct SnapshotResp {
    /// Refs saved, restored, or deleted.
    pub refs: Vec<String>,
}

impl StateCommandOutput {
    /// Serialize the inner command payload directly to an untagged [`serde_json::Value`].
    pub fn into_untagged_json(self) -> serde_json::Result<serde_json::Value> {
        match self {
            Self::Start(resp) => serde_json::to_value(resp),
            Self::Draft(resp) => serde_json::to_value(resp),
            Self::Claim(resp) => serde_json::to_value(resp),
            Self::Verify(resp) => serde_json::to_value(resp),
            Self::Submit(resp) => serde_json::to_value(resp),
            Self::ExtendScope(resp) => serde_json::to_value(resp),
            Self::Reopen(resp) => serde_json::to_value(resp),
            Self::Sync(resp) => serde_json::to_value(resp),
            Self::Subtask(resp) => serde_json::to_value(resp),
            Self::BlackboardPost(resp) => serde_json::to_value(resp),
            Self::Clear(resp) => serde_json::to_value(resp),
            Self::Snapshot(resp) => serde_json::to_value(resp),
            Self::Run(resp) => serde_json::to_value(resp),
            Self::CallPluginTool(resp) => serde_json::to_value(resp),
        }
    }
}

/// Typed output returned by [`super::StateEngine::execute`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum StateCommandOutput {
    /// Output of `Start`.
    Start(Box<StartResp>),
    /// Output of `Draft`.
    Draft(DraftResp),
    /// Output of `Claim`.
    Claim(Box<ClaimResp>),
    /// Output of `Verify`.
    Verify(VerifyResp),
    /// Output of `Submit`.
    Submit(Box<SubmitResp>),
    /// Output of `ExtendScope`.
    ExtendScope(ExtendScopeResp),
    /// Output of `Reopen`.
    Reopen(ReopenResp),
    /// Output of `Sync`.
    Sync(SyncResp),
    /// Output of `Subtask`.
    Subtask(SubtaskResp),
    /// Output of `BlackboardPost`.
    BlackboardPost(BlackboardPostResp),
    /// Output of `Clear`.
    Clear(Box<ClearResp>),
    /// Output of `Snapshot`.
    Snapshot(SnapshotResp),
    /// Output of `Run`.
    Run(RunResp),
    /// Output of `CallPluginTool`.
    CallPluginTool(CallPluginToolResp),
}
