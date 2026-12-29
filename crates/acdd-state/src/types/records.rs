//! Persisted SQLite row models and hydrated run snapshot types.

use super::enums::{
    ArtifactKind, BlackboardStatus, BlackboardTopic, CheckResultRecord, ClaimOutcome,
    IsolationMode, NodeKind, NodeStatus, RunStatus, TerminalStatus, TraceStatus,
};
use acdd_core::contracts::ids::{
    CommitOid, DepTaskTarget, RunId, RunName, SubtaskRef, TaskRef, TreeOid, WorkerId,
};
use acdd_core::platform::telemetry::{SpanId, TraceId};
use acdd_core::spec::{ExtendedScopeEntry, InvariantsState, SubtaskStatus};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// Compact metadata summary for a single named item inside an attached specification.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct AttachedSpecItemSummary {
    /// Singular Markdown heading token (`### <item>: <ref>`).
    pub item: String,
    /// Unique item reference within the attached spec.
    pub item_ref: String,
    /// Lifecycle status string (`planned`, `active`, `completed`, `cancelled`).
    pub status: String,
}

/// Snapshot of a primary or attached secondary specification bound to a `RunRecord`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct AttachedSpecRecord {
    /// Specification ID (e.g. `AC-006`, `RES-001`, `MEM-001`).
    pub spec_id: acdd_core::contracts::ids::SpecId,
    /// Specification type selector (resolved `spec:` or collection/doc type).
    pub spec_type: String,
    /// Owning collection key (`specs:` registry key), if matched.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub collection: Option<String>,
    /// Normalized workspace-relative path to the specification file.
    pub path: String,
    /// Human-readable specification title.
    pub title: String,
    /// Lowercase hex SHA-256 digest of the specification bytes.
    pub digest: String,
    /// Compact schema-backed frontmatter field summaries (`SpecDocument.fields`).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub fields: BTreeMap<String, String>,
    /// Named non-task items (`items` collections) declared in the attached spec.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub items: BTreeMap<String, Vec<AttachedSpecItemSummary>>,
}

/// Row representation for the `runs` table.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct RunRecord {
    /// Immutable run identifier.
    pub run_id: RunId,
    /// Unique human-readable run name within `workspace`.
    pub run_name: RunName,
    /// Spec collection name (`milestones`, `plans`, etc.) or `None` for ephemeral runs.
    pub collection: Option<String>,
    /// Canonical primary workspace path.
    pub workspace: String,
    /// Resolved workflow identifier.
    pub profile_id: acdd_core::contracts::ids::ProfileId,
    /// Canonical resolved `ResolvedWorkflow` JSON snapshot (omitted in compact node `show` responses unless requested).
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub profile_json: String,
    /// Relative path to source spec file (`None` when `is_ephemeral == true`).
    pub spec_path: Option<String>,
    /// Source spec ID (e.g. `AC-005`) preserved without truncation.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub spec_id: Option<acdd_core::contracts::ids::SpecId>,
    /// SHA-256 digest of the source spec content.
    pub spec_digest: String,
    /// Attached primary/secondary specifications bound to this run (`attached_specs_json`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub attached_specs: Vec<AttachedSpecRecord>,
    /// Whether this run was created ephemerally via `--goal`.
    pub is_ephemeral: bool,
    /// Run-level isolation mode (`in_place` or `worktree`).
    pub isolation: IsolationMode,
    /// Target integration base branch/ref name.
    pub target_base: Option<String>,
    /// Target integration base commit OID captured at run start.
    pub target_base_commit: Option<CommitOid>,
    /// Run branch name when using worktree isolation.
    pub branch: Option<String>,
    /// Run worktree path when active.
    pub worktree: Option<String>,
    /// Root W3C 32-hex trace ID for this run.
    pub trace_id: TraceId,
    /// Current run lifecycle status.
    pub status: RunStatus,
    /// Cancellation reason when `status == Cancelled`.
    pub cancellation_reason: Option<String>,
    /// Number of root-level fail-route cycles executed so far.
    pub root_cycle_count: u32,
    /// Optimistic concurrency generation counter (`>= 1`).
    pub generation: u64,
    /// UTC ISO-8601 timestamp when the run was created.
    pub created_at: String,
    /// UTC ISO-8601 timestamp when the run completed/cancelled.
    pub completed_at: Option<String>,
}

/// Row representation for the `gate_nodes` table.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct GateNodeRecord {
    /// Owning run identifier.
    pub run_id: RunId,
    /// Canonical node ID (`root:<g>`, `tasks#<idx>`, `task:<t>`, `task:<t>:<g>`).
    pub node_id: acdd_core::contracts::ids::NodeId,
    /// Parent node ID (`None` for top-level root nodes/containers).
    pub parent_id: Option<acdd_core::contracts::ids::NodeId>,
    /// Structural node kind.
    pub kind: NodeKind,
    /// Owning task/shard reference (`None` for root nodes, `Some(task_ref)` inside a task/swarm shard).
    pub task_ref: Option<TaskRef>,
    /// Gate identifier (`"__task__"` for shard-root container, block key for other nodes).
    pub gate_id: acdd_core::contracts::ids::NodeGateId,
    /// Deterministic topological/declaration sequence order.
    pub seq_order: u32,
    /// Current node status.
    pub status: NodeStatus,
    /// Optimistic concurrency node version (`>= 1`).
    pub node_version: u64,
    /// Effective isolation mode for this node.
    pub isolation: IsolationMode,
    /// Rejection/failure attempt counter.
    pub attempt: u32,
    /// Container fail-route cycle counter.
    pub cycle_count: u32,
    /// Maximum attempts/cycles allowed before transitioning to `Escalated`.
    pub max_attempts: u32,
    /// Monotonic claim revision (`0` if never claimed).
    pub claim_revision: u32,
    /// Monotonic contract/scope revision (`>= 1`).
    pub contract_revision: u32,
    /// Active or last claiming worker ID.
    pub worker_id: Option<WorkerId>,
    /// Active or last claiming session fingerprint (`host_id:pid:start_time`).
    pub session_fingerprint: Option<String>,
    /// Branch associated with this node/task worktree.
    pub branch: Option<String>,
    /// Worktree directory associated with this node/task.
    pub worktree: Option<String>,
    /// Baseline commit OID for scope diffing and scoped commits.
    pub baseline_commit: Option<CommitOid>,
    /// Candidate tree OID captured when claimed.
    pub claim_tree: Option<TreeOid>,
    /// Candidate tree OID captured when accepted.
    pub accepted_tree: Option<TreeOid>,
    /// Canonical `GateDef` digest at the time the node was accepted.
    pub accepted_definition_digest: Option<String>,
    /// Effective tags for `when:` evaluation.
    pub tags: Vec<String>,
    /// Applicable and verified invariants.
    pub invariants: InvariantsState,
    /// Declared write/candidate scope globs/paths.
    pub scope: Vec<String>,
    /// Approved scope extensions with reasons.
    pub extended_scope: Vec<ExtendedScopeEntry>,
    /// Active W3C 16-hex span ID for the current claim.
    pub active_span_id: Option<SpanId>,
    /// Last agent session ID recorded for reuse policy evaluation.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_session_id: Option<acdd_core::contracts::ids::SessionId>,
    /// Number of times the current agent session has been reused.
    #[serde(default)]
    pub reuse_count: u32,
    /// Input token count from the previous agent runner invocation (if available).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_context_tokens: Option<u64>,
}

impl GateNodeRecord {
    /// Assigns the deterministic sequence order.
    pub(crate) fn set_seq_order(&mut self, seq_order: u32) {
        self.seq_order = seq_order;
    }

    /// Return `true` when this node is a materialized shard-root container (`task:<task_ref>`).
    pub fn is_shard_root(&self) -> bool {
        self.kind == NodeKind::Container
            && self.task_ref.is_some()
            && self.gate_id.as_str() == acdd_core::contracts::ids::NodeGateId::TASK_CONTAINER
    }

    /// Claim-time tree OID as a string unless it is the all-zero placeholder.
    pub fn claim_tree_ref(&self) -> Option<String> {
        CandidateTree::from_tree_oid(self.claim_tree.as_ref())
            .as_tree_oid()
            .map(ToString::to_string)
    }
    /// Marks this node `Completed`.
    pub fn complete(&mut self) {
        self.status = NodeStatus::Completed;
    }
}

/// Row representation for the `task_dependencies` table.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct TaskDependencyRecord {
    /// Owning run identifier.
    pub run_id: RunId,
    /// Dependent task reference inside `run_id`.
    pub task_ref: TaskRef,
    /// Target workspace path/alias of the prerequisite task.
    pub depends_on_workspace: String,
    /// Prerequisite run identifier.
    pub depends_on_run_id: RunId,
    /// Prerequisite task target (`WholeSpec` for whole-spec dependencies).
    pub depends_on_ref: DepTaskTarget,
    /// Whether this dependency edge has been satisfied (`completed`).
    pub satisfied: bool,
}

/// Row representation for the `subtasks` table.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct SubtaskRecord {
    /// Owning run identifier.
    pub run_id: RunId,
    /// Owning task container `node_id` (`task:<task_ref>`).
    pub node_id: acdd_core::contracts::ids::NodeId,
    /// Subtask identifier within the task.
    pub subtask_ref: SubtaskRef,
    /// Declaration order index.
    pub seq_order: u32,
    /// Human-readable subtask title.
    pub title: String,
    /// Subtask lifecycle status.
    pub status: SubtaskStatus,
    /// Required non-empty completion/cancellation evidence.
    pub evidence: Option<String>,
    /// UTC ISO-8601 update timestamp.
    pub updated_at: String,
}

/// Row representation for the `gate_claims` table.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct GateClaimRecord {
    /// Surrogate database primary key (`None` before insertion).
    pub claim_id: Option<i64>,
    /// Owning run identifier.
    pub run_id: RunId,
    /// Claimed node ID.
    pub node_id: acdd_core::contracts::ids::NodeId,
    /// Claim revision (`>= 1`).
    pub claim_revision: u32,
    /// Claiming worker identity.
    pub worker_id: WorkerId,
    /// Claiming session fingerprint (`host_id:pid:start_time`).
    pub session_fingerprint: Option<String>,
    /// Worktree path where the claim executes.
    pub worktree: String,
    /// W3C 16-hex span ID created for this claim.
    pub span_id: SpanId,
    /// Candidate tree OID captured at claim admission.
    pub claim_tree: TreeOid,
    /// UTC ISO-8601 claim start timestamp.
    pub claimed_at: String,
    /// UTC ISO-8601 claim end timestamp (`None` while `outcome == Active`).
    pub ended_at: Option<String>,
    /// Current claim outcome.
    pub outcome: ClaimOutcome,
}

/// Row representation for the `gate_traces` table.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct GateTraceRecord {
    /// Surrogate database primary key (`None` before insertion).
    pub trace_row_id: Option<i64>,
    /// Owning run identifier.
    pub run_id: RunId,
    /// Target node ID.
    pub node_id: acdd_core::contracts::ids::NodeId,
    /// Claim revision under which this trace ran (`>= 1`).
    pub claim_revision: u32,
    /// Contract revision under which this trace ran (`>= 1`).
    pub contract_revision: u32,
    /// RFC-8785 SHA-256 execution fingerprint.
    pub execution_digest: String,
    /// Idempotency key for mutating `call:` actions.
    pub idempotency_key: Option<String>,
    /// Configured command slot ID if a command ran.
    pub command_id: Option<acdd_core::contracts::ids::CommandId>,
    /// Rendered command line executed (if any).
    pub command_line: Option<String>,
    /// Domain action identifier `<domain>.<action>` if `call:` ran.
    pub action_id: Option<acdd_core::contracts::ids::ActionId>,
    /// Optional `--test` target passed to verification.
    pub test_target: Option<String>,
    /// Trace execution status.
    pub status: TraceStatus,
    /// Process exit code if a command ran.
    pub exit_code: Option<i32>,
    /// Names of individual passing tests observed.
    pub passed_tests: Vec<String>,
    /// Names of individual failing tests observed.
    pub failed_tests: Vec<String>,
    /// Domain check results observed during this trace.
    pub check_results: Vec<CheckResultRecord>,
    /// Candidate tree OID before command/check execution.
    pub candidate_tree_before: TreeOid,
    /// Candidate tree OID after execution (`None` while `status == Running`).
    pub candidate_tree_after: Option<TreeOid>,
    /// Relative log path inside `.acdd/run/<run_id>/`.
    pub log_relpath: String,
    /// UTC ISO-8601 start timestamp.
    pub started_at: String,
    /// UTC ISO-8601 finish timestamp (`None` while `status == Running`).
    pub finished_at: Option<String>,
}

/// Row representation for the `gate_artifacts` table.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct GateArtifactRecord {
    /// Owning run identifier.
    pub run_id: RunId,
    /// Target node ID.
    pub node_id: acdd_core::contracts::ids::NodeId,
    /// Claim revision associated with the artifact (`>= 0`).
    pub claim_revision: u32,
    /// Artifact category.
    pub kind: ArtifactKind,
    /// Canonical JSON payload string.
    pub payload_json: String,
    /// Optional Git commit OID.
    pub snapshot_commit: Option<CommitOid>,
    /// UTC ISO-8601 creation timestamp.
    pub created_at: String,
}

impl GateArtifactRecord {
    /// Replaces the serialized JSON payload of this artifact.
    pub fn replace_payload_json(&mut self, payload_json: String) {
        self.payload_json = payload_json;
    }
}

/// Row representation for the `blackboard` table.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct BlackboardRecord {
    /// Surrogate database primary key (`None` before insertion).
    pub id: Option<i64>,
    /// Owning run identifier.
    pub run_id: RunId,
    /// Optional source node ID.
    pub node_id: Option<acdd_core::contracts::ids::NodeId>,
    /// Optional targeted recipient node ID.
    pub recipient_node_id: Option<acdd_core::contracts::ids::NodeId>,
    /// Optional subtask reference.
    pub subtask_ref: Option<SubtaskRef>,
    /// Optional gate cursor/label.
    pub gate: Option<String>,
    /// Author identifier (`worker_id` or role/user).
    pub author: String,
    /// Blackboard topic category.
    pub topic: BlackboardTopic,
    /// Blackboard item status.
    pub status: BlackboardStatus,
    /// Message text or JSON payload.
    pub payload: String,
    /// UTC ISO-8601 creation timestamp.
    pub created_at: String,
    #[doc = "Parsed `@mention` recipients."]
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub mentions: Vec<String>,
    #[doc = "Optional enclosing container cursor (`thread_id`)."]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thread_id: Option<acdd_core::contracts::ids::ThreadId>,
    #[doc = "Monotonic per-run sequence number."]
    #[serde(default)]
    pub seq: i64,
}

/// Explicit candidate tree state distinguishing state-only placeholders from real Git trees.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub enum CandidateTree {
    /// No real Git candidate tree (state-only or all-zero placeholder).
    StateOnly,
    /// Real Git candidate tree OID.
    Tree(TreeOid),
}

impl CandidateTree {
    /// Classify an optional [`TreeOid`]; `None` or all-zero placeholders map to [`Self::StateOnly`].
    pub fn from_tree_oid(tree: Option<&TreeOid>) -> Self {
        match tree {
            Some(t) if !t.as_str().bytes().all(|b| b == b'0') => Self::Tree(t.clone()),
            _ => Self::StateOnly,
        }
    }

    /// Borrow the real Git [`TreeOid`], if present.
    pub fn as_tree_oid(&self) -> Option<&TreeOid> {
        match self {
            Self::StateOnly => None,
            Self::Tree(t) => Some(t),
        }
    }
}

/// Typed payload parsed from a blackboard entry.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", content = "value", rename_all = "snake_case")]
pub enum BlackboardPayload {
    /// Informational note payload.
    Note(String),
    /// Structured or free-text decision payload.
    Decision(DecisionPayload),
    /// Review finding payload.
    Finding(String),
    /// Blocker payload.
    Blocker(String),
}

/// Typed decision payload; malformed JSON fails closed into [`Self::Text`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "decision_kind", content = "value", rename_all = "snake_case")]
pub enum DecisionPayload {
    /// Numeric budget override approval.
    BudgetOverride {
        /// Approved maximum net LOC ceiling.
        approved_max_net_loc: i64,
    },
    /// Non-override free-text decision.
    Text(String),
}

impl BlackboardPayload {
    /// Parse a decision entry payload; malformed JSON or non-numeric overrides fail closed to [`DecisionPayload::Text`].
    pub fn parse_decision(raw: &str) -> Self {
        const TEXT_PREFIX: &str = "approved_budget:";
        let trimmed = raw.trim();
        if let Ok(val) = serde_json::from_str::<serde_json::Value>(trimmed) {
            return match val
                .get("approved_max_net_loc")
                .and_then(serde_json::Value::as_i64)
            {
                Some(n) => Self::Decision(DecisionPayload::BudgetOverride {
                    approved_max_net_loc: n,
                }),
                None => Self::Decision(DecisionPayload::Text(trimmed.to_owned())),
            };
        }
        if let Some(n) = trimmed.lines().find_map(|raw_line| {
            let line = raw_line.trim();
            line.get(..TEXT_PREFIX.len())
                .filter(|head| head.eq_ignore_ascii_case(TEXT_PREFIX))?;
            line[TEXT_PREFIX.len()..].trim().parse::<i64>().ok()
        }) {
            return Self::Decision(DecisionPayload::BudgetOverride {
                approved_max_net_loc: n,
            });
        }
        Self::Decision(DecisionPayload::Text(trimmed.to_owned()))
    }
}

impl BlackboardRecord {
    /// Parse `{"approved_max_net_loc": N, ...}` or an `approved_budget: N` line;
    /// anything else (including JSON without an integer `approved_max_net_loc`) is not an approval.
    pub(crate) fn parse_numeric_budget_approval(payload: &str) -> Option<i64> {
        match BlackboardPayload::parse_decision(payload) {
            BlackboardPayload::Decision(DecisionPayload::BudgetOverride {
                approved_max_net_loc,
            }) => Some(approved_max_net_loc),
            _ => None,
        }
    }
}

/// Row representation for the `run_tombstones` table.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct RunTombstoneRecord {
    /// Closed run identifier.
    pub run_id: RunId,
    /// Closed run name.
    pub run_name: RunName,
    /// Collection name (`None` if ephemeral).
    pub collection: Option<String>,
    /// Canonical primary workspace path.
    pub workspace: String,
    /// Specification document ID (e.g. `AC-001`) if present.
    pub spec_id: Option<acdd_core::contracts::ids::SpecId>,
    /// Run/spec title.
    pub title: String,
    /// Profile identifier used by the run.
    pub profile_id: acdd_core::contracts::ids::ProfileId,
    /// Whether the run was ephemeral (`--goal`).
    pub is_ephemeral: bool,
    /// Final run generation counter at closure.
    pub generation: u64,
    /// Terminal disposition (`completed` or `cleared`).
    pub terminal_status: TerminalStatus,
    /// Target integration base branch/ref.
    pub target_base: Option<String>,
    /// Target integration base commit OID.
    pub target_base_commit: Option<CommitOid>,
    /// Archive file path relative to workspace (`None` if ephemeral or cleared).
    pub archive_path: Option<String>,
    /// Closing commit OID if committed.
    pub closed_commit: Option<CommitOid>,
    /// Whether post-commit worktree/ref/spec cleanup is still pending.
    pub cleanup_pending: bool,
    /// Pending cleanup items manifest (worktrees, branches, snapshot refs, old spec path).
    pub cleanup_manifest: Vec<ArchiveCleanupEntry>,
    /// Canonical JSON closure summary payload.
    pub summary_json: String,
    /// Canonical JSON closure metrics payload.
    pub metrics_json: String,
    /// UTC ISO-8601 closure timestamp.
    pub closed_at: String,
}

fn is_false(v: &bool) -> bool {
    !*v
}

/// Cleanup item recorded inside `run_tombstones.cleanup_manifest_json` for crash-safe resumption.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ArchiveCleanupEntry {
    /// Resource kind (`spec_file`, `worktree`, `branch`, `snapshot_ref`).
    pub kind: String,
    /// Path or Git ref/branch name to remove.
    pub path_or_ref: String,
    /// Optional linked workspace root if different from primary workspace.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub workspace: Option<String>,
    /// Whether removal was explicitly authorized with `--force` (defaults to `false`).
    #[serde(default, skip_serializing_if = "is_false")]
    pub force: bool,
}

/// Complete hydrated snapshot of an active `Run` and all its child rows.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct RunGraphSnapshot {
    /// Top-level `runs` row.
    pub run: RunRecord,
    /// All `gate_nodes` rows belonging to `run`.
    pub nodes: Vec<GateNodeRecord>,
    /// All `task_dependencies` rows belonging to `run`.
    pub dependencies: Vec<TaskDependencyRecord>,
    /// All `subtasks` rows belonging to `run`.
    pub subtasks: Vec<SubtaskRecord>,
    /// All `gate_claims` rows belonging to `run`.
    pub claims: Vec<GateClaimRecord>,
    /// All `gate_traces` rows belonging to `run`.
    pub traces: Vec<GateTraceRecord>,
    /// All `gate_artifacts` rows belonging to `run`.
    pub artifacts: Vec<GateArtifactRecord>,
}

impl RunRecord {
    /// Binds the source spec ID and the attached specifications.
    pub fn bind_specs(
        &mut self,
        spec_id: acdd_core::contracts::ids::SpecId,
        attached_specs: Vec<AttachedSpecRecord>,
    ) {
        self.spec_id = Some(spec_id);
        self.attached_specs = attached_specs;
    }

    /// Records the managed run worktree and branch.
    pub fn assign_worktree(&mut self, worktree: String, branch: String) {
        self.worktree = Some(worktree);
        self.branch = Some(branch);
    }

    /// Drops the resolved workflow JSON snapshot from compact responses.
    pub fn drop_profile_json(&mut self) {
        self.profile_json.clear();
    }
}

impl TaskDependencyRecord {
    /// Sets whether the prerequisite is satisfied.
    pub fn set_satisfied(&mut self, satisfied: bool) {
        self.satisfied = satisfied;
    }
}

impl RunGraphSnapshot {
    /// Restores dependency satisfaction flags positionally (extra flags or dependencies are ignored).
    pub fn restore_dependency_satisfaction(&mut self, flags: impl IntoIterator<Item = bool>) {
        for (dep, satisfied) in self.dependencies.iter_mut().zip(flags) {
            dep.set_satisfied(satisfied);
        }
    }

    /// Marks every dependency satisfied that matches an externally confirmed `(workspace, run, task)`.
    pub fn satisfy_external_deps(&mut self, external: &[(String, RunId, DepTaskTarget)]) {
        for dep in &mut self.dependencies {
            if external.iter().any(|(ws, rid, tref)| {
                ws == &dep.depends_on_workspace
                    && rid == &dep.depends_on_run_id
                    && tref == &dep.depends_on_ref
            }) {
                dep.set_satisfied(true);
            }
        }
    }
}

/// Cumulative rejected build/review cycles of one task against its workflow limit.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ReviewCycles {
    /// Persisted rejection `findings` across the task's gates (survives reopen, sync, rearchitect).
    pub count: u32,
    /// Effective `limits.max_review_cycles`.
    pub limit: u32,
}
