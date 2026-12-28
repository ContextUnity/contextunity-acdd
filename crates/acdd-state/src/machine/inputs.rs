//! Pure input and output models consumed and produced by the `acdd_state::machine` core.

use crate::types::{
    GateClaimRecord, GateNodeRecord, IsolationMode, NodeKind, RejectionFindings, RejectionKind,
    RunGraphSnapshot, SaveAction, StoragePreconditions, SubmitAction, TaskDependencyRecord,
    TransitionPlan, WorktreeLifecycle,
};
use crate::workflow::schema::{FailRouting, NeedRequirement};
use crate::workflow::{GateDef, ProofDef, ProofKind, ResolvedWorkflow, SavePolicy};
use acdd_core::config::SpecConfig;
use acdd_core::contracts::ids::{
    CommitOid, DepTaskTarget, GateId, NodeCursor, RunId, SubtaskRef, TaskRef, TreeOid, WorkerId,
};
use acdd_core::contracts::schema::SchemaDef;
use acdd_core::errors::{AcddError, ErrorCode};
use acdd_core::platform::telemetry::{SpanId, TraceId};
use acdd_core::spec::{effective_spec_collections, ExtendedScopeEntry, SubtaskStatus};
use acdd_core::{GateMode, SwarmDef};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};

/// Pure `git:` policy projection supplied to the state machine.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MachineGitPolicy {
    /// Workspace isolation strategy (`in_place` or `worktree`).
    pub isolation: IsolationMode,
    /// Worktree lifecycle ownership (`manual` or `managed`).
    pub worktrees: WorktreeLifecycle,
}

impl Default for MachineGitPolicy {
    fn default() -> Self {
        Self {
            isolation: IsolationMode::Worktree,
            worktrees: WorktreeLifecycle::Manual,
        }
    }
}

/// Pure proof kind configured on a gate.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum MachineProofKind {
    /// No proof required beyond submission.
    None,
    /// Zero-exit command/test verification proof.
    Command,
    /// DomainProvider action call proof.
    Call,
    /// Custom schema-validated proof catalog entry.
    CustomSchema(String),
}

/// Domain check reference and parameters configured on a gate.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MachineCheckDef {
    /// Qualified `<domain>.<check>` identifier.
    pub qualified_name: String,
    /// JSON parameters validated against the domain check schema.
    pub params: Value,
}

/// Single priority-ordered rejection route target in [`MachineFailRouting`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MachineFailRoute {
    /// Rejection kind matched by this route.
    pub kind: RejectionKind,
    /// Target sibling gate ID activated on match.
    pub to: String,
    /// When `true`, resets cached worker context for the resumed gate.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub reset_context: bool,
}

/// Pure declarative rejection routing policy consumed by the state machine.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum MachineFailRouting {
    /// Compact scalar fallback (`fail: <gate>`) routing any rejection kind without context reset.
    Scalar(String),
    /// Priority-ordered declarative route list (`fail: { <kind>: ... }`).
    Routes(Vec<MachineFailRoute>),
}

impl MachineFailRouting {
    /// Resolve `(target_gate_id, reset_context)` for `kind`, returning `None` if an explicit
    /// route map does not declare `kind`.
    pub fn resolve(&self, kind: &RejectionKind) -> Option<(&str, bool)> {
        match self {
            Self::Scalar(target) => Some((target.as_str(), false)),
            Self::Routes(routes) => routes
                .iter()
                .find(|r| &r.kind == kind)
                .map(|r| (r.to.as_str(), r.reset_context)),
        }
    }

    /// Return the default failure target for mechanical (`proof: command` / `call`) failures.
    pub fn default_target(&self) -> Option<&str> {
        match self {
            Self::Scalar(target) => Some(target.as_str()),
            Self::Routes(routes) => routes
                .iter()
                .find(|r| r.kind.as_str() == "defect")
                .or(routes.last())
                .map(|r| r.to.as_str()),
        }
    }

    /// Iterate over every sibling gate ID targeted by this routing policy.
    pub fn targets(&self) -> Vec<&str> {
        match self {
            Self::Scalar(target) => vec![target.as_str()],
            Self::Routes(routes) => routes.iter().map(|r| r.to.as_str()).collect(),
        }
    }

    /// Return `true` when any declared route with `reset_context: true` targets `gate_id`.
    pub fn resets_target(&self, gate_id: &str) -> bool {
        match self {
            Self::Scalar(_) => false,
            Self::Routes(routes) => routes.iter().any(|r| r.reset_context && r.to == gate_id),
        }
    }
}

/// Pure gate definition used by the state machine.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MachineGateDef {
    /// Gate identifier within its container.
    pub id: GateId,
    /// Optional agent name responsible for executing this gate.
    pub agent: Option<String>,
    /// Optional coordinator agent bound to container/swarm threads.
    pub coordinator: Option<String>,
    /// Container execution mode (`linear` or `parallel`).
    pub mode: GateMode,
    /// Maximum concurrent child gates/shards admitted simultaneously.
    pub max_concurrency: Option<usize>,
    /// Proof policy required for gate acceptance.
    pub proof: MachineProofKind,
    /// Optional configured command slot ID.
    pub command: Option<String>,
    /// Optional qualified `<domain>.<action>` call.
    pub call: Option<String>,
    /// JSON `with:` parameters for `call:`.
    pub with_params: Value,
    /// Domain checks evaluated during `verify`.
    pub checks: Vec<MachineCheckDef>,
    /// Contour keys required when the gate's proof schema declares `contours`.
    pub contours: Vec<String>,
    /// Gate selectors whose closing workers must differ from this gate's worker.
    pub independent_from: Vec<acdd_core::contracts::ids::GateSelector>,
    /// Predecessor gate requirements whose `accepted_tree` must match at submission.
    pub need: Vec<NeedRequirement>,
    /// Optional successor gate ID on `pass`.
    pub pass: Option<String>,
    /// Optional declarative rejection/failure routing.
    pub fail: Option<MachineFailRouting>,
    /// Optional recovery sibling gate ID routed to with `reset_context: true` when `max_attempts` is exhausted.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub on_exhausted: Option<String>,
    /// Maximum attempts or cycles allowed before transitioning to `Escalated` (`>= 1`).
    pub max_attempts: u32,
    /// Gate persistence policy (`none | readonly | snapshot | commit | handoff`).
    pub save: SavePolicy,
    /// True when `in_place` isolation neutralized `save: commit` -> `readonly`
    /// (Git commit is suppressed, while the gate still mutates workspace files).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub mutates_workspace: bool,
    /// Optional explicit scope globs (for root gates such as `polish`).
    pub scope: Vec<String>,
    /// Protected path globs explicitly exempted for this gate.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub allow_protected_paths: Vec<String>,
    /// Optional boolean `when:` tag expression.
    pub when: Option<String>,
    /// Child gates if this gate is a structural container.
    pub children: Vec<MachineGateDef>,
    /// First-class dynamic `swarm:` executor (`over`, `gates`, `max_concurrency`, `supervisor?`).
    pub swarm: Option<SwarmDef<MachineGateDef>>,
    /// Canonical SHA-256 digest of this gate definition.
    pub definition_digest: String,
}

impl MachineGateDef {
    /// Construct a minimal `MachineGateDef` with sensible defaults for testing or builders.
    #[cfg(any(test, feature = "test-support"))]
    pub fn minimal(id: GateId) -> Self {
        let digest = format!("def:{id}");
        Self {
            id,
            agent: None,
            coordinator: None,
            mode: GateMode::Linear,
            max_concurrency: None,
            proof: MachineProofKind::None,
            command: None,
            call: None,
            with_params: Value::Object(Default::default()),
            checks: Vec::new(),
            contours: Vec::new(),
            independent_from: Vec::new(),
            need: Vec::new(),
            pass: None,
            fail: None,
            on_exhausted: None,
            max_attempts: 3,
            save: SavePolicy::default(),
            mutates_workspace: false,
            scope: Vec::new(),
            allow_protected_paths: Vec::new(),
            when: None,
            children: Vec::new(),
            swarm: None,
            definition_digest: digest,
        }
    }
}

/// Pure resolved profile projection consumed by the state machine.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MachineProfileInput {
    /// Profile identifier.
    pub profile_id: acdd_core::contracts::ids::ProfileId,
    /// Canonical resolved profile JSON persisted on `runs.profile_json`.
    pub profile_json: String,
    /// Effective `git:` policy.
    pub git: MachineGitPolicy,
    /// Default terminal root gate save action.
    pub default_save: SaveAction,
    /// Project-level protected paths forbidden from agent writes.
    pub protected_paths: Vec<String>,
    /// Allowed tag vocabulary (`"default"` is always implicitly permitted).
    pub tags: BTreeSet<String>,
    /// Named custom proof JSON schemas from `profile.proofs`.
    pub proof_schemas: BTreeMap<String, SchemaDef>,
    /// Cumulative rejected build/review cycles per task before escalation (`limits.max_review_cycles`).
    pub max_review_cycles: u32,
    /// Ordered top-level gate definitions (`gates:` / `swarm:` containers).
    pub gates: Vec<MachineGateDef>,
}

impl MachineGateDef {
    /// Return `true` when this gate may mutate workspace files (either `save` persists a
    /// snapshot/commit/handoff-commit, or `save: commit` was neutralized under `in_place`).
    pub fn is_workspace_mutating(&self) -> bool {
        self.save.post_action() != SaveAction::None || self.mutates_workspace
    }
    /// Return `true` when this gate is a leaf `swarm:` container (`sw.gates.is_empty()`).
    pub fn is_leaf_swarm(&self) -> bool {
        self.swarm.as_ref().is_some_and(|sw| sw.gates.is_empty())
    }
    /// Drops `need:` predecessors and the immutable-save flag once the node's archive state was already committed.
    pub fn relax_need(&mut self) {
        self.need.clear();
        self.save.clear_immutable();
    }
}

impl MachineProfileInput {
    /// Relaxes `need:` for every top-level gate whose id is `gate_id`.
    pub fn relax_need_for_gate(&mut self, gate_id: &str) {
        for gate in self.gates.iter_mut().filter(|g| g.id.as_str() == gate_id) {
            gate.relax_need();
        }
    }

    /// Canonical owner determining whether passing `gate` at `node` closes its owning
    /// task/run container and emits a receipt (including `save: readonly` terminal root
    /// gates with `need:` and `save: commit`/`handoff` gates).
    pub fn gate_closes_container(
        &self,
        snapshot: &RunGraphSnapshot,
        node: &GateNodeRecord,
        gate: &MachineGateDef,
    ) -> Result<bool, AcddError> {
        if node.kind != NodeKind::Gate {
            return Ok(false);
        }
        if node.task_ref.is_some() {
            if gate.is_leaf_swarm() {
                return Ok(true);
            }
            if gate.pass.is_some() {
                return Ok(false);
            }
            let Some(pid) = node.parent_id.as_ref().map(|p| p.as_str()) else {
                return Ok(false);
            };
            let parent = crate::machine::graph::find_node(snapshot, pid)?;
            if !parent.is_shard_root() {
                return Ok(false);
            }
            return Ok(gate.save.produces_receipt()
                || !crate::machine::tree::linear::has_next_non_recovery_linear_sibling(
                    snapshot,
                    self,
                    &[],
                    node,
                )?);
        }
        Ok(gate.pass.is_none()
            && node.parent_id.is_none()
            && (gate.save.produces_receipt()
                || (!crate::machine::graph::is_pre_task_root_node(snapshot, node)
                    && self.gates.last().is_some_and(|g| {
                        g.id == gate.id && g.swarm.is_none() && g.children.is_empty()
                    })
                    && !gate.need.is_empty())))
    }

    /// Return `true` when a `save: none` gate skips Git `TreeOid` snapshots (`claim`/`verify`/`submit`),
    /// staying uniformly on the zero-`TreeOid` / state-only path regardless of closing position or `need:` edges.
    pub fn save_none_skips_git_tree(&self, gate: &MachineGateDef) -> bool {
        gate.save == SavePolicy::None && !gate.save.immutable()
    }
}

/// Pure task dependency specification input.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MachineTaskDep {
    /// Target workspace path/alias of the prerequisite task.
    pub depends_on_workspace: String,
    /// Prerequisite run ID (equals the current run ID for intra-run dependencies).
    pub depends_on_run_id: RunId,
    /// Prerequisite task target (`WholeSpec` for whole-spec dependencies).
    pub depends_on_ref: DepTaskTarget,
}

/// Pure subtask specification input.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MachineSubtaskInput {
    /// Subtask identifier within the task.
    pub subtask_ref: SubtaskRef,
    /// Human-readable subtask title.
    pub title: String,
    /// Initial or synced subtask status.
    pub status: SubtaskStatus,
    /// Required evidence when `status` is `Completed` or `Cancelled`.
    pub evidence: Option<String>,
}

/// Pure task specification input for graph construction and `sync`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MachineTaskSpec {
    /// Unique task reference within the run.
    pub task_ref: TaskRef,
    /// Task tags (empty defaults to `["default"]`).
    pub tags: Vec<String>,
    /// Declared write scope globs/paths.
    pub scope: Vec<String>,
    /// Previously admitted extended scope entries.
    pub extended_scope: Vec<ExtendedScopeEntry>,
    /// Applicable invariant identifiers.
    pub invariants: Vec<String>,
    /// Task prerequisites.
    pub depends_on: Vec<MachineTaskDep>,
    /// Task subtasks.
    pub subtasks: Vec<MachineSubtaskInput>,
}

/// Specification snapshot fed into initial graph creation or `plan_sync`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MachineSpecInput {
    /// Tasks currently declared in the spec document.
    pub tasks: Vec<MachineTaskSpec>,
    /// SHA-256 digest of the spec source text.
    pub spec_digest: String,
}

/// Input parameters for constructing an initial `RunGraphSnapshot`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BuildGraphInput {
    /// New immutable run identifier.
    pub run_id: RunId,
    /// Human-readable run name.
    pub run_name: acdd_core::contracts::ids::RunName,
    /// Collection name (`None` for ephemeral runs).
    pub collection: Option<String>,
    /// Canonical primary workspace path.
    pub workspace: String,
    /// Relative path to spec file (`None` when `is_ephemeral == true`).
    pub spec_path: Option<String>,
    /// Whether this is an ephemeral `--goal` run.
    pub is_ephemeral: bool,
    /// Optional target integration base branch name.
    pub target_base: Option<String>,
    /// Optional target base commit OID.
    pub target_base_commit: Option<CommitOid>,
    /// Optional run branch name.
    pub branch: Option<String>,
    /// Optional run worktree path.
    pub worktree: Option<String>,
    /// Root W3C 32-hex trace ID.
    pub trace_id: TraceId,
    /// UTC ISO-8601 creation timestamp.
    pub created_at: String,
    /// Parsed tasks and spec digest.
    pub spec: MachineSpecInput,
}

/// Input parameters for `admit_claim`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ClaimInput {
    /// Target node cursor.
    pub node_cursor: NodeCursor,
    /// Claiming worker identity.
    pub worker_id: WorkerId,
    /// Claiming session fingerprint (`host_id:pid:start_time`).
    pub session_fingerprint: Option<String>,
    /// Worktree path bound to the claim.
    pub worktree: String,
    /// Optional branch bound to the claim.
    pub branch: Option<String>,
    /// Optional baseline commit OID for diffing.
    pub baseline_commit: Option<CommitOid>,
    /// Candidate tree OID observed at claim time.
    pub claim_tree: TreeOid,
    /// W3C 16-hex span ID generated for this claim.
    pub span_id: SpanId,
    /// Whether `--force` takeover was requested.
    pub force: bool,
    /// Whether `--steal-remote` was explicitly authorized by the operator.
    pub steal_remote: bool,
    /// Liveness probe for the previous local claim PID (`Some(false)` means dead).
    pub previous_local_pid_alive: Option<bool>,
}

/// Pure result returned by `admit_claim`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum ClaimDecision {
    /// Re-claim from the identical `(worker_id, session_fingerprint, worktree)` is idempotent.
    Idempotent(GateClaimRecord),
    /// New active claim admission with CAS preconditions and node/claim updates.
    Admit {
        /// New claim row to insert via `StateTx::admit_claim`.
        claim: crate::types::ClaimInsertInput,
        /// Equivalent transition plan capturing preconditions and node updates.
        transition: Box<TransitionPlan>,
    },
}

/// Outcome of a `DomainProvider` action execution observed by the shell.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum ActionExecutionOutcome {
    /// Action succeeded cleanly.
    Succeeded,
    /// Action failed cleanly with an error summary.
    Failed(String),
    /// Mutating action crashed mid-execution and could not be recovered via lookup.
    UncertainCrash,
}

/// Execution observations produced by running commands/actions/checks in the imperative shell.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct VerifyExecutionObservation {
    /// Whether the process exceeded `max_command_timeout_seconds`.
    pub timed_out: bool,
    /// Whether the process was aborted externally.
    pub aborted: bool,
    /// Exit code returned by the command, if a command ran.
    pub exit_code: Option<i32>,
    /// Tail of stderr captured for diagnostics.
    pub stderr_tail: String,
    /// Domain check results observed.
    pub check_results: Vec<crate::types::CheckResultRecord>,
    /// Optional `DomainProvider` action outcome.
    pub action_outcome: Option<ActionExecutionOutcome>,
    /// Candidate tree OID captured immediately before execution.
    pub candidate_tree_before: TreeOid,
    /// Candidate tree OID captured immediately after execution.
    pub candidate_tree_after: Option<TreeOid>,
}

/// Input parameters for `evaluate_verify`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct VerifyInput {
    /// Target claimed node cursor.
    pub node_cursor: NodeCursor,
    /// Optional caller worker identity (enforced when supplied).
    pub worker_id: Option<WorkerId>,
    /// Optional caller claim revision (enforced when supplied).
    pub claim_revision: Option<u32>,
    /// Optional `--test` target supplied by caller.
    pub test_target: Option<String>,
    /// Configured command slot ID.
    pub command_id: Option<acdd_core::contracts::ids::CommandId>,
    /// Rendered command line executed.
    pub command_line: Option<String>,
    /// Deterministic resolved command strings hashed into `execution_digest`.
    pub resolved_commands: Vec<String>,
    /// Qualified `<domain>.<action>` identifier if `call:` ran.
    pub action_id: Option<acdd_core::contracts::ids::ActionId>,
    /// Optional live index generation salt hashed into `execution_digest`.
    pub index_generation: Option<String>,
    /// Optional live worktree files digest salt hashed into `execution_digest`.
    pub live_files_digest: Option<String>,
    /// Relative log path under `.acdd/run/<run_id>/`.
    pub log_relpath: String,
    /// UTC ISO-8601 start timestamp.
    pub started_at: String,
    /// Shell execution results.
    pub exec_obs: VerifyExecutionObservation,
}

/// Pure result returned by `evaluate_verify`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct VerifyEvaluation {
    /// Computed RFC-8785 SHA-256 execution digest.
    pub execution_digest: String,
    /// Trace start record fields.
    pub trace_start: crate::types::TraceStartInput,
    /// Trace completion fields (`status != Running`).
    pub trace_finish: crate::types::TraceFinishInput,
    /// CAS storage preconditions verified before recording the trace/transition.
    pub preconditions: StoragePreconditions,
    /// `Ok(())` when verification satisfied all gate contracts, or the exact `AcddError`.
    pub outcome: Result<(), AcddError>,
    /// Optional follow-up transition plan when a mechanical (`role: None`) gate with `fail:` fails.
    pub failure_transition: Option<TransitionPlan>,
}

/// Input parameters for `evaluate_submit`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SubmitInput {
    /// Target claimed node cursor.
    pub node_cursor: NodeCursor,
    /// Submission action (`pass` or `reject`).
    pub action: SubmitAction,
    /// Submitting worker identity.
    pub worker_id: WorkerId,
    /// Optional caller-asserted claim revision.
    pub claim_revision: Option<u32>,
    /// Expected `execution_digest` computed from current gate inputs for trace freshness.
    pub expected_execution_digest: Option<String>,
    /// Structured rejection findings required when `action == SubmitAction::Reject`.
    pub rejection_findings: Option<RejectionFindings>,
    /// Custom schema JSON evidence for `proof: CustomSchema(...)` (e.g. `blueprint`, `review`) gates.
    pub custom_evidence: Option<Value>,
    /// Invariant identifiers verified by this submission.
    pub verified_invariants: Vec<String>,
    /// Optional commit OID created by `save.post`.
    pub snapshot_commit: Option<CommitOid>,
    /// Optional closure summary text for receipt rollups.
    pub summary: Option<String>,
}

/// Pure result returned by `evaluate_submit`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum SubmitEvaluation {
    /// Transition plan ready for atomic `StateTx::apply_transition_plan`.
    Apply(TransitionPlan),
    /// Predecessor `need:` nodes drifted and must be marked `stale` before failing with `TASK_CANDIDATE_MISMATCH`.
    MarkStaleAndReject {
        /// Predecessor node IDs whose `accepted_tree` drifted from `current_tree`.
        stale_node_ids: Vec<String>,
        /// CAS preconditions for `StateTx::mark_nodes_stale`.
        preconditions: StoragePreconditions,
        /// Canonical `TASK_CANDIDATE_MISMATCH` error returned after marking stale.
        error: AcddError,
    },
}

/// Extended submit evaluation including atomic `swarm:` shard materialization and
/// persistent `swarm.supervisor` intervention counts.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SwarmSubmitEvaluation {
    /// Core `SubmitEvaluation` (`Apply` or `MarkStaleAndReject`).
    pub evaluation: SubmitEvaluation,
    /// Newly materialized `swarm:` `Task` and `TaskGate` nodes.
    pub added_nodes: Vec<GateNodeRecord>,
    /// Newly materialized intra-swarm `depends_on` edges.
    pub added_dependencies: Vec<TaskDependencyRecord>,
    /// Per-shard `inputs` JSON payloads keyed by `node_id`.
    pub shard_inputs: Vec<(String, Value)>,
    /// Atomic `seq_order` updates for existing nodes shifted past newly materialized shards.
    #[serde(default)]
    pub seq_order_updates: Vec<(String, u32)>,
    /// Updated `supervisor_interventions` counts keyed by container `node_id`.
    pub supervisor_interventions: Vec<(String, u32)>,
}

/// Input parameters for `plan_extend_scope`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExtendScopeInput {
    /// Target task or task-gate cursor.
    pub node_cursor: NodeCursor,
    /// New scope paths or glob patterns to admit.
    pub paths: Vec<String>,
    /// Non-empty justification recorded alongside the extension.
    pub reason: String,
    /// Optional worker identity check.
    pub worker_id: Option<WorkerId>,
    /// Run spec `owners` roots confining extensions (empty when the spec declares none).
    #[serde(default)]
    pub owners: Vec<String>,
}

/// Input parameters for `plan_reopen`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReopenInput {
    /// Target gate or task container cursor to reopen.
    pub node_cursor: NodeCursor,
    /// Whether to cascade-stale `in_progress`/`completed` downstream dependent tasks.
    pub cascade: bool,
    /// Optional reason posted to blackboard / diagnostic context.
    pub reason: Option<String>,
}

/// Input parameters for `plan_sync`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SyncInput {
    /// Updated parsed specification tasks and digest.
    pub spec: MachineSpecInput,
    /// Updated workflow (used when `rebind_workflow == true`).
    pub new_profile: Option<MachineProfileInput>,
    /// Whether to rebind non-completed gates to `new_profile`.
    pub rebind_workflow: bool,
}

/// Pure synchronization plan emitted by `plan_sync`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SyncPlan {
    /// Atomic patches to existing nodes, dependencies, subtasks, and claims.
    pub transition: TransitionPlan,
    /// Brand-new `gate_nodes` rows introduced by newly added tasks or rebinding.
    pub added_nodes: Vec<GateNodeRecord>,
    /// Brand-new `task_dependencies` rows introduced by sync.
    pub added_dependencies: Vec<TaskDependencyRecord>,
    /// Existing `task_dependencies` rows removed from the spec during sync.
    #[serde(default)]
    pub removed_dependencies: Vec<TaskDependencyRecord>,
    /// Updated `seq_order` values for existing nodes reordered by new gates or tasks.
    #[serde(default)]
    pub seq_order_updates: Vec<(String, u32)>,
    /// New `spec_digest` when updated.
    pub spec_digest: String,
}

/// Unified command enum dispatching into the pure state machine.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum TransitionInput {
    /// Claim or re-claim a node.
    Claim(ClaimInput),
    /// Evaluate verification results for a claimed node.
    Verify(VerifyInput),
    /// Submit `pass` or `reject` for a claimed node.
    Submit(SubmitInput),
    /// Extend a task's admitted write scope.
    ExtendScope(ExtendScopeInput),
    /// Reopen a gate or task node.
    Reopen(ReopenInput),
    /// Synchronize spec changes (and optional profile rebind) into active state.
    Sync(SyncInput),
}

/// Unified pure output returned by `evaluate_transition`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum TransitionOutcome {
    /// Result of `admit_claim`.
    Claim(Box<ClaimDecision>),
    /// Result of `evaluate_verify`.
    Verify(Box<VerifyEvaluation>),
    /// Result of `evaluate_submit`.
    Submit(Box<SubmitEvaluation>),
    /// Result of `plan_extend_scope` or `plan_reopen`.
    Plan(Box<TransitionPlan>),
    /// Result of `plan_sync`.
    Sync(Box<SyncPlan>),
}

/// Normalize a task's tags (`["default"]` when empty) and validate every tag against `profile.tags`.
pub fn effective_task_tags(
    raw_tags: &[String],
    allowed_tags: &BTreeSet<String>,
) -> Result<Vec<String>, AcddError> {
    if raw_tags.is_empty() {
        return Ok(vec!["default".to_owned()]);
    }
    let mut out = Vec::with_capacity(raw_tags.len());
    let mut seen: BTreeSet<&str> = BTreeSet::new();
    for tag in raw_tags {
        if tag != "default" && !allowed_tags.contains(tag) {
            return Err(AcddError::new(
                ErrorCode::WorkflowSchemaInvalid,
                format!("unknown task tag '{tag}' is not declared in profile.tags"),
            ));
        }
        if seen.insert(tag.as_str()) {
            out.push(tag.clone());
        }
    }
    Ok(out)
}

pub(crate) fn merge_task_and_gate_scope(
    task_scope: &[String],
    gate_scope: &[String],
) -> Vec<String> {
    if gate_scope.is_empty() {
        return task_scope.to_vec();
    }
    let mut out = Vec::with_capacity(task_scope.len() + gate_scope.len());
    let mut seen = BTreeSet::new();
    for pat in task_scope.iter().chain(gate_scope) {
        if seen.insert(pat.as_str()) {
            out.push(pat.clone());
        }
    }
    out
}

/// Convert a [`ResolvedWorkflow`] into the pure state machine's [`MachineProfileInput`],
/// expanding explicit `specs.<name>` and `paths.<name>` entries in gate `scope:`.
pub fn to_machine_profile(
    profile: &ResolvedWorkflow,
    spec_collections: Option<&BTreeMap<String, SpecConfig>>,
) -> Result<MachineProfileInput, AcddError> {
    let empty_specs = BTreeMap::new();
    let effective_specs = effective_spec_collections(spec_collections.unwrap_or(&empty_specs));
    let mut proof_schemas: BTreeMap<String, SchemaDef> = profile
        .proofs
        .iter()
        .map(|(k, v)| (k.clone(), v.schema.clone()))
        .collect();

    let mut gates = Vec::with_capacity(profile.gates.len());
    for item in &profile.gates {
        gates.push(convert_gate_def(
            profile,
            item,
            &effective_specs,
            &mut proof_schemas,
        )?);
    }

    Ok(MachineProfileInput {
        profile_id: profile.workflow_id.clone(),
        profile_json: profile.to_canonical_json()?,
        git: MachineGitPolicy {
            isolation: profile.git.isolation,
            worktrees: profile.git.worktrees,
        },
        default_save: profile.save,
        protected_paths: profile.protected_paths.clone(),
        tags: profile.tags.clone(),
        proof_schemas,
        max_review_cycles: profile.limits.max_review_cycles,
        gates,
    })
}

fn resolve_scope_entry(
    entry: &str,
    profile: &ResolvedWorkflow,
    spec_collections: &BTreeMap<String, SpecConfig>,
    gate_id: &str,
) -> Result<Vec<String>, AcddError> {
    if let Some(name) = entry.strip_prefix("specs.") {
        let cols = acdd_core::spec::matching_spec_collections(spec_collections, name);
        if cols.is_empty() {
            return Err(AcddError::new(
                ErrorCode::WorkflowSchemaInvalid,
                format!("gate '{gate_id}': unknown spec reference '{entry}' in scope:"),
            ));
        }
        let patterns: Vec<String> = cols
            .into_iter()
            .flat_map(|(_, col)| col.patterns())
            .map(str::to_owned)
            .collect();
        if patterns.is_empty() {
            return Err(AcddError::new(
                ErrorCode::WorkflowSchemaInvalid,
                format!("gate '{gate_id}': spec reference '{entry}' resolves to empty patterns"),
            ));
        }
        return Ok(patterns);
    }
    if let Some(name) = entry.strip_prefix("paths.") {
        let globs = profile.paths.get(name).ok_or_else(|| {
            AcddError::new(
                ErrorCode::WorkflowSchemaInvalid,
                format!("gate '{gate_id}': unknown path reference '{entry}' in scope:"),
            )
        })?;
        if globs.is_empty() {
            return Err(AcddError::new(
                ErrorCode::WorkflowSchemaInvalid,
                format!(
                    "gate '{gate_id}': path reference '{entry}' in scope: resolves to empty globs"
                ),
            ));
        }
        return Ok(globs.clone());
    }
    Ok(vec![entry.to_owned()])
}

fn expand_gate_scope(
    raw_scope: &[String],
    profile: &ResolvedWorkflow,
    spec_collections: &BTreeMap<String, SpecConfig>,
    gate_id: &str,
) -> Result<Vec<String>, AcddError> {
    if raw_scope.is_empty() {
        return Ok(Vec::new());
    }
    let mut out = Vec::new();
    let mut seen = BTreeSet::new();
    for entry in raw_scope {
        for pat in resolve_scope_entry(entry, profile, spec_collections, gate_id)? {
            if seen.insert(pat.clone()) {
                out.push(pat);
            }
        }
    }
    Ok(out)
}

fn convert_gate_def(
    profile: &ResolvedWorkflow,
    gate: &GateDef,
    spec_collections: &BTreeMap<String, SpecConfig>,
    proof_schemas: &mut BTreeMap<String, SchemaDef>,
) -> Result<MachineGateDef, AcddError> {
    let id = GateId::new(&gate.id)?;
    let proof = match &gate.proof {
        ProofDef::Kind(ProofKind::None) => MachineProofKind::None,
        ProofDef::Kind(ProofKind::Command) => MachineProofKind::Command,
        ProofDef::Kind(ProofKind::Call) => MachineProofKind::Call,
        ProofDef::Named(name) | ProofDef::ResolvedNamed { name, .. } => {
            MachineProofKind::CustomSchema(name.clone())
        }
        ProofDef::Scheme { scheme, .. } => {
            let dig = acdd_core::format::json::canonical_json_sha256(
                &serde_json::to_value(scheme.as_ref())
                    .map_err(|e| AcddError::new(ErrorCode::WorkflowSchemaInvalid, e.to_string()))?,
            );
            let synthetic = format!("__inline_{}", &dig[..12]);
            proof_schemas.insert(synthetic.clone(), *scheme.clone());
            MachineProofKind::CustomSchema(synthetic)
        }
    };

    let mut children = Vec::with_capacity(gate.gates.len());
    for child in &gate.gates {
        children.push(convert_gate_def(
            profile,
            child,
            spec_collections,
            proof_schemas,
        )?);
    }

    let swarm = if let Some(ref sw) = gate.swarm {
        let mut sw_gates = Vec::with_capacity(sw.gates.len());
        for child in &sw.gates {
            sw_gates.push(convert_gate_def(
                profile,
                child,
                spec_collections,
                proof_schemas,
            )?);
        }
        Some(SwarmDef {
            over: sw.over.clone(),
            gates: sw_gates,
            max_concurrency: sw.max_concurrency,
            supervisor: sw.supervisor.clone(),
        })
    } else {
        None
    };

    let expanded_scope = expand_gate_scope(&gate.scope, profile, spec_collections, &gate.id)?;

    Ok(MachineGateDef {
        id,
        agent: gate.agent.clone(),
        coordinator: gate.coordinator.clone(),
        mode: gate.mode,
        max_concurrency: gate.max_concurrency,
        proof,
        command: gate.command.clone(),
        call: gate.call.clone(),
        with_params: gate
            .with
            .clone()
            .unwrap_or_else(|| Value::Object(Default::default())),
        checks: gate
            .checks
            .iter()
            .map(|c| MachineCheckDef {
                qualified_name: c.check.clone(),
                params: c.with.clone(),
            })
            .collect(),
        contours: gate.contours.clone(),
        independent_from: gate.independent_from.clone(),
        need: gate.need.clone(),
        pass: gate.pass.as_ref().map(|g| g.as_str().to_owned()),
        fail: gate.fail.as_ref().map(|routing| match routing {
            FailRouting::Scalar(id) => MachineFailRouting::Scalar(id.as_str().to_owned()),
            FailRouting::Routes(entries) => MachineFailRouting::Routes(
                entries
                    .iter()
                    .map(|e| MachineFailRoute {
                        kind: e.kind.clone(),
                        to: e.to.as_str().to_owned(),
                        reset_context: e.reset_context,
                    })
                    .collect(),
            ),
        }),
        on_exhausted: gate.on_exhausted.as_ref().map(|g| g.as_str().to_owned()),
        max_attempts: gate.max_attempts.max(1),
        save: gate.save.clone(),
        mutates_workspace: gate.mutates_workspace,
        scope: expanded_scope,
        allow_protected_paths: gate.allow_protected_paths.clone(),
        when: gate.when.clone(),
        children,
        swarm,
        definition_digest: gate.definition_digest()?,
    })
}

/// Decode [`MachineProfileInput`] once from `run.profile_json` for scheduling/overlay queries.
pub(crate) fn decode_machine_profile_from_run_with_specs(
    run: &crate::types::RunRecord,
    spec_collections: Option<&BTreeMap<String, SpecConfig>>,
) -> Result<Option<MachineProfileInput>, AcddError> {
    if run.profile_json.is_empty() || run.profile_json.trim() == "{}" {
        return Ok(None);
    }
    let workflow = crate::workflow::ResolvedWorkflow::from_persisted_json(&run.profile_json)
        .map_err(|err| {
            AcddError::new(
                ErrorCode::WorkflowSchemaInvalid,
                format!("corrupt runs.profile_json for '{}': {err}", run.run_id),
            )
        })?;
    to_machine_profile(&workflow, spec_collections)
        .map(Some)
        .map_err(|err| {
            AcddError::new(
                err.code,
                format!(
                    "invalid machine profile in runs.profile_json for '{}': {}",
                    run.run_id, err.message
                ),
            )
        })
}
