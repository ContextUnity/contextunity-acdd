//! Shared data types and helper functions for `ClaimResp` assembly and context lenses.

use crate::machine::gate::lens::Lens;
use crate::types::{
    BlackboardRecord, GateNodeRecord, RejectionFindings, ReviewCycles, RunGraphSnapshot, RunRecord,
};
use crate::workflow::{GateDef, ResolvedWorkflow};
use acdd_core::contracts::ids::{NodeCursor, RunId, TreeOid, WorkerId};
use acdd_core::path_policy::WorkspacePathPolicy;
use acdd_core::ports::DomainTaskScope;
use acdd_core::spec::{Receipt, SpecDocument, Subtask};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::path::PathBuf;

/// `pre_task_slice` key and lens `params` property carrying reference-pattern selectors to lenses that declare it.
pub const REFERENCE_PATTERNS_PARAM: &str = "reference_patterns";

/// Narrow host configuration view consumed by `context/` without depending on `usecases`.
pub(crate) trait ContextRuntimeConfig {
    /// Configured spec collections from `acdd.yaml`.
    fn spec_collections(
        &self,
    ) -> &std::collections::BTreeMap<String, acdd_core::config::SpecConfig>;
    /// Primary workspace root for resolving non-worktree specs.
    fn primary_workspace_root(&self) -> PathBuf;
    /// Whether the blackboard subsystem is enabled.
    fn blackboard_enabled(&self) -> bool;
    /// Configured response output byte ceiling.
    fn max_output_bytes(&self) -> usize;
}

/// Optional caller-supplied serialized envelope budget for [`ClaimResp`].
#[derive(Clone)]
pub struct ClaimEnvelopeBudget {
    /// Maximum serialized envelope size in bytes.
    pub max_bytes: usize,
    /// Computes the exact serialized envelope byte length for a candidate [`ClaimResp`].
    pub measure: std::sync::Arc<dyn Fn(&ClaimResp) -> usize + Send + Sync>,
}

impl std::fmt::Debug for ClaimEnvelopeBudget {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ClaimEnvelopeBudget")
            .field("max_bytes", &self.max_bytes)
            .finish_non_exhaustive()
    }
}

/// Live production net-LOC budget of a budget-enforced task gate; `remaining` is measured against the latest
/// numeric approval when one exists, else against the blueprint `max_net_loc`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct BudgetStatus {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    /// Blueprint `max_net_loc` of the task, when the blueprint declares one.
    pub max_net_loc: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    /// Latest numeric `approved_max_net_loc` decision covering the gate.
    pub approved: Option<i64>,
    /// Scoped production net LOC of the candidate tree against the claim baseline.
    pub net_loc: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    /// `approved` (else `max_net_loc`) minus `net_loc`, saturating at the `i64` bounds; negative when over budget.
    pub remaining: Option<i64>,
}

/// Input parameters for assembling a budgeted `ClaimResp`.
#[derive(Debug, Clone)]
pub struct ClaimContextRequest {
    /// Owning `Run` record.
    pub run: RunRecord,
    /// Claimed `GateNodeRecord`.
    pub node: GateNodeRecord,
    /// Resolved `GateDef` for the node.
    pub gate: GateDef,
    /// Full resolved profile holding guidance slots and limits.
    pub profile: ResolvedWorkflow,
    /// Optional parsed specification document.
    pub spec: Option<SpecDocument>,
    /// Current subtask checklist from the owning task's persisted rows.
    pub live_subtasks: Vec<Subtask>,
    /// Active claim revision.
    pub claim_revision: u32,
    /// Active worker ID.
    pub worker_id: WorkerId,
    /// Assigned worktree path.
    pub worktree: PathBuf,
    /// Candidate tree OID at claim admission.
    pub candidate_tree: TreeOid,
    /// Optional temporary object directory holding read-only preview objects.
    pub candidate_object_dir: Option<PathBuf>,
    /// Workspace path policy enforced when context lenses inspect files.
    pub path_policy: WorkspacePathPolicy,
    /// Unresolved rejection findings from the prior failed/rejected attempt, if any.
    pub unresolved_findings: Option<RejectionFindings>,
    /// Tail of the latest failed trace log, if any.
    pub failed_trace_log_tail: Option<String>,
    /// Pre-task blueprint slice (`proof.tasks[<task_ref>]`) if present.
    pub pre_task_slice: Option<Value>,
    /// Receipts of completed dependency tasks.
    pub dependency_receipts: Vec<Receipt>,
    /// Relevant blackboard messages (capped to 8 x 1200 chars per `ADR-0006`).
    pub blackboard_items: Vec<BlackboardRecord>,
    /// True when a prior rejection route with `reset_context: true` requires discarding cached worker context.
    pub context_reset_required: bool,
    /// Cumulative rejected build/review cycles of the owning task (task gates only).
    pub review_cycles: Option<ReviewCycles>,
    /// Optional shard-root baseline commit/tree reference used when a child gate lacks its own baseline.
    pub shard_baseline_ref: Option<String>,
    /// Chronological non-zero tree OIDs from prior rejected claims on the active node.
    pub rejected_claim_trees: Vec<TreeOid>,
    /// Reserved scopes of other non-terminal tasks in the run graph.
    pub reserved_task_scopes: Vec<DomainTaskScope>,
    /// Target response byte ceiling (`24,576` compact soft ceiling, `49,152` full ceiling, or explicit test cap).
    pub response_max_bytes: usize,
    /// Optional hard response envelope byte cap (`ResponsePolicy.max_output_bytes` when `response_max_bytes` is a soft ceiling).
    pub hard_max_bytes: Option<usize>,
    /// Whether `detail="full"` was explicitly requested.
    pub full_detail: bool,
    /// Compact inspection commands for pre-task/predecessor proof artifacts when omitted from `pre_task_slice`.
    pub proof_pointers: Vec<String>,
    /// Precomputed live budget of a budget-enforced task gate.
    pub budget: Option<BudgetStatus>,
    /// Optional relative path to the persisted full Markdown claim snapshot, reserved before budget checks.
    pub full_claim_path: Option<String>,
}

impl ClaimContextRequest {
    /// Hard response envelope ceiling for the entire `ClaimResp` (`hard_max_bytes` override or `response_max_bytes`).
    pub(crate) fn effective_hard_max_bytes(&self) -> usize {
        self.hard_max_bytes.unwrap_or(self.response_max_bytes)
    }

    /// Hard Tier 1 cap on mandatory metadata, `contract`, and `guidance` (`limits.max_guidance_bytes.min(response_hard_cap)`).
    pub(crate) fn tier1_cap(&self) -> usize {
        self.profile
            .limits
            .max_guidance_bytes
            .min(self.effective_hard_max_bytes())
    }

    /// Soft target ceiling for optional Tiers 2–6, never exceeding `effective_hard_max_bytes()`.
    pub(crate) fn optional_target_cap(&self) -> usize {
        Lens::optional_target_cap(
            self.response_max_bytes,
            self.effective_hard_max_bytes(),
            self.full_detail,
        )
    }

    /// Byte ceiling for recording `omitted_sections`: uses `optional_target_cap()` when Tier 1 fits,
    /// and expands to `effective_hard_max_bytes()` when mandatory Tier 1 exceeds `optional_target_cap()`.
    pub(crate) fn omitted_budget_cap(&self, tier1_bytes: usize) -> usize {
        Lens::omitted_budget_cap(
            tier1_bytes,
            self.optional_target_cap(),
            self.effective_hard_max_bytes(),
        )
    }
}

/// Budgeted response payload returned by `claim` and rendered for role runner `stdin`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ClaimResp {
    /// Active run identifier.
    pub run_id: RunId,
    /// Claimed node cursor.
    pub node_cursor: NodeCursor,
    /// Active claim revision.
    pub claim_revision: u32,
    /// Active contract/scope revision.
    pub contract_revision: u32,
    /// Claiming worker identity.
    pub worker_id: WorkerId,
    /// Assigned worktree directory.
    pub worktree: String,
    /// Candidate tree OID at claim admission.
    pub candidate_tree: TreeOid,
    /// Suggested inspection command (`acdd show <node_cursor> --run <run_id>`).
    pub inspect_cmd: String,
    /// True when a prior rejection route with `reset_context: true` requires discarding cached worker context.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub context_reset_required: bool,
    /// Cumulative rejected build/review cycles of the owning task against `limits.max_review_cycles`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub review_cycles: Option<ReviewCycles>,
    /// Live production net-LOC budget of a budget-enforced task gate.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub budget: Option<BudgetStatus>,
    /// Agent session reuse decision (`fresh` or `reuse`) evaluated from `AgentReusePolicy`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session_action: Option<crate::types::SessionAction>,
    /// Human-readable reason for `session_action`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session_reason: Option<String>,
    /// Tier 1: Mandatory contract/task specification excerpt.
    pub contract: Value,
    /// Tier 1: Mandatory resolved guidance entries (never truncated; fails with `GuidanceBudgetExceeded` on hard-cap overflow).
    pub guidance: Vec<Value>,
    /// Tier 2: Optional resolved `swarm.over` / run `inputs` payload.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub inputs: Option<Value>,
    /// Tier 2: Unresolved findings and failed trace log tail.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unresolved_findings: Option<Value>,
    /// Tier 3: Pre-task architectural slice for this task.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pre_task_slice: Option<Value>,
    /// Tier 4: Completed dependency task receipts.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub dependency_receipts: Vec<Value>,
    /// Tier 5: Blackboard notes/blockers/decisions (up to 8 x 1200 chars).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub blackboard: Vec<Value>,
    /// Tier 6: Dynamic `DomainProvider` context lenses in YAML declaration order.
    #[serde(default, skip_serializing_if = "Map::is_empty")]
    pub context_lenses: Map<String, Value>,
    /// Lower-priority sections omitted due to `response_max_bytes`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub omitted_sections: Vec<String>,
    /// True when assembled under `detail="full"` budget.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub full_detail: bool,
    /// CLI inspection pointers for omitted pre-task / predecessor proofs.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub omitted_proof_pointers: Vec<String>,
    /// Relative path to the persisted full Markdown claim snapshot (`.acdd/run/<run_id>/claim-<lowercase_slug>-<sha12>-r<rev>.md`, up to 48-byte lowercase ASCII slug + first 12 hex chars of SHA-256 over the original case-sensitive `node_id` + `-r<claim_revision>`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub full_claim_path: Option<String>,
    /// Serialized response byte size.
    pub total_bytes: usize,
}

impl ClaimResp {
    pub(super) fn attach_findings(&mut self, payload: Value) {
        self.unresolved_findings = Some(payload);
    }

    pub(super) fn attach_pre_task_slice(&mut self, slice: Value) {
        self.pre_task_slice = Some(slice);
    }

    pub(super) fn set_omitted_proof_pointers(&mut self, pointers: Vec<String>) {
        self.omitted_proof_pointers = pointers;
    }

    pub(super) fn push_dependency_receipt(&mut self, receipt: Value) {
        self.dependency_receipts.push(receipt);
    }

    pub(super) fn push_blackboard_entry(&mut self, entry: Value) {
        self.blackboard.push(entry);
    }

    /// Clear `full_claim_path` and recompute `total_bytes` when persistence is skipped or superseded.
    pub fn clear_full_claim_path(&mut self) {
        self.full_claim_path = None;
        self.settle_total_bytes();
    }

    /// Inserts a packed lens with each `section`-tagged item moved into that lens-level array; returns its bytes.
    pub(super) fn insert_context_lens(&mut self, key: String, mut lens: Value) -> usize {
        let items = (lens.get_mut("items").and_then(Value::as_array_mut)).map(std::mem::take);
        let mut sections = std::collections::BTreeMap::<String, Vec<Value>>::new();
        for mut item in items.unwrap_or_default() {
            let section = item.as_object_mut().and_then(|o| o.remove("section"));
            let name = section.as_ref().and_then(Value::as_str).unwrap_or("items");
            sections.entry(name.to_owned()).or_default().push(item);
        }
        for (name, entries) in sections {
            lens[name] = Value::Array(entries);
        }
        let bytes = acdd_core::format::json::estimate_json_bytes(&lens);
        self.context_lenses.insert(key, lens);
        bytes
    }
}

/// Fallback baseline reference from a single [`GateNodeRecord`] without snapshot history.
pub(crate) fn baseline_ref_from_node_record(node: &GateNodeRecord) -> Option<String> {
    let primary = node.baseline_commit.as_ref().map(ToString::to_string);
    let secondary = node.claim_tree_ref();
    match node.isolation {
        crate::types::IsolationMode::InPlace => secondary.or(primary),
        crate::types::IsolationMode::Worktree => primary.or(secondary),
    }
}

/// Canonical git baseline reference:
/// - Root gates (`task_ref` is `None`) prefer the run's immutable `target_base_commit` when
///   present so checks after mutating root gates compare against the pre-run baseline in both
///   `worktree` and `in_place` modes.
/// - Task gates use `baseline_commit` for `worktree` and earliest task `claim_tree` for `in_place`.
pub(crate) fn baseline_ref_for_node(
    snapshot: &RunGraphSnapshot,
    node: &GateNodeRecord,
) -> Option<String> {
    if node.task_ref.is_none() {
        if let Some(base) = snapshot.run.target_base_commit.as_ref() {
            return Some(base.to_string());
        }
    }
    if node.isolation == crate::types::IsolationMode::Worktree {
        return baseline_ref_from_node_record(node);
    }
    let parent_task = node
        .parent_id
        .as_ref()
        .and_then(|pid| snapshot.nodes.iter().find(|n| n.node_id == *pid));
    let earliest = snapshot
        .claims
        .iter()
        .enumerate()
        .filter(|(_, c)| {
            !c.claim_tree.as_str().bytes().all(|b| b == b'0')
                && (c.node_id == node.node_id
                    || node.task_ref.as_ref().is_some_and(|tr| {
                        snapshot
                            .nodes
                            .iter()
                            .any(|n| n.node_id == c.node_id && n.task_ref.as_ref() == Some(tr))
                    }))
        })
        .min_by(|(ia, a), (ib, b)| {
            (
                a.claimed_at.as_str(),
                a.claim_revision,
                a.claim_id.unwrap_or(i64::MAX),
                *ia,
            )
                .cmp(&(
                    b.claimed_at.as_str(),
                    b.claim_revision,
                    b.claim_id.unwrap_or(i64::MAX),
                    *ib,
                ))
        })
        .map(|(_, c)| c.claim_tree.to_string());
    earliest
        .or_else(|| parent_task.and_then(|p| p.claim_tree_ref()))
        .or_else(|| baseline_ref_from_node_record(node))
}
