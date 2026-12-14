//! Spec document model: statuses, receipts, subtasks, tasks, and the projected frontmatter shapes.

use crate::deltas::{DeltaSpecView, SpecDelta};
use crate::types::{ExtendedScopeEntry, InvariantsState, SubtaskStatus};
use acdd_core::contracts::ids::{
    CommitOid, GateId, NodeCursor, RunId, SubtaskRef, TaskRef, TreeOid, WorkerId,
};
use acdd_core::errors::{AcddError, ErrorCode};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};

pub(crate) const CORE_SPEC_FIELDS: &[&str] = &[
    "id",
    "title",
    "spec",
    "goal",
    "doc_type",
    "workflow",
    "status",
    "cancellation_reason",
    "depends_on",
    "linked_to",
    "closure",
    "spec_deltas",
];
pub(crate) const CORE_ITEM_FIELDS: &[&str] =
    &["ref", "task_ref", "depends_on", "tags", "status", "receipt"];

/// Lifecycle status of a specification document or task block.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default, Serialize, Deserialize,
)]
#[serde(rename_all = "snake_case")]
pub enum SpecStatus {
    /// Drafted or planned, not yet started.
    #[default]
    Planned,
    /// Actively executing inside a `Run`.
    Active,
    /// Completed and archived.
    Completed,
    /// Explicitly cancelled with a mandatory `cancellation_reason`.
    Cancelled,
}

/// Repository binding entry inside `SpecDocument.repositories`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RepoEntry {
    /// Logical repository alias (`linked_workspaces` key or primary repo name).
    pub name: String,
    /// Required workspace path or linked workspace reference.
    pub path: String,
}

/// Aggregated invariant, decision, deferred finding, and review summary stored in receipts/closures.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ReceiptRollup {
    /// Applicable and verified invariants captured from `gate_nodes.invariants_json`.
    #[serde(default)]
    pub verified_invariants: InvariantsState,
    /// Architectural or implementation decisions recorded during execution.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub decisions: Vec<String>,
    /// Findings explicitly deferred at closure.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub deferred_findings: Vec<String>,
    /// Concise review acceptance summary.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub review_summary: Option<String>,
}

/// Durable task or root-gate delivery receipt stored in archive Markdown and `gate_artifacts`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Receipt {
    /// Owning `Run` identifier.
    pub run_id: RunId,
    /// Cursor of the accepting delivery/handoff gate (serialized as canonical `task:<t>:<g>` / `root:<g>`).
    #[serde(serialize_with = "serialize_node_cursor")]
    #[schemars(with = "String")]
    pub node_cursor: NodeCursor,
    /// Accepting gate identifier.
    pub gate_id: GateId,
    /// Worker identity that submitted the receipt.
    pub worker_id: WorkerId,
    /// Active claim revision at acceptance.
    pub claim_revision: u32,
    /// Active contract/scope revision at acceptance.
    pub contract_revision: u32,
    /// Candidate tree OID accepted by the gate.
    pub candidate_tree: TreeOid,
    /// Scoped commit OID created on delivery (`None` for `snapshot`/`manual`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub committed_oid: Option<CommitOid>,
    /// UTC ISO-8601 acceptance timestamp.
    pub accepted_at: String,
    /// Proof summaries gathered from `need:` predecessor gates.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub need_proofs: BTreeMap<String, Value>,
    /// Rolled-up invariants, decisions, deferred findings, and review summary.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rollup: Option<ReceiptRollup>,
}

fn serialize_node_cursor<S>(cursor: &NodeCursor, serializer: S) -> Result<S::Ok, S::Error>
where
    S: serde::Serializer,
{
    let encoded = cursor.to_node_id().map_err(serde::ser::Error::custom)?;
    serializer.serialize_str(&encoded)
}

/// Run-level closure metadata written into archived spec frontmatter (`closure:`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ClosureSummary {
    /// Terminal spec status (must be `completed`).
    pub status: SpecStatus,
    /// UTC ISO-8601 timestamp when the run archived/closed.
    pub closed_at: String,
    /// Target integration base branch/ref.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target_base: Option<String>,
    /// Target integration base commit OID captured at run start.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target_base_commit: Option<CommitOid>,
    /// Final closing commit OID (`None` when `save.post != commit`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub closed_commit: Option<CommitOid>,
    /// Deterministic map of per-task delivery receipts keyed by `TaskRef`.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub task_receipts: BTreeMap<TaskRef, Receipt>,
    /// Run-wide rollup across all tasks and root gates.
    #[serde(default)]
    pub rollup: ReceiptRollup,
    /// Aggregate run metrics summary.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub metrics_summary: BTreeMap<String, Value>,
}

/// Subtask checklist item inside a `TaskSpec`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Subtask {
    /// Validated subtask identifier.
    pub subtask_ref: SubtaskRef,
    /// Concise subtask title.
    pub title: String,
    /// Current subtask status.
    #[serde(default = "default_subtask_status")]
    pub status: SubtaskStatus,
    /// Mandatory non-empty evidence when `status` is `completed` or `cancelled`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub evidence: Option<String>,
}

fn default_subtask_status() -> SubtaskStatus {
    SubtaskStatus::Pending
}

impl Subtask {
    /// Validate terminal-state invariants (`completed` / `cancelled` require non-empty `evidence`).
    pub fn validate(&self, task_ref: &TaskRef) -> Result<(), AcddError> {
        if matches!(
            self.status,
            SubtaskStatus::Completed | SubtaskStatus::Cancelled
        ) && self
            .evidence
            .as_deref()
            .is_none_or(|ev| ev.trim().is_empty())
        {
            return Err(AcddError::new(
                ErrorCode::SpecSchemaInvalid,
                format!(
                    "task '{task_ref}' subtask '{}' has terminal status '{}' without non-empty evidence",
                    self.subtask_ref, self.status
                ),
            ));
        }
        Ok(())
    }
}

/// Parsed task block (`### task: <ref>` + fenced YAML).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TaskSpec {
    /// Unique task reference within the spec document.
    pub task_ref: TaskRef,
    /// Concise objective/target of this task.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target: Option<String>,
    /// Optional detailed task specification prose.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub spec: Option<String>,
    /// Admitted write scope paths/globs.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub scope: Vec<String>,
    /// Approved scope extensions recorded during execution.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub extended_scope: Vec<ExtendedScopeEntry>,
    /// Prerequisite task references (local `<task_ref>` or external).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub depends_on: Vec<String>,
    /// Task tags for profile `when:` selection (defaults to `["default"]`).
    #[serde(default = "default_task_tags")]
    pub tags: Vec<String>,
    /// Applicable invariant descriptions or IDs.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub invariants: Vec<String>,
    /// Task acceptance criteria.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub acceptance_criteria: Vec<String>,
    /// Monotonic contract revision (`>= 1`).
    #[serde(default = "default_contract_revision")]
    pub contract_revision: u32,
    /// Current task lifecycle status.
    #[serde(default)]
    pub status: SpecStatus,
    /// Ordered subtask items.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub subtasks: Vec<Subtask>,
    /// Delivery receipt recorded upon completion.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub receipt: Option<Receipt>,
}

/// Strictly deserialized fixed core YAML frontmatter of a `SpecDocument`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct SpecCoreFrontmatter {
    pub id: String,
    pub title: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub spec: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub goal: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub doc_type: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub workflow: Option<String>,
    #[serde(default)]
    pub status: SpecStatus,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cancellation_reason: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub depends_on: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub linked_to: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub closure: Option<ClosureSummary>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub spec_deltas: Vec<SpecDelta>,
}

/// Strictly deserialized fixed core YAML inside a `### <item>: <ref>` block.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct TaskCoreYaml {
    #[serde(rename = "ref", default, skip_serializing_if = "Option::is_none")]
    pub item_ref: Option<TaskRef>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub task_ref: Option<TaskRef>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub depends_on: Vec<String>,
    #[serde(default = "default_task_tags")]
    pub tags: Vec<String>,
    #[serde(default)]
    pub status: SpecStatus,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub receipt: Option<Receipt>,
}

pub(super) fn default_task_tags() -> Vec<String> {
    vec!["default".to_owned()]
}

pub(super) fn default_contract_revision() -> u32 {
    1
}

/// Parsed Markdown + YAML specification document (milestone, plan, memory, custom schema, or `--goal` spec).
#[derive(Debug, Clone, PartialEq)]
pub struct SpecDocument {
    /// Specification document identifier (e.g. `AC-008`, `PLAN-001`, `GOAL-r1`).
    pub id: String,
    /// Human-readable specification title.
    pub title: String,
    /// Document classification (`contract` by default, or `spec` type when `doc_type` is omitted).
    pub doc_type: String,
    /// Optional workflow name/path override declared in frontmatter.
    pub workflow: Option<String>,
    /// Document lifecycle status.
    pub status: SpecStatus,
    /// Mandatory reason when `status == Cancelled`.
    pub cancellation_reason: Option<String>,
    /// Spec type selector declared in frontmatter `spec:` (defaults to owning `SpecConfig` or `"contract"`).
    pub spec: Option<String>,
    /// Ephemeral `--goal` narrative text stored in frontmatter `goal:`.
    pub goal: Option<String>,
    /// External/cross-spec dependencies.
    pub depends_on: Vec<String>,
    /// Owning paths or team identifiers (projected from `fields["owners"]`).
    pub owners: Vec<String>,
    /// Document-level invariants (projected from `fields["invariants"]`).
    pub invariants: Vec<String>,
    /// Document-level acceptance criteria (projected from `fields["acceptance_criteria"]`).
    pub acceptance_criteria: Vec<String>,
    /// Optional advisory guidance metadata (projected from `fields["guidance"]`).
    pub guidance: Option<serde_yaml::Value>,
    /// Recommended/required skills (projected from `fields["required_skills"]`).
    pub required_skills: Vec<String>,
    /// Multi-repo bindings (`linked_workspaces`, projected from `fields["repositories"]`).
    pub repositories: Vec<RepoEntry>,
    /// Related documents or plans.
    pub linked_to: Vec<String>,
    /// Archive closure summary populated on terminal completion.
    pub closure: Option<ClosureSummary>,
    /// Declarative `spec_deltas` entries targeting another Spec.
    pub spec_deltas: Vec<SpecDelta>,
    /// `SchemaDef`-validated extra frontmatter fields beyond fixed core fields.
    pub fields: BTreeMap<String, Value>,
    /// Ordered task specifications extracted from `### task: <ref>` sections.
    pub tasks: Vec<TaskSpec>,
    /// Named non-task item collections extracted from `### <item>: <ref>` sections, keyed by collection name.
    pub items: BTreeMap<String, Vec<SpecItem>>,
    /// Markdown body following the YAML frontmatter.
    pub body: String,
    /// Lowercase SHA-256 hex digest of the raw spec source bytes.
    pub digest: String,
}

/// Parsed named item block (`### <item>: <ref>` + fenced YAML) for non-task collections.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SpecItem {
    /// Singular item token declared in the Markdown heading (`### <item>: <ref>`).
    pub item: String,
    /// Unique item reference within the specification document.
    pub item_ref: TaskRef,
    /// Optional prerequisite references declared inside the item block.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub depends_on: Vec<String>,
    /// Item tags (defaults to `["default"]` when omitted).
    #[serde(default = "default_task_tags")]
    pub tags: Vec<String>,
    /// Current item lifecycle status.
    #[serde(default)]
    pub status: SpecStatus,
    /// Optional completion receipt recorded on the item.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub receipt: Option<Receipt>,
    /// `SchemaDef`-validated extra YAML fields beyond fixed core item keys.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub fields: BTreeMap<String, Value>,
}

impl SpecDocument {
    /// Collect every item reference across `tasks` and named `items` collections.
    pub fn all_item_refs(&self) -> BTreeSet<&str> {
        self.tasks
            .iter()
            .map(|t| t.task_ref.as_str())
            .chain(self.items.values().flatten().map(|i| i.item_ref.as_str()))
            .collect()
    }

    /// Return `true` when `item_ref` matches any task in `tasks` or any item in `items`.
    pub fn has_item(&self, item_ref: &str) -> bool {
        self.item_status(item_ref).is_some()
    }

    /// Return the lifecycle status of a matching task or named item, if present.
    pub fn item_status(&self, item_ref: &str) -> Option<SpecStatus> {
        if let Some(task) = self.tasks.iter().find(|t| t.task_ref.as_str() == item_ref) {
            return Some(task.status);
        }
        self.items
            .values()
            .flatten()
            .find(|item| item.item_ref.as_str() == item_ref)
            .map(|item| item.status)
    }

    /// Return the `depends_on` entries for a matching task or named item, if present.
    pub fn item_depends_on(&self, item_ref: &str) -> Option<&[String]> {
        if let Some(task) = self.tasks.iter().find(|t| t.task_ref.as_str() == item_ref) {
            return Some(&task.depends_on);
        }
        self.items
            .values()
            .flatten()
            .find(|item| item.item_ref.as_str() == item_ref)
            .map(|item| item.depends_on.as_slice())
    }
}

/// Per-task runtime state applied when rendering a final archive Markdown document.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ArchiveTaskUpdate {
    /// Final task lifecycle status.
    pub status: SpecStatus,
    /// Final extended scope entries accumulated via `extend_scope`.
    pub extended_scope: Vec<ExtendedScopeEntry>,
    /// Final subtasks with terminal evidence.
    pub subtasks: Vec<Subtask>,
    /// Accepted delivery receipt (if completed).
    pub receipt: Option<Receipt>,
}

/// Input payload for `render_archive_markdown`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ArchiveRenderInput {
    /// Closure summary written into frontmatter `closure:`.
    pub closure: ClosureSummary,
    /// Per-task updates keyed by `TaskRef`.
    pub tasks: BTreeMap<TaskRef, ArchiveTaskUpdate>,
}

/// Compute lowercase hex SHA-256 digest of raw specification bytes.
pub(crate) fn compute_spec_digest(raw: &str) -> String {
    acdd_core::format::sha256_hex(raw.as_bytes())
}

impl DeltaSpecView for SpecDocument {
    fn delta_spec_id(&self) -> &str {
        &self.id
    }

    fn delta_spec_digest(&self) -> &str {
        &self.digest
    }

    fn delta_spec_deltas(&self) -> &[SpecDelta] {
        &self.spec_deltas
    }

    fn delta_field(&self, field: &str) -> Option<&Value> {
        self.fields.get(field)
    }

    fn delta_named_entries(&self, field: &str) -> Option<Vec<(&str, Value)>> {
        if let Some(items) = self.items.get(field) {
            return Some(
                items
                    .iter()
                    .map(|item| {
                        let mut map: serde_json::Map<String, Value> =
                            item.fields.clone().into_iter().collect();
                        map.insert("status".to_owned(), serde_json::json!(item.status));
                        map.insert("tags".to_owned(), serde_json::json!(item.tags));
                        map.insert("depends_on".to_owned(), serde_json::json!(item.depends_on));
                        (item.item_ref.as_str(), Value::Object(map))
                    })
                    .collect(),
            );
        }
        if field == "tasks"
            && (!self.tasks.is_empty() || self.spec.as_deref().unwrap_or("contract") == "contract")
        {
            return Some(
                self.tasks
                    .iter()
                    .map(|task| {
                        (
                            task.task_ref.as_str(),
                            serde_json::json!({
                                "target": task.target,
                                "spec": task.spec,
                                "scope": task.scope,
                                "status": task.status,
                                "tags": task.tags,
                                "depends_on": task.depends_on,
                                "invariants": task.invariants,
                                "subtasks": task.subtasks,
                                "acceptance_criteria": task.acceptance_criteria,
                            }),
                        )
                    })
                    .collect(),
            );
        }
        None
    }
}
