//! Pure profile, gate, proof, and failure-routing models consumed by the state machine.

use crate::types::{
    GateNodeRecord, IsolationMode, NodeKind, RejectionKind, RunGraphSnapshot, SaveAction,
    WorktreeLifecycle,
};
use crate::workflow::schema::{DomainCheckId, NeedRequirement, ParallelRetryPolicy};
use crate::workflow::SavePolicy;
use acdd_core::contracts::ids::GateId;
use acdd_core::contracts::schema::SchemaDef;
use acdd_core::errors::AcddError;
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
    pub qualified_name: DomainCheckId,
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
    /// Retry policy for `mode: parallel` containers (`all` or `failed_only`).
    #[serde(default, skip_serializing_if = "ParallelRetryPolicy::is_all")]
    pub retry: ParallelRetryPolicy,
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
            retry: ParallelRetryPolicy::All,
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
