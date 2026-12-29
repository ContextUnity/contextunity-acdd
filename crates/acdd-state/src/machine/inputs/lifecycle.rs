//! Pure lifecycle, graph-construction, scope-extension, reopen, sync, and profile projection models.

use super::profile::{
    MachineCheckDef, MachineFailRoute, MachineFailRouting, MachineGateDef, MachineGitPolicy,
    MachineProfileInput, MachineProofKind,
};
use crate::types::{GateNodeRecord, TaskDependencyRecord, TransitionPlan};
use crate::workflow::schema::FailRouting;
use crate::workflow::{GateDef, ProofDef, ProofKind, ResolvedWorkflow};
use acdd_core::config::SpecConfig;
use acdd_core::contracts::ids::{
    CommitOid, DepTaskTarget, GateId, NodeCursor, RunId, SubtaskRef, TaskRef, WorkerId,
};
use acdd_core::contracts::schema::SchemaDef;
use acdd_core::errors::{AcddError, ErrorCode};
use acdd_core::platform::telemetry::TraceId;
use acdd_core::spec::{effective_spec_collections, ExtendedScopeEntry, SubtaskStatus};
use acdd_core::SwarmDef;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};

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
    if gate.calls.len() > 1 {
        return Err(AcddError::new(
            ErrorCode::WorkflowSchemaInvalid,
            format!(
                "gate '{}': multi-entry call lists ({} entries) are not yet supported by runtime execution",
                gate.id,
                gate.calls.len()
            ),
        ));
    }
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
        retry: gate.retry,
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::workflow::schema::CallRef;

    #[test]
    fn to_machine_profile_rejects_multi_entry_call_list() {
        let call = |name: &str| CallRef {
            call: name.to_owned(),
            with: None,
        };
        let gate = GateDef {
            id: "multi_call".to_owned(),
            calls: vec![call("ext.a"), call("ext.b")],
            ..GateDef::default()
        };
        let wf = ResolvedWorkflow {
            gates: vec![gate],
            ..ResolvedWorkflow::default()
        };
        let err = to_machine_profile(&wf, None).expect_err("multi-entry call list must fail");
        assert_eq!(err.code, ErrorCode::WorkflowSchemaInvalid);
    }
}
