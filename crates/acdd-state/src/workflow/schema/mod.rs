//! Version-2 `WorkflowDef` schema definitions, patch types, and strict `deny_unknown_fields` deserialization.

mod agents;
mod commands_proofs;
mod common;
mod gates;
mod save;

pub use agents::*;
pub use commands_proofs::*;
pub use common::*;
pub use gates::*;
pub use save::*;

use super::limits::{ResourceLimits, ResourceLimitsPatch};
use crate::types::SaveAction;
use acdd_core::errors::{AcddError, ErrorCode};
use acdd_core::format::canonical_json_string;
use acdd_core::subsystems::SubsystemRegistry;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

/// Strictly parsed single version-2 profile YAML document (`#[serde(deny_unknown_fields)]`).
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WorkflowDef {
    /// Schema version (must equal `2`).
    pub version: u32,
    /// Optional inheritance source (`base | code | audit | none | <path>[:<sha256_prefix>]`).
    #[serde(default)]
    pub inherit: Option<String>,
    /// Field-wise Git policy overrides.
    #[serde(default)]
    pub git: Option<GitPolicyPatch>,
    /// Top-level default save action for terminal root gate (`none | commit`).
    #[serde(default)]
    pub save: PatchField<SaveAction>,
    /// Allowed task tags (`"default"` is always implicitly permitted).
    #[serde(default)]
    pub tags: PatchField<BTreeSet<String>>,
    /// Declarative project-protected path globs.
    #[serde(default)]
    pub protected_paths: PatchField<Vec<String>>,
    /// Default MCP tool allowlist inherited by gates omitting `tools:`.
    #[serde(default)]
    pub default_tools: PatchField<Vec<String>>,
    /// Key-wise agent definitions (`null` deletes an inherited agent).
    #[serde(default)]
    pub agents: BTreeMap<String, Option<AgentPatch>>,
    /// Key-wise command slot definitions (`null` deletes an inherited command).
    #[serde(default)]
    pub commands: BTreeMap<String, Option<CommandDef>>,
    /// Key-wise path-pattern command argument mappings (`null` deletes a key).
    #[serde(default)]
    pub scope_args_by_pattern: BTreeMap<String, Option<String>>,
    /// Key-wise named proof schema catalog (`null` deletes an entry).
    #[serde(default)]
    pub proofs: BTreeMap<String, Option<ProofCatalogDef>>,
    /// Key-wise guidance slot catalog (`null` deletes a slot).
    #[serde(default)]
    pub guidance: BTreeMap<String, Option<GuidanceEntry>>,
    /// Key-wise named documentation path globs (`null` deletes an inherited path entry).
    #[serde(default)]
    pub paths: BTreeMap<String, Option<Vec<String>>>,
    /// Key-wise review contour catalog (`null` deletes a contour).
    #[serde(default)]
    pub contours: BTreeMap<String, Option<ContourDef>>,
    /// Key-wise reusable gate templates (`null` deletes a template).
    #[serde(default)]
    pub gate_templates: BTreeMap<String, Option<GateTemplate>>,
    /// Subsystem/domain enablement overrides.
    #[serde(default)]
    pub modules: Option<SubsystemRegistryPatch>,
    /// Field-wise resource limit overrides.
    #[serde(default)]
    pub limits: Option<ResourceLimitsPatch>,
    /// Ordered root gates and `swarm:` containers replacing inherited gates.
    #[serde(default)]
    pub gates: Option<Vec<RawGateItem>>,
    /// Targeted patch entries modifying inherited gates by ID, cursor, `after:`/`before:`, or `<id>: null`.
    #[serde(default)]
    pub gates_patch: Option<Vec<RawGateItem>>,
}

/// Fully resolved, inherited, and template-expanded `WorkflowDef` persisted in `runs.profile_json`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct ResolvedWorkflow {
    /// Workflow schema version (`2`).
    pub version: u32,
    /// Resolved workflow identifier (e.g. `"base"`, `"code"`, `"documentation"`, or workspace relative path).
    #[serde(alias = "profile_id")]
    pub workflow_id: String,
    /// Resolved Git isolation/worktree policy.
    pub git: GitPolicy,
    /// Default terminal root-gate persistence action.
    pub save: SaveAction,
    /// Admitted tags (`"default"` is always included).
    pub tags: BTreeSet<String>,
    /// Protected path globs forbidding agent writes.
    pub protected_paths: Vec<String>,
    /// Default tool allowlist inherited by gates that omit `tools:`.
    pub default_tools: Vec<String>,
    /// Resolved agent definitions.
    pub agents: BTreeMap<String, AgentDef>,
    /// Resolved command slots.
    pub commands: BTreeMap<String, CommandDef>,
    /// Workflow-level path-pattern scope arguments.
    pub scope_args_by_pattern: BTreeMap<String, String>,
    /// Resolved proof schema catalog.
    pub proofs: BTreeMap<String, ProofCatalogDef>,
    /// Resolved guidance slot catalog.
    pub guidance: BTreeMap<String, GuidanceEntry>,
    /// Resolved named documentation path globs (`paths.<name>`).
    #[serde(default)]
    pub paths: BTreeMap<String, Vec<String>>,
    /// Resolved review contour catalog.
    pub contours: BTreeMap<String, ContourDef>,
    /// Resolved gate templates (already expanded into `gates`).
    pub gate_templates: BTreeMap<String, GateTemplate>,
    /// Resolved subsystem/domain enablement registry.
    pub modules: SubsystemRegistry,
    /// Resolved resource and timeout limits.
    pub limits: ResourceLimits,
    /// Resolved ordered workflow gate graph.
    pub gates: Vec<GateDef>,
}

impl Default for ResolvedWorkflow {
    fn default() -> Self {
        Self {
            version: 2,
            workflow_id: "code".to_owned(),
            git: GitPolicy::default(),
            save: SaveAction::Commit,
            tags: BTreeSet::from(["default".to_owned()]),
            protected_paths: Vec::new(),
            default_tools: Vec::new(),
            agents: BTreeMap::new(),
            commands: BTreeMap::new(),
            scope_args_by_pattern: BTreeMap::new(),
            proofs: BTreeMap::new(),
            guidance: BTreeMap::new(),
            paths: BTreeMap::new(),
            contours: BTreeMap::new(),
            gate_templates: BTreeMap::new(),
            modules: SubsystemRegistry::default(),
            limits: ResourceLimits::default(),
            gates: Vec::new(),
        }
    }
}

impl ResolvedWorkflow {
    /// Return the effective tool allowlist for `gate`, falling back to `self.default_tools` when `gate.tools` is `None`.
    pub fn effective_tools<'a>(&'a self, gate: &'a GateDef) -> &'a [String] {
        gate.tools.as_deref().unwrap_or(&self.default_tools)
    }

    /// Project coordinator-facing dispatch metadata for `gate` at `cursor`.
    pub fn gate_dispatch_info(
        &self,
        cursor: impl Into<String>,
        gate: &GateDef,
        include_guidance: bool,
    ) -> GateDispatchInfo {
        let agent_def = gate.agent.as_deref().and_then(|name| self.agents.get(name));
        GateDispatchInfo {
            cursor: cursor.into(),
            agent: gate.agent.clone(),
            mode: agent_def.map(|r| r.mode),
            reuse: agent_def.map(|r| r.reuse.clone()),
            models: agent_def.map(|r| r.models.clone()).unwrap_or_default(),
            guidance: if include_guidance {
                agent_def.and_then(|r| r.guidance.clone())
            } else {
                None
            },
            command: gate.command.clone(),
            call: gate.call.clone(),
        }
    }

    /// Build the ordered compact coordinator dispatch plan across all executable gates in this workflow.
    pub fn dispatch_plan(&self) -> Vec<GateDispatchInfo> {
        let mut out = Vec::new();
        self.collect_dispatch_plan(&self.gates, None, &mut out);
        out
    }

    fn collect_dispatch_plan(
        &self,
        gates: &[GateDef],
        prefix: Option<&str>,
        out: &mut Vec<GateDispatchInfo>,
    ) {
        for gate in gates {
            let cursor = match prefix {
                Some(p) => format!("{p}.{}", gate.id),
                None => gate.id.clone(),
            };
            if let Some(ref swarm) = gate.swarm {
                if swarm.gates.is_empty() {
                    out.push(self.gate_dispatch_info(cursor, gate, false));
                } else {
                    self.collect_dispatch_plan(&swarm.gates, Some(&cursor), out);
                }
                continue;
            }
            if gate.gates.is_empty() {
                out.push(self.gate_dispatch_info(cursor, gate, false));
            } else {
                self.collect_dispatch_plan(&gate.gates, Some(&cursor), out);
            }
        }
    }

    /// Serialize this resolved workflow into canonical JSON for storage in `runs.profile_json`.
    pub fn to_canonical_json(&self) -> Result<String, AcddError> {
        let value = serde_json::to_value(self).map_err(|err| {
            AcddError::new(
                ErrorCode::WorkflowSchemaInvalid,
                format!("failed to serialize ResolvedWorkflow: {err}"),
            )
        })?;
        Ok(canonical_json_string(&value))
    }
}

/// Parse a YAML string strictly into a `WorkflowDef`.
pub fn parse_workflow(yaml: &str) -> Result<WorkflowDef, AcddError> {
    let parsed: WorkflowDef = serde_yaml::from_str(yaml).map_err(|err| {
        let msg = err.to_string();
        let acdd_err = AcddError::new(
            ErrorCode::WorkflowSchemaInvalid,
            format!("invalid v2 workflow YAML: {msg}"),
        );
        if msg.contains("`specs`") || msg.contains("`roadmap`") {
            acdd_err.with_hint(
                "Configure 'specs' and 'roadmap' in acdd.yaml; workflow YAML files must not declare 'specs' or 'roadmap' keys",
            )
        } else {
            acdd_err
        }
    })?;
    if parsed.version != 2 {
        return Err(AcddError::new(
            ErrorCode::WorkflowSchemaInvalid,
            format!(
                "unsupported workflow version {}; expected version: 2",
                parsed.version
            ),
        ));
    }
    if parsed.gates.is_some() && parsed.gates_patch.is_some() {
        return Err(AcddError::new(
            ErrorCode::WorkflowSchemaInvalid,
            "'gates' and 'gates_patch' cannot both be declared in the same workflow layer",
        ));
    }
    if parsed.gates_patch.is_some() && matches!(parsed.inherit.as_deref(), None | Some("none")) {
        return Err(AcddError::new(
            ErrorCode::WorkflowSchemaInvalid,
            "'gates_patch' requires inheriting a parent workflow via 'inherit'",
        ));
    }
    Ok(parsed)
}
