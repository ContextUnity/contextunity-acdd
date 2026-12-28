//! Pure transition plans, CAS preconditions, and storage mutation inputs.

use super::enums::{
    BlackboardStatus, CheckResultRecord, ClaimOutcome, NodeStatus, RunStatus, TraceStatus,
};
use super::records::{BlackboardRecord, GateArtifactRecord, RunGraphSnapshot, SubtaskRecord};
use acdd_core::contracts::ids::{CommitOid, RunId, TaskRef, TreeOid, WorkerId};
use acdd_core::platform::telemetry::SpanId;
use acdd_core::spec::{ExtendedScopeEntry, InvariantsState};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// Optimistic concurrency check on a single `gate_nodes` row.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct NodeVersionExpectation {
    /// Target `node_id`.
    pub node_id: acdd_core::contracts::ids::NodeId,
    /// Expected `gate_nodes.node_version` prior to mutation.
    pub expected_version: u64,
}

/// Predecessor accepted-tree invariant checked atomically or prior to transition commit.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct PredecessorTreeExpectation {
    /// Predecessor `node_id`.
    pub node_id: acdd_core::contracts::ids::NodeId,
    /// Expected `accepted_tree` recorded on the predecessor.
    pub expected_accepted_tree: TreeOid,
}

/// Storage-level CAS preconditions produced by the pure state machine and enforced by `StateTx`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct StoragePreconditions {
    /// Expected `runs.generation` before committing the transaction.
    pub expected_run_generation: u64,
    /// Expected `node_version` for every node read or mutated by the plan.
    pub expected_node_versions: Vec<NodeVersionExpectation>,
    /// Expected active `claim_revision` if the transition operates on a claim.
    pub expected_claim_revision: Option<u32>,
    /// Expected `contract_revision` if the transition validates contract/scope freshness.
    pub expected_contract_revision: Option<u32>,
    /// Expected active `worker_id` if the transition requires an active claim owner.
    pub expected_worker_id: Option<WorkerId>,
    /// Expected predecessor `accepted_tree` values from `need:`.
    pub required_predecessor_trees: Vec<PredecessorTreeExpectation>,
}

/// Partial field updates applied atomically to a `gate_nodes` row inside `apply_transition_plan`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct NodeStatusPatch {
    /// Target `node_id` to update.
    pub node_id: acdd_core::contracts::ids::NodeId,
    /// New node status.
    pub new_status: NodeStatus,
    /// Updated `attempt` counter if changed.
    pub attempt: Option<u32>,
    /// Updated `cycle_count` counter if changed.
    pub cycle_count: Option<u32>,
    /// Updated `claim_revision` if changed.
    pub claim_revision: Option<u32>,
    /// Updated `contract_revision` if changed.
    pub contract_revision: Option<u32>,
    /// Updated `worker_id` (`Some(None)` clears it).
    pub worker_id: Option<Option<WorkerId>>,
    /// Updated `session_fingerprint` (`Some(None)` clears it).
    pub session_fingerprint: Option<Option<String>>,
    /// Updated `branch` (`Some(None)` clears it).
    pub branch: Option<Option<String>>,
    /// Updated `worktree` (`Some(None)` clears it).
    pub worktree: Option<Option<String>>,
    /// Updated `baseline_commit` (`Some(None)` clears it).
    pub baseline_commit: Option<Option<CommitOid>>,
    /// Updated `claim_tree` (`Some(None)` clears it).
    pub claim_tree: Option<Option<TreeOid>>,
    /// Updated `accepted_tree` (`Some(None)` clears it).
    pub accepted_tree: Option<Option<TreeOid>>,
    /// Updated `accepted_definition_digest` (`Some(None)` clears it).
    pub accepted_definition_digest: Option<Option<String>>,
    /// Updated `tags` if changed (e.g., on `sync`).
    pub tags: Option<Vec<String>>,
    /// Updated `invariants` if changed.
    pub invariants: Option<InvariantsState>,
    /// Updated `scope` if changed (e.g., on `sync`).
    pub scope: Option<Vec<String>>,
    /// Updated `extended_scope` if changed.
    pub extended_scope: Option<Vec<ExtendedScopeEntry>>,
    /// Updated `active_span_id` (`Some(None)` clears it).
    pub active_span_id: Option<Option<SpanId>>,
    /// Updated `last_session_id` (`Some(None)` clears it).
    pub last_session_id: Option<Option<acdd_core::contracts::ids::SessionId>>,
    /// Updated `reuse_count` if changed.
    pub reuse_count: Option<u32>,
    /// Updated `last_context_tokens` (`Some(None)` clears it).
    pub last_context_tokens: Option<Option<u64>>,
}

impl NodeStatusPatch {
    /// Construct a minimal patch that transitions `node_id` to `new_status` without changing other fields.
    pub fn status_only(node_id: impl Into<String>, new_status: NodeStatus) -> Self {
        Self {
            node_id: acdd_core::contracts::ids::NodeId::new(node_id.into())
                .expect("validated node_id"),
            new_status,
            attempt: None,
            cycle_count: None,
            claim_revision: None,
            contract_revision: None,
            worker_id: None,
            session_fingerprint: None,
            branch: None,
            worktree: None,
            baseline_commit: None,
            claim_tree: None,
            accepted_tree: None,
            accepted_definition_digest: None,
            tags: None,
            invariants: None,
            scope: None,
            extended_scope: None,
            active_span_id: None,
            last_session_id: None,
            reuse_count: None,
            last_context_tokens: None,
        }
    }
}

/// Update to `task_dependencies.satisfied` when a prerequisite task completes or reopens.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct DependencySatisfiedPatch {
    /// Dependent task reference (or prerequisite reference depending on direction; targets `depends_on_ref` inside the run).
    pub depends_on_ref: TaskRef,
    /// Optional specific dependent `task_ref` (`None` updates all dependents of `depends_on_ref` inside this run).
    pub dependent_task_ref: Option<TaskRef>,
    /// New `satisfied` flag.
    pub satisfied: bool,
}

/// Outcome update applied to an existing `gate_claims` row.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ClaimOutcomePatch {
    /// Target `node_id`.
    pub node_id: acdd_core::contracts::ids::NodeId,
    /// Target `claim_revision`.
    pub claim_revision: u32,
    /// Terminal outcome for this claim revision.
    pub outcome: ClaimOutcome,
    /// UTC ISO-8601 end timestamp.
    pub ended_at: String,
}

/// Status update applied to an existing `blackboard` row.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct BlackboardStatusPatch {
    /// Target `blackboard.id`.
    pub id: i64,
    /// New blackboard status.
    pub status: BlackboardStatus,
}

/// Pure transition plan computed by `acdd_state::machine` and persisted atomically by `StateTx`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct TransitionPlan {
    /// Optimistic concurrency preconditions checked before mutating state.
    pub preconditions: StoragePreconditions,
    /// Whether `runs.generation` must be incremented by `1`.
    pub bump_run_generation: bool,
    /// Optional updated `runs.status`.
    pub new_run_status: Option<RunStatus>,
    /// Optional updated `runs.root_cycle_count`.
    pub new_root_cycle_count: Option<u32>,
    /// Optional updated `runs.completed_at`.
    pub completed_at: Option<String>,
    /// Node updates applied within the same SQL transaction.
    pub node_patches: Vec<NodeStatusPatch>,
    /// Dependency satisfaction updates applied within the same SQL transaction.
    pub dependency_patches: Vec<DependencySatisfiedPatch>,
    /// Claim outcome updates applied within the same SQL transaction.
    pub claim_patches: Vec<ClaimOutcomePatch>,
    /// New artifacts inserted within the same SQL transaction.
    pub new_artifacts: Vec<GateArtifactRecord>,
    /// New blackboard entries inserted within the same SQL transaction.
    pub new_blackboard: Vec<BlackboardRecord>,
    /// Existing blackboard status updates applied within the same SQL transaction.
    pub blackboard_patches: Vec<BlackboardStatusPatch>,
    /// Subtasks inserted or updated within the same SQL transaction.
    pub new_subtasks: Vec<SubtaskRecord>,
    /// Whether `after_commit_maintenance` should trigger a SQLite backup on commit.
    pub significant_transition: bool,
}

impl StoragePreconditions {
    /// Expects `exp.node_id` at its version unless that node is already covered.
    pub fn expect_node_version(&mut self, exp: NodeVersionExpectation) {
        if !self
            .expected_node_versions
            .iter()
            .any(|e| e.node_id == exp.node_id)
        {
            self.expected_node_versions.push(exp);
        }
    }

    /// Expects the snapshot version of each existing node in `node_ids`, in first-seen order.
    pub fn expect_snapshot_versions(&mut self, snapshot: &RunGraphSnapshot, node_ids: &[&str]) {
        for &id in node_ids {
            if let Some(n) = snapshot.nodes.iter().find(|n| n.node_id.as_str() == id) {
                self.expect_node_version(NodeVersionExpectation {
                    node_id: n.node_id.clone(),
                    expected_version: n.node_version,
                });
            }
        }
    }

    /// Replaces the `need:` predecessor accepted-tree expectations.
    pub fn require_predecessor_trees(&mut self, trees: Vec<PredecessorTreeExpectation>) {
        self.required_predecessor_trees = trees;
    }
}

impl TransitionPlan {
    /// Generation-bumping, significant plan guarded by `preconditions`, with no mutations yet.
    pub fn new(preconditions: StoragePreconditions) -> Self {
        Self {
            preconditions,
            bump_run_generation: true,
            new_run_status: None,
            new_root_cycle_count: None,
            completed_at: None,
            node_patches: Vec::new(),
            dependency_patches: Vec::new(),
            claim_patches: Vec::new(),
            new_artifacts: Vec::new(),
            new_blackboard: Vec::new(),
            blackboard_patches: Vec::new(),
            new_subtasks: Vec::new(),
            significant_transition: true,
        }
    }

    /// Appends a node patch.
    pub fn push_node_patch(&mut self, patch: NodeStatusPatch) {
        self.node_patches.push(patch);
    }

    /// Replaces the pending patch for the same node, or appends it when none exists.
    pub fn merge_node_patch(&mut self, patch: NodeStatusPatch) {
        match self
            .node_patches
            .iter_mut()
            .find(|p| p.node_id == patch.node_id)
        {
            Some(existing) => *existing = patch,
            None => self.node_patches.push(patch),
        }
    }

    /// Sets the pending status of `node_id`, adding a status-only patch when none exists.
    pub fn set_node_status(&mut self, node_id: &str, status: NodeStatus) {
        match self
            .node_patches
            .iter_mut()
            .find(|p| p.node_id.as_str() == node_id)
        {
            Some(existing) => existing.new_status = status,
            None => self
                .node_patches
                .push(NodeStatusPatch::status_only(node_id, status)),
        }
    }

    /// Appends a claim outcome patch.
    pub fn push_claim_patch(&mut self, patch: ClaimOutcomePatch) {
        self.claim_patches.push(patch);
    }

    /// Records `satisfied` for dependents of `task_ref` once, regardless of how often it is requested.
    pub fn set_dependency_satisfied(&mut self, task_ref: &TaskRef, satisfied: bool) {
        if !self
            .dependency_patches
            .iter()
            .any(|d| d.depends_on_ref == *task_ref && d.satisfied == satisfied)
        {
            self.dependency_patches.push(DependencySatisfiedPatch {
                depends_on_ref: task_ref.clone(),
                dependent_task_ref: None,
                satisfied,
            });
        }
    }

    /// Appends a gate artifact record.
    pub fn push_artifact(&mut self, artifact: GateArtifactRecord) {
        self.new_artifacts.push(artifact);
    }

    /// Appends a blackboard record.
    pub fn push_blackboard(&mut self, record: BlackboardRecord) {
        self.new_blackboard.push(record);
    }

    /// Appends subtask records inserted or updated by this transition.
    pub fn extend_subtasks(&mut self, subtasks: impl IntoIterator<Item = SubtaskRecord>) {
        self.new_subtasks.extend(subtasks);
    }

    /// Appends an existing-blackboard status patch.
    pub fn push_blackboard_patch(&mut self, patch: BlackboardStatusPatch) {
        self.blackboard_patches.push(patch);
    }

    /// Completes the run at `now_utc`.
    pub fn complete_run(&mut self, now_utc: &str) {
        self.new_run_status = Some(RunStatus::Completed);
        self.completed_at = Some(now_utc.to_owned());
    }

    /// Folds a parallel-barrier failure plan into this plan, reporting each newly `Ready` node.
    pub fn absorb_barrier(&mut self, barrier: Self, mut on_ready: impl FnMut(&str)) {
        for exp in barrier.preconditions.expected_node_versions {
            self.preconditions.expect_node_version(exp);
        }
        for patch in barrier.node_patches {
            if patch.new_status == NodeStatus::Ready {
                on_ready(patch.node_id.as_str());
            }
            self.merge_node_patch(patch);
        }
        self.claim_patches = barrier.claim_patches;
        self.new_artifacts.extend(barrier.new_artifacts);
        self.new_run_status = barrier.new_run_status;
        self.completed_at = barrier.completed_at;
    }

    /// Transforms the JSON payload of every pending `ArtifactKind::Receipt` artifact.
    pub fn map_receipt_payloads<F, E>(&mut self, mut f: F) -> Result<(), E>
    where
        F: FnMut(&str) -> Result<String, E>,
    {
        for art in &mut self.new_artifacts {
            if art.kind == crate::types::ArtifactKind::Receipt {
                let updated = f(&art.payload_json)?;
                art.replace_payload_json(updated);
            }
        }
        Ok(())
    }
}

/// Validated imperative-shell observations fed into the pure state machine.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ValidatedObservations {
    /// Current working tree OID across `is_candidate_included` paths.
    pub current_tree: Option<TreeOid>,
    /// Live working tree OID captured solely to verify `save != none` `need:` predecessors when `current_tree` is zero.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub predecessor_live_tree: Option<TreeOid>,
    /// Current working tree OID restricted to the active node's `container_scope`.
    pub container_tree: Option<TreeOid>,
    /// Candidate changed paths relative to the worktree.
    pub changed_paths: Vec<String>,
    /// Changed paths that violated `is_agent_writable`.
    pub out_of_scope_paths: Vec<String>,
    /// Tasks whose scoped deltas are missing from `run_worktree` (`TASK_NOT_INTEGRATED`).
    pub unintegrated_tasks: Vec<TaskRef>,
    /// External cross-workspace dependencies confirmed completed (`(workspace, run_id, task_ref)`).
    pub external_satisfied_deps: Vec<(String, RunId, acdd_core::contracts::ids::DepTaskTarget)>,
    /// Whether external dependency observations replace persisted satisfaction flags.
    #[serde(default)]
    pub external_deps_authoritative: bool,
    /// Optional workspace path policy resolved by the shell (incorporating custom `state_db`/`code_db` overrides).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path_policy: Option<acdd_core::path_policy::WorkspacePathPolicy>,
    /// Content-bound test facts for the submit `max_net_loc` budget, computed outside `repo.lock`.
    #[serde(skip)]
    #[schemars(skip)]
    pub budget_test_facts: Option<acdd_core::ports::BudgetTestFacts>,
    /// Current UTC ISO-8601 timestamp supplied by the shell.
    pub now_utc: String,
}

/// Input parameters for inserting a new `gate_claims` row via `StateTx::admit_claim`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ClaimInsertInput {
    /// Target `node_id`.
    pub node_id: acdd_core::contracts::ids::NodeId,
    /// New `claim_revision` (`previous + 1`).
    pub claim_revision: u32,
    /// Claiming worker identity.
    pub worker_id: WorkerId,
    /// Claiming session fingerprint (`host_id:pid:start_time`).
    pub session_fingerprint: Option<String>,
    /// Assigned worktree path.
    pub worktree: String,
    /// Assigned branch name (if worktree-isolated).
    pub branch: Option<String>,
    /// Baseline commit OID recorded at claim.
    pub baseline_commit: Option<CommitOid>,
    /// W3C 16-hex span ID generated for this claim.
    pub span_id: SpanId,
    /// Candidate tree OID captured at claim admission.
    pub claim_tree: TreeOid,
    /// UTC ISO-8601 timestamp when the claim was admitted.
    pub claimed_at: String,
}

/// Input parameters for inserting a `running` trace via `StateTx::start_trace`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct TraceStartInput {
    /// Owning run identifier.
    pub run_id: RunId,
    /// Target `node_id`.
    pub node_id: acdd_core::contracts::ids::NodeId,
    /// Active claim revision (`>= 1`).
    pub claim_revision: u32,
    /// Active contract revision (`>= 1`).
    pub contract_revision: u32,
    /// RFC-8785 SHA-256 execution digest.
    pub execution_digest: String,
    /// Idempotency key for mutating `call:` actions.
    pub idempotency_key: Option<String>,
    /// Configured command slot ID.
    pub command_id: Option<acdd_core::contracts::ids::CommandId>,
    /// Rendered command line.
    pub command_line: Option<String>,
    /// Domain action identifier `<domain>.<action>`.
    pub action_id: Option<acdd_core::contracts::ids::ActionId>,
    /// Optional `--test` target.
    pub test_target: Option<String>,
    /// Candidate tree OID captured before execution.
    pub candidate_tree_before: TreeOid,
    /// Relative log file path under `.acdd/run/<run_id>/`.
    pub log_relpath: String,
    /// UTC ISO-8601 start timestamp.
    pub started_at: String,
}

/// Input parameters for finalizing a `gate_traces` row via `StateTx::finish_trace`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct TraceFinishInput {
    /// Primary key of the running trace row.
    pub trace_row_id: i64,
    /// Terminal trace status (must not be `Running`).
    pub status: TraceStatus,
    /// Process exit code if a command ran.
    pub exit_code: Option<i32>,
    /// Passing test target names.
    pub passed_tests: Vec<String>,
    /// Failing test target names.
    pub failed_tests: Vec<String>,
    /// Domain check results recorded during the trace.
    pub check_results: Vec<CheckResultRecord>,
    /// Candidate tree OID captured after execution.
    pub candidate_tree_after: Option<TreeOid>,
    /// Refreshed `execution_digest` to overwrite on the trace row when `Some`
    /// (preserves the original `idempotency_key` for crash recovery).
    #[serde(default)]
    pub execution_digest: Option<String>,
    /// UTC ISO-8601 finish timestamp.
    pub finished_at: String,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn empty_plan() -> TransitionPlan {
        TransitionPlan {
            preconditions: StoragePreconditions {
                expected_run_generation: 1,
                expected_node_versions: Vec::new(),
                expected_claim_revision: None,
                expected_contract_revision: None,
                expected_worker_id: None,
                required_predecessor_trees: Vec::new(),
            },
            bump_run_generation: false,
            new_run_status: None,
            new_root_cycle_count: None,
            completed_at: None,
            node_patches: Vec::new(),
            dependency_patches: Vec::new(),
            claim_patches: Vec::new(),
            new_artifacts: Vec::new(),
            new_blackboard: Vec::new(),
            blackboard_patches: Vec::new(),
            new_subtasks: Vec::new(),
            significant_transition: false,
        }
    }

    #[test]
    fn owner_mutators_dedupe_and_merge() {
        let task = TaskRef::new("t1").unwrap();
        let mut plan = empty_plan();
        plan.set_node_status("n", NodeStatus::Ready);
        plan.set_node_status("n", NodeStatus::Completed);
        plan.merge_node_patch(NodeStatusPatch::status_only("n", NodeStatus::Stale));
        plan.merge_node_patch(NodeStatusPatch::status_only("m", NodeStatus::Pending));
        assert_eq!(plan.node_patches.len(), 2);
        assert_eq!(plan.node_patches[0].new_status, NodeStatus::Stale);

        plan.set_dependency_satisfied(&task, false);
        plan.set_dependency_satisfied(&task, false);
        plan.set_dependency_satisfied(&task, true);
        assert_eq!(plan.dependency_patches.len(), 2);

        let exp = |v| NodeVersionExpectation {
            node_id: acdd_core::contracts::ids::NodeId::new("n").unwrap(),
            expected_version: v,
        };
        plan.preconditions.expect_node_version(exp(1));
        plan.preconditions.expect_node_version(exp(2));
        assert_eq!(plan.preconditions.expected_node_versions, vec![exp(1)]);

        plan.complete_run("now");
        assert_eq!(plan.new_run_status, Some(RunStatus::Completed));
        assert_eq!(plan.completed_at.as_deref(), Some("now"));
    }

    #[test]
    fn absorb_barrier_reports_ready_nodes_and_adopts_outcome() {
        let mut plan = empty_plan();
        plan.set_node_status("a", NodeStatus::Pending);
        let mut barrier = empty_plan();
        barrier.set_node_status("a", NodeStatus::Ready);
        barrier.set_node_status("b", NodeStatus::Pending);
        barrier.complete_run("t");
        let mut ready = Vec::new();
        plan.absorb_barrier(barrier, |id| ready.push(id.to_owned()));
        assert_eq!(ready, ["a"]);
        assert_eq!(plan.node_patches.len(), 2);
        assert_eq!(plan.node_patches[0].new_status, NodeStatus::Ready);
        assert_eq!(plan.new_run_status, Some(RunStatus::Completed));
    }
}
