//! Gate definitions, reusable templates, raw YAML gate patches, and swarm blocks.

use super::commands_proofs::{CheckRef, ContextEntry, GateGuidanceRef, ProofDef};
use super::common::{PatchField, DEFAULT_MAX_ATTEMPTS};
use super::save::SavePolicy;
use acdd_core::errors::{AcddError, ErrorCode};
use acdd_core::format::canonical_json_sha256;
use acdd_core::ids::{GateId, GateSelector};
use acdd_core::{GateMode, SwarmDef, SwarmSupervisorDef, WithSource};
use serde::de::{self, Deserializer};
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// Reusable subgraph template declared in `profile.gate_templates`.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct GateTemplate {
    /// Child gates instantiated by this template.
    pub gates: Vec<RawGateDef>,
    /// Default command slot inherited by expanded gates if unset.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub command: Option<String>,
    /// Guidance slots/inline entries attached by default.
    pub guidance: Vec<GateGuidanceRef>,
    /// Default `max_attempts` override.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub max_attempts: Option<u32>,
}

/// Resolved gate node definition inside a `ResolvedWorkflow`.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct GateDef {
    /// Gate identifier.
    pub id: String,
    /// Optional agent assigned to execute/review this gate.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub agent: Option<String>,
    /// Optional coordinator agent bound to `thread_id = <container_cursor>` on container/swarm nodes.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub coordinator: Option<String>,
    /// Container execution mode (`linear` or `parallel`).
    pub mode: GateMode,
    /// Maximum concurrent child gates/shards admitted simultaneously (`mode: parallel` / `swarm:`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub max_concurrency: Option<usize>,
    /// Optional named command slot from `profile.commands`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub command: Option<String>,
    /// Optional domain action `<domain>.<action>`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub call: Option<String>,
    /// Optional parameters passed to `call`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub with: Option<Value>,
    /// Domain check verifiers (`[<domain>.<check>]`).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub checks: Vec<CheckRef>,
    /// Domain context lenses (`[<domain>.<lens>]` or `{ context, with }`).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub context: Vec<ContextEntry>,
    /// Nested child gates (making this node a container).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub gates: Vec<GateDef>,
    /// First-class dynamic `swarm:` executor (`over`, `gates`, `max_concurrency`, `supervisor?`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub swarm: Option<SwarmDef<GateDef>>,
    /// Template name expanded into this gate (retained for diagnostics).
    #[serde(rename = "use", skip_serializing_if = "Option::is_none")]
    pub use_template: Option<String>,
    /// Conditional predicate (`when:`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub when: Option<String>,
    /// Declared proof contract (`none` when omitted).
    pub proof: ProofDef,
    /// Optional per-gate tool allowlist override (`None` inherits `profile.default_tools`; `Some([])` clears).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tools: Option<Vec<String>>,
    /// Tools referenced in `tools_remove` patches, retained strictly for fail-closed validation.
    #[serde(skip)]
    pub(crate) tools_removed_for_validation: Vec<String>,
    /// Guidance slot references and/or inline entries.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub guidance: Vec<GateGuidanceRef>,
    /// Review contour names required on `proof: review`.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub contours: Vec<String>,
    /// Explicit admitted write scope globs for this gate (e.g. `polish`).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub scope: Vec<String>,
    /// Mutually exclusive persistence policy (`none | readonly | snapshot | commit | handoff`).
    pub save: SavePolicy,
    /// Maximum failure/rejection attempts before escalation (`>= 1`, default `3`).
    pub max_attempts: u32,
    /// Gate selectors whose claiming worker must differ from this gate's worker.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub independent_from: Vec<GateSelector>,
    /// Predecessor gates whose accepted candidate snapshots must match at submit.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub need: Vec<GateSelector>,
    /// Target sibling gate activated on pass.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pass: Option<GateId>,
    /// Target sibling gate activated on reject/failure.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fail: Option<GateId>,
    /// Target sibling gate activated on `architectural_drift` rejection.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fail_drift: Option<GateId>,
}

impl PartialEq for GateDef {
    fn eq(&self, other: &Self) -> bool {
        self.id == other.id
            && self.agent == other.agent
            && self.coordinator == other.coordinator
            && self.mode == other.mode
            && self.max_concurrency == other.max_concurrency
            && self.command == other.command
            && self.call == other.call
            && self.with == other.with
            && self.checks == other.checks
            && self.context == other.context
            && self.gates == other.gates
            && self.swarm == other.swarm
            && self.use_template == other.use_template
            && self.when == other.when
            && self.proof == other.proof
            && self.tools == other.tools
            && self.guidance == other.guidance
            && self.contours == other.contours
            && self.scope == other.scope
            && self.save == other.save
            && self.max_attempts == other.max_attempts
            && self.independent_from == other.independent_from
            && self.need == other.need
            && self.pass == other.pass
            && self.fail == other.fail
            && self.fail_drift == other.fail_drift
    }
}

impl Default for GateDef {
    fn default() -> Self {
        Self {
            id: String::new(),
            agent: None,
            coordinator: None,
            mode: GateMode::Linear,
            max_concurrency: None,
            command: None,
            call: None,
            with: None,
            checks: Vec::new(),
            context: Vec::new(),
            gates: Vec::new(),
            swarm: None,
            use_template: None,
            when: None,
            proof: ProofDef::default(),
            tools: None,
            tools_removed_for_validation: Vec::new(),
            guidance: Vec::new(),
            contours: Vec::new(),
            scope: Vec::new(),
            save: SavePolicy::default(),
            max_attempts: DEFAULT_MAX_ATTEMPTS,
            independent_from: Vec::new(),
            need: Vec::new(),
            pass: None,
            fail: None,
            fail_drift: None,
        }
    }
}

impl GateDef {
    /// Compute the deterministic RFC-8785 SHA-256 digest of this resolved `GateDef`.
    pub fn definition_digest(&self) -> Result<String, AcddError> {
        let value = serde_json::to_value(self).map_err(|err| {
            AcddError::new(
                ErrorCode::WorkflowSchemaInvalid,
                format!("failed to serialize GateDef for digest: {err}"),
            )
        })?;
        Ok(canonical_json_sha256(&value))
    }

    /// Returns `true` if this entry represents a dynamic `swarm:` executor.
    pub fn is_swarm(&self) -> bool {
        self.swarm.is_some()
    }
}

/// Raw `swarm:` executor block in YAML supporting patch overrides.
#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct RawSwarmDef {
    /// Collection source expression (`spec.tasks | blueprint.tasks`, `input.channels`, `{ count }`, `{ items, args }`).
    pub over: PatchField<WithSource>,
    /// Child gates or patch items inside this swarm block.
    pub gates: PatchField<Vec<RawGateItem>>,
    /// Maximum concurrent shards admitted simultaneously.
    pub max_concurrency: PatchField<usize>,
    /// Lazy supervisor configuration.
    pub supervisor: PatchField<SwarmSupervisorDef>,
}

/// Raw gate entry in a YAML profile supporting patch cursors, `after`/`before`, `tools_add`/`tools_remove`, and `null` clearing.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct RawGateDef {
    /// Gate ID or patch cursor (`"implement.build"`, `"blueprint_synthesis.review"`).
    pub id: Option<String>,
    /// Patch insertion anchor: insert new gate immediately after `<gate_id>`.
    pub after: Option<String>,
    /// Patch insertion anchor: insert new gate immediately before `<gate_id>`.
    pub before: Option<String>,
    /// Agent assignment.
    #[serde(skip_serializing)]
    pub agent: PatchField<String>,
    /// Coordinator agent assignment.
    #[serde(skip_serializing)]
    pub coordinator: PatchField<String>,
    /// Container execution mode (`linear` or `parallel`).
    #[serde(skip_serializing)]
    pub mode: PatchField<GateMode>,
    /// Maximum concurrency for `mode: parallel`.
    #[serde(skip_serializing)]
    pub max_concurrency: PatchField<usize>,
    /// Command slot assignment.
    #[serde(skip_serializing)]
    pub command: PatchField<String>,
    /// Domain action `<domain>.<action>`.
    #[serde(skip_serializing)]
    pub call: PatchField<String>,
    /// Action input parameters.
    #[serde(skip_serializing)]
    pub with: PatchField<Value>,
    /// Domain checks list.
    #[serde(skip_serializing)]
    pub checks: PatchField<Vec<CheckRef>>,
    /// Domain context lenses list.
    #[serde(skip_serializing)]
    pub context: PatchField<Vec<ContextEntry>>,
    /// Nested child gates / patches.
    #[serde(skip_serializing)]
    pub gates: PatchField<Vec<RawGateItem>>,
    /// Dynamic `swarm:` executor block.
    #[serde(skip_serializing)]
    pub swarm: Option<RawSwarmDef>,
    /// Template reference (`use:`).
    #[serde(rename = "use", skip_serializing)]
    pub use_template: PatchField<String>,
    /// Conditional `when:` expression.
    #[serde(skip_serializing)]
    pub when: PatchField<String>,
    /// Proof definition.
    #[serde(skip_serializing)]
    pub proof: PatchField<ProofDef>,
    /// Full replacement for `tools`.
    #[serde(skip_serializing)]
    pub tools: PatchField<Vec<String>>,
    /// Incremental additions to inherited `tools` (or `default_tools`).
    #[serde(skip_serializing)]
    pub tools_add: Vec<String>,
    /// Incremental removals from inherited `tools` (or `default_tools`).
    #[serde(skip_serializing)]
    pub tools_remove: Vec<String>,
    /// Guidance slots/inline entries.
    #[serde(skip_serializing)]
    pub guidance: PatchField<Vec<GateGuidanceRef>>,
    /// Review contour names.
    #[serde(skip_serializing)]
    pub contours: PatchField<Vec<String>>,
    /// Explicit admitted scope globs.
    #[serde(skip_serializing)]
    pub scope: PatchField<Vec<String>>,
    /// Persistence variant override.
    #[serde(skip_serializing)]
    pub save: PatchField<SavePolicy>,
    /// Retry limit override.
    #[serde(skip_serializing)]
    pub max_attempts: PatchField<u32>,
    /// Independence selector list.
    #[serde(skip_serializing)]
    pub independent_from: PatchField<Vec<GateSelector>>,
    /// Predecessor snapshot dependency list.
    #[serde(skip_serializing)]
    pub need: PatchField<Vec<GateSelector>>,
    /// Pass transition target.
    #[serde(skip_serializing)]
    pub pass: PatchField<GateId>,
    /// Fail transition target.
    #[serde(skip_serializing)]
    pub fail: PatchField<GateId>,
    /// Architectural-drift fail transition target.
    #[serde(skip_serializing)]
    pub fail_drift: PatchField<GateId>,
}

/// Single element in a YAML `gates:` sequence: either a gate/patch object or `<id>: null` deletion.
#[derive(Debug, Clone, PartialEq)]
pub enum RawGateItem {
    /// Gate definition, container, `swarm:` container, or patch object.
    Gate(Box<RawGateDef>),
    /// Explicit gate deletion (`- <id_or_cursor>: null`) permitted inside `gates_patch`.
    Delete(String),
}

impl<'de> Deserialize<'de> for RawGateItem {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        let val = serde_yaml::Value::deserialize(deserializer)?;
        let serde_yaml::Value::Mapping(ref map) = val else {
            return Err(de::Error::custom("each gates entry must be a YAML mapping"));
        };
        if map.len() == 1 {
            if let Some((serde_yaml::Value::String(key), serde_yaml::Value::Null)) =
                map.iter().next()
            {
                if key.is_empty() {
                    return Err(de::Error::custom(format!(
                        "invalid gate deletion target '{key}'"
                    )));
                }
                GateSelector::from_str_or_err(key).map_err(de::Error::custom)?;
                return Ok(Self::Delete(key.clone()));
            }
        }
        let gate: RawGateDef = serde_yaml::from_value(val).map_err(de::Error::custom)?;
        Ok(Self::Gate(Box::new(gate)))
    }
}

trait GateSelectorExt {
    fn from_str_or_err(raw: &str) -> Result<GateSelector, String>;
}

impl GateSelectorExt for GateSelector {
    fn from_str_or_err(raw: &str) -> Result<GateSelector, String> {
        raw.parse::<GateSelector>().map_err(|e| e.to_string())
    }
}
