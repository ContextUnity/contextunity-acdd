//! Version-2 `WorkflowDef` schema definitions, patch types, and strict `deny_unknown_fields` deserialization.

use super::limits::{ResourceLimits, ResourceLimitsPatch};
use crate::types::{IsolationMode, SaveAction, WorktreeLifecycle};
use acdd_core::errors::{AcddError, ErrorCode};
use acdd_core::format::{canonical_json_sha256, canonical_json_string};
use acdd_core::ids::{GateId, GateSelector};
use acdd_core::schema::SchemaDef;
use acdd_core::subsystems::{SubsystemPreset, SubsystemRegistry};
use acdd_core::{
    AgentReusePolicy, GateMode, SwarmDef, SwarmSupervisorDef, WithSource,
};
use schemars::JsonSchema;
use serde::de::{self, Deserializer};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

/// Default maximum gate retry/cycle attempts when omitted on a `GateDef`.
pub const DEFAULT_MAX_ATTEMPTS: u32 = 3;

/// Three-state patch wrapper distinguishing omitted (`Unset`), explicit `null` (`Clear`), and value (`Set`).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum PatchField<T> {
    /// Key was omitted in YAML; keep inherited value.
    #[default]
    Unset,
    /// Key was explicitly set to `null`; clear inherited value to `None`/empty.
    Clear,
    /// Key was explicitly set to a non-null value.
    Set(T),
}

impl<T> PatchField<T> {
    /// Apply this patch to an `Option<U>` target using `map_fn`.
    pub fn apply_to_option<U>(&self, target: &mut Option<U>, map_fn: impl FnOnce(&T) -> U) {
        match self {
            Self::Unset => {}
            Self::Clear => *target = None,
            Self::Set(val) => *target = Some(map_fn(val)),
        }
    }
}

impl<'de, T: Deserialize<'de>> Deserialize<'de> for PatchField<T> {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        match Option::<T>::deserialize(deserializer)? {
            None => Ok(Self::Clear),
            Some(v) => Ok(Self::Set(v)),
        }
    }
}

/// Flexible Git isolation and worktree policy (`git:`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct GitPolicy {
    /// Workspace isolation strategy (`worktree` or `in_place`).
    pub isolation: IsolationMode,
    /// Worktree lifecycle ownership (`manual` or `managed`).
    pub worktrees: WorktreeLifecycle,
}

impl Default for GitPolicy {
    fn default() -> Self {
        Self {
            isolation: IsolationMode::Worktree,
            worktrees: WorktreeLifecycle::Manual,
        }
    }
}

/// Field-wise patch representation for `git:`.
#[derive(Debug, Clone, PartialEq, Eq, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct GitPolicyPatch {
    /// Override `git.isolation`.
    pub isolation: Option<IsolationMode>,
    /// Override `git.worktrees`.
    pub worktrees: Option<WorktreeLifecycle>,
}

/// Execution mode for a configured role.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum RoleExecutionMode {
    /// Run the role as a separate worker/subagent.
    #[default]
    Subagent,
    /// Run the role inline in the active session.
    Inline,
}

impl fmt::Display for RoleExecutionMode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Subagent => "subagent",
            Self::Inline => "inline",
        })
    }
}

/// Model recommendation entry within a `RoleDef` (`"model"`, `"model:reasoning"`, or `{ model, reasoning? }`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, JsonSchema)]
pub struct ModelSpec {
    /// Model identifier.
    pub model: String,
    /// Optional reasoning effort level.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reasoning: Option<String>,
}

impl fmt::Display for ModelSpec {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.reasoning {
            Some(reasoning) => write!(f, "{}:{reasoning}", self.model),
            None => f.write_str(&self.model),
        }
    }
}

/// Compact coordinator-facing dispatch metadata for a gate (`acdd start` / `acdd next`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct GateDispatchInfo {
    /// Runtime node cursor (`NextResp`) or profile gate path (`StartResp`, e.g. `tasks.build`).
    pub cursor: String,
    /// Assigned agent name (`None` for mechanical command/call gates).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent: Option<String>,
    /// Execution mode (`inline` or `subagent`) when `agent` is configured.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mode: Option<RoleExecutionMode>,
    /// Session reuse policy when `agent` is configured.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reuse: Option<AgentReusePolicy>,
    /// Ordered recommended models (`model` or `model:reasoning`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub models: Vec<ModelSpec>,
    /// Coordinator-facing agent guidance (`agents.<name>.guidance`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub guidance: Option<String>,
    /// Effective command slot name when the gate executes a command.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub command: Option<String>,
    /// Domain action (`<domain>.<action>`) when the gate invokes a provider call.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub call: Option<String>,
}

impl<'de> Deserialize<'de> for ModelSpec {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        #[derive(Deserialize)]
        #[serde(deny_unknown_fields)]
        struct MapRepr {
            model: String,
            #[serde(default)]
            reasoning: Option<String>,
        }

        #[derive(Deserialize)]
        #[serde(untagged)]
        enum Repr {
            Str(String),
            Map(MapRepr),
        }

        match Repr::deserialize(deserializer)? {
            Repr::Str(s) => {
                let trimmed = s.trim();
                if trimmed.is_empty() {
                    return Err(de::Error::custom("model identifier cannot be empty"));
                }
                if let Some((model, reasoning)) = trimmed.split_once(':') {
                    let m = model.trim();
                    let r = reasoning.trim();
                    if m.is_empty() || r.is_empty() {
                        return Err(de::Error::custom(
                            "model string with ':' requires non-empty model and reasoning",
                        ));
                    }
                    Ok(Self {
                        model: m.to_owned(),
                        reasoning: Some(r.to_owned()),
                    })
                } else {
                    Ok(Self {
                        model: trimmed.to_owned(),
                        reasoning: None,
                    })
                }
            }
            Repr::Map(MapRepr { model, reasoning }) => {
                let m = model.trim();
                if m.is_empty() {
                    return Err(de::Error::custom("model identifier cannot be empty"));
                }
                let reasoning = reasoning
                    .map(|r| r.trim().to_owned())
                    .filter(|r| !r.is_empty());
                Ok(Self {
                    model: m.to_owned(),
                    reasoning,
                })
            }
        }
    }
}

/// Agent definition controlling execution mode, reuse policy, models, and external runner.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct AgentDef {
    /// Execution mode (`subagent` or `inline`).
    pub mode: RoleExecutionMode,
    /// Structured session reuse policy (`never | on_reject | always` or `{ policy, max_reuses?, max_context_tokens? }`).
    pub reuse: AgentReusePolicy,
    /// Ordered model recommendations.
    pub models: Vec<ModelSpec>,
    /// Advisory agent guidance text.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub guidance: Option<String>,
    /// Optional external runner command template for `acdd run`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub runner: Option<String>,
    /// Optional prompt template rendered to the runner's stdin.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub prompt_template: Option<String>,
}

/// Field-wise patch for `AgentDef`.
#[derive(Debug, Clone, PartialEq, Eq, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct AgentPatch {
    /// Override `mode`.
    pub mode: PatchField<RoleExecutionMode>,
    /// Override `reuse`.
    pub reuse: PatchField<AgentReusePolicy>,
    /// Replace `models`.
    pub models: PatchField<Vec<ModelSpec>>,
    /// Override or clear `guidance`.
    pub guidance: PatchField<String>,
    /// Override or clear `runner`.
    pub runner: PatchField<String>,
    /// Override or clear `prompt_template`.
    pub prompt_template: PatchField<String>,
}

/// Configuration of test-target filtering (`test_filter:`) on a command definition.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(untagged)]
pub enum TestFilterConfig {
    /// Explicitly enable (`true`, using `"{test}"`) or disable (`false`) `--test`.
    Enabled(bool),
    /// Filter template containing `{test}` (e.g. `"-- {test}"` or `"{test}"`).
    Template(String),
}

impl<'de> Deserialize<'de> for TestFilterConfig {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        #[derive(Deserialize)]
        #[serde(untagged)]
        enum Helper {
            Bool(bool),
            Str(String),
        }

        match Helper::deserialize(deserializer)? {
            Helper::Bool(b) => Ok(Self::Enabled(b)),
            Helper::Str(s) => Ok(Self::Template(s)),
        }
    }
}

/// Detailed shell command configuration.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DetailedCommandDef {
    /// Shell command template (may contain at most one `{test_filter}`).
    pub command: String,
    /// Optional human-readable description.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    /// Optional per-command timeout override in seconds.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub timeout_seconds: Option<u64>,
    /// Optional `--test` filter template or boolean flag.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub test_filter: Option<TestFilterConfig>,
    /// Optional path-pattern to `{scope_target}` argument mappings.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub scope_args_by_pattern: BTreeMap<String, String>,
}

/// Pattern-matched command entry preserving YAML declaration order.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PatternCommandEntry {
    /// Workspace-relative glob pattern matched against node scope paths.
    pub pattern: String,
    /// Shell command template executed when this pattern wins.
    pub command: String,
    /// Optional description.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    /// Optional timeout override in seconds.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub timeout_seconds: Option<u64>,
    /// Optional `--test` filter template or boolean flag.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub test_filter: Option<TestFilterConfig>,
    /// Optional path-pattern to `{scope_target}` argument mappings.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub scope_args_by_pattern: BTreeMap<String, String>,
    /// When `true`, runs once after all matched pattern invocations instead of competing per path.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub post_always: bool,
}

/// Command slot definition (`unbound: true`, `Script`, `Detailed`, or `Pattern`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(untagged)]
pub enum CommandDef {
    /// Abstract command slot declared in `code.yaml` requiring project override before run binding.
    Unbound {
        /// Must be `true`.
        unbound: bool,
        /// Optional description explaining what command to bind.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        description: Option<String>,
    },
    /// Simple shell command string.
    Script(String),
    /// Structured command configuration.
    Detailed(Box<DetailedCommandDef>),
    /// Ordered pattern-matched command entries (selected by glob specificity, then YAML order).
    Pattern(Vec<PatternCommandEntry>),
}

/// Built-in closed proof kinds admitted in `v2` profiles.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProofKind {
    /// No typed proof required beyond gate execution/submission rules.
    None,
    /// Passing command verification proof (`exit_code == 0`).
    Command,
    /// Domain provider `call: <domain>.<action>` proof.
    Call,
    /// Independent cognitive review proof requiring `role` + non-empty `contours`.
    Review,
}

impl ProofKind {
    /// Wire name of this proof kind.
    pub const fn as_str(&self) -> &'static str {
        match self {
            Self::None => "none",
            Self::Command => "command",
            Self::Call => "call",
            Self::Review => "review",
        }
    }

    fn from_name(raw: &str) -> Result<Option<Self>, &'static str> {
        match raw {
            "none" => Ok(Some(Self::None)),
            "command" => Ok(Some(Self::Command)),
            "call" => Ok(Some(Self::Call)),
            "review" => Ok(Some(Self::Review)),
            "contract" => Err(
                "legacy proof kind 'contract' is removed in v0.6.2 (author seam tests in build)",
            ),
            "seam_test" | "delivery" => {
                Err("legacy proof kinds 'seam_test' and 'delivery' are removed in v2 profiles")
            }
            _ => Ok(None),
        }
    }
}

/// Gate proof specification (`none`, `command`, `call`, `review`, catalog name, or `{ scheme }`).
#[derive(Debug, Clone, PartialEq)]
pub enum ProofDef {
    /// Built-in proof behavior (defaults to `ProofKind::None`).
    Kind(ProofKind),
    /// Inline recursive JSON schema (`proof: { scheme: ... }`).
    Scheme {
        /// Evidence schema validated against `--evidence`.
        scheme: Box<SchemaDef>,
    },
    /// Reference to a named schema in `profile.proofs`.
    Named(String),
    /// Catalog proof resolved during profile resolution.
    ResolvedNamed {
        /// Catalog entry name.
        name: String,
        /// Resolved schema from `profile.proofs`.
        schema: Box<SchemaDef>,
    },
}

impl Default for ProofDef {
    fn default() -> Self {
        Self::Kind(ProofKind::None)
    }
}

impl Serialize for ProofDef {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: serde::Serializer,
    {
        match self {
            Self::Kind(k) => serializer.serialize_str(k.as_str()),
            Self::Named(name) | Self::ResolvedNamed { name, .. } => serializer.serialize_str(name),
            Self::Scheme { scheme } => {
                use serde::ser::SerializeMap;
                let mut map = serializer.serialize_map(Some(1))?;
                map.serialize_entry("scheme", scheme)?;
                map.end()
            }
        }
    }
}

impl<'de> Deserialize<'de> for ProofDef {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        #[derive(Deserialize)]
        #[serde(deny_unknown_fields)]
        struct SchemeRepr {
            scheme: Box<SchemaDef>,
        }

        #[derive(Deserialize)]
        #[serde(untagged)]
        enum Repr {
            Null,
            Name(String),
            Scheme(SchemeRepr),
        }

        match Repr::deserialize(deserializer)? {
            Repr::Null => Ok(Self::Kind(ProofKind::None)),
            Repr::Name(raw) => {
                let name = raw.trim();
                if name.is_empty() {
                    return Err(de::Error::custom("proof name cannot be empty"));
                }
                match ProofKind::from_name(name) {
                    Ok(Some(kind)) => Ok(Self::Kind(kind)),
                    Ok(None) => Ok(Self::Named(name.to_owned())),
                    Err(msg) => Err(de::Error::custom(msg)),
                }
            }
            Repr::Scheme(SchemeRepr { scheme }) => Ok(Self::Scheme { scheme }),
        }
    }
}

/// Reusable schema definition in `profile.proofs`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProofCatalogDef {
    /// Human-readable purpose description.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    /// Evidence schema definition.
    pub schema: SchemaDef,
}

/// Guidance slot content in `profile.guidance`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum GuidanceEntry {
    /// Plain text guidance string.
    Text(String),
    /// Structured guidance with description and operational criteria.
    Structured(StructuredGuidance),
}

/// Structured guidance entry with description and criteria list.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StructuredGuidance {
    /// Short purpose statement.
    pub description: String,
    /// Concrete operational criteria.
    #[serde(default)]
    pub criteria: Vec<String>,
}

impl GuidanceEntry {
    /// Render this guidance entry deterministically into Markdown (`###` heading + bullets).
    pub fn render(&self) -> String {
        match self {
            Self::Text(text) => text.clone(),
            Self::Structured(s) => {
                if s.criteria.is_empty() {
                    return format!("### {}", s.description);
                }
                let mut out = format!("### {}\n", s.description);
                for criterion in &s.criteria {
                    out.push_str("\n- ");
                    out.push_str(criterion);
                }
                out
            }
        }
    }
}

/// Guidance item declared on a `GateDef`: either a strict slot key or `{ inline: "..." }`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum GateGuidanceRef {
    /// Strict key lookup into `profile.guidance`.
    Slot(String),
    /// Explicit inline guidance string.
    Inline(InlineGuidance),
}

/// Inline guidance payload `{ inline: "..." }`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct InlineGuidance {
    /// Inline guidance text.
    pub inline: String,
}

/// Review contour criteria definition in `profile.contours`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ContourDef {
    /// Short contour description.
    pub description: String,
    /// Concrete inspection criteria for this contour.
    pub criteria: Vec<String>,
}

/// Domain check reference on a `GateDef` (`"domain.check"` or `{ check, with? }`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct CheckRef {
    /// Qualified check name (`<domain>.<check>`).
    pub check: String,
    /// Optional parameters validated against `CheckCapability.input_schema`.
    #[serde(default = "default_empty_object")]
    pub with: Value,
}

fn default_empty_object() -> Value {
    Value::Object(serde_json::Map::new())
}

impl<'de> Deserialize<'de> for CheckRef {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        #[derive(Deserialize)]
        #[serde(deny_unknown_fields)]
        struct MapRepr {
            check: String,
            #[serde(default = "default_empty_object")]
            with: Value,
        }

        #[derive(Deserialize)]
        #[serde(untagged)]
        enum Helper {
            Str(String),
            Map(MapRepr),
        }

        match Helper::deserialize(deserializer)? {
            Helper::Str(check) => Ok(Self {
                check,
                with: default_empty_object(),
            }),
            Helper::Map(m) => Ok(Self {
                check: m.check,
                with: m.with,
            }),
        }
    }
}

/// Context lens entry on a `GateDef` (`"domain.lens"` shorthand or `{ context, with? }` object).
#[derive(Debug, Clone, PartialEq, Eq, JsonSchema)]
pub struct ContextEntry {
    /// Qualified context reference (`paths.<name>`, `specs.<name>`, or `<domain>.<name>`).
    pub context: String,
    /// Optional parameters validated against `ContextCapability.input_schema`.
    pub with: Value,
}

impl ContextEntry {
    /// Construct a shorthand `ContextEntry` with empty object parameters.
    pub fn new(context: impl Into<String>) -> Self {
        Self {
            context: context.into(),
            with: default_empty_object(),
        }
    }

    /// Return the qualified context reference string.
    pub fn as_str(&self) -> &str {
        &self.context
    }

    /// Return `true` when `with` is null or an empty JSON object `{}`.
    pub fn has_empty_params(&self) -> bool {
        self.with.is_null() || self.with.as_object().is_some_and(serde_json::Map::is_empty)
    }
}

impl From<&str> for ContextEntry {
    fn from(s: &str) -> Self {
        Self::new(s)
    }
}

impl From<String> for ContextEntry {
    fn from(s: String) -> Self {
        Self::new(s)
    }
}

impl PartialEq<str> for ContextEntry {
    fn eq(&self, other: &str) -> bool {
        self.context == other && self.has_empty_params()
    }
}

impl PartialEq<&str> for ContextEntry {
    fn eq(&self, other: &&str) -> bool {
        self == *other
    }
}

impl PartialEq<String> for ContextEntry {
    fn eq(&self, other: &String) -> bool {
        &self.context == other && self.has_empty_params()
    }
}

impl Serialize for ContextEntry {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: serde::Serializer,
    {
        if self.has_empty_params() {
            serializer.serialize_str(&self.context)
        } else {
            use serde::ser::SerializeMap;
            let mut map = serializer.serialize_map(Some(2))?;
            map.serialize_entry("context", &self.context)?;
            map.serialize_entry("with", &self.with)?;
            map.end()
        }
    }
}

impl<'de> Deserialize<'de> for ContextEntry {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        #[derive(Deserialize)]
        #[serde(deny_unknown_fields)]
        struct MapRepr {
            context: String,
            #[serde(default)]
            with: Option<Value>,
        }

        match Value::deserialize(deserializer)? {
            Value::String(context) => Ok(Self {
                context,
                with: default_empty_object(),
            }),
            val @ Value::Object(_) => {
                let m: MapRepr = serde_json::from_value(val).map_err(de::Error::custom)?;
                let with = match m.with {
                    None | Some(Value::Null) => default_empty_object(),
                    Some(other) => other,
                };
                Ok(Self {
                    context: m.context,
                    with,
                })
            }
            _ => Err(de::Error::custom(
                "context entry must be a string or { context, with? } mapping",
            )),
        }
    }
}

/// Scope integration mode for `save: handoff`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum HandoffScopeMode {
    /// Allow pre-handoff polish absorption without rejecting on `TASK_NOT_INTEGRATED`.
    #[default]
    Lazy,
    /// Enforce strict candidate tree matching across all integrated tasks.
    Strict,
    /// Skip scope integration checks at handoff.
    Off,
}

/// Worktree-only commit repacking mode for `save: handoff`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum HandoffRepackMode {
    /// Preserve commits as integrated without repacking.
    #[default]
    None,
    /// Linearize commits without squash.
    Linear,
    /// Squash commits grouped per task.
    ByTask,
    /// Keep only the final integrated commit.
    Last,
    /// Squash all run commits into one commit.
    Squash,
}

/// Options shared by `readonly`, `snapshot`, and `commit` save variants.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct SaveOptions {
    /// Require working tree at submit to match claim tree.
    pub immutable: bool,
    /// Optional workspace-relative report output path rendered on acceptance (`{run_id}`, `{run_name}`, `{gate_id}`, `{spec_id}`).
    #[serde(default, skip_serializing_if = "Option::is_none")] pub report: Option<String>,
}

/// Configuration for terminal `save: handoff`.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct HandoffSaveConfig {
    /// Trigger archive finalization (`root_gate` only).
    pub archive: bool,
    /// Trigger run pruning after archive (`root_gate` only).
    pub prune: bool,
    /// Create a scoped commit on handoff.
    pub commit_scope: bool,
    /// Require working tree at submit to match claim tree.
    pub immutable: bool,
    /// Scope integration mode (`lazy`, `strict`, `off`).
    #[serde(default, skip_serializing_if = "Option::is_none")] pub scope_mode: Option<HandoffScopeMode>,
    /// Worktree-only history repack mode (`none`, `linear`, `by_task`, `last`, `squash`).
    #[serde(default, skip_serializing_if = "Option::is_none")] pub repack: Option<HandoffRepackMode>,
    /// Optional workspace-relative report output path rendered on acceptance.
    #[serde(default, skip_serializing_if = "Option::is_none")] pub report: Option<String>,
}

/// Mutually exclusive persistence variants on a `GateDef` (`none | readonly | snapshot | commit | handoff`).
#[derive(Debug, Clone, PartialEq, Eq, Default, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum SavePolicy {
    /// Lock-free non-mutating execution (zero `repo.lock`, zero Git tree snapshot).
    #[default]
    None,
    /// Read-only verification gate (checks tree without creating commits).
    Readonly(SaveOptions),
    /// Parentless scoped Git checkpoint.
    Snapshot(SaveOptions),
    /// Scoped Git commit on the node's branch (produces durable task receipt).
    Commit(SaveOptions),
    /// Terminal run handoff (integration, archive, prune, commit_scope, repack).
    Handoff(HandoffSaveConfig),
}

impl SavePolicy {
    /// Return `true` when this save policy is `None` (lock-free non-mutating).
    pub fn is_none(&self) -> bool { matches!(self, Self::None) }
    /// Return the underlying `SaveAction` (`None`, `Snapshot`, or `Commit`).
    pub fn post_action(&self) -> SaveAction {
        match self {
            Self::None | Self::Readonly(_) => SaveAction::None,
            Self::Snapshot(_) => SaveAction::Snapshot,
            Self::Commit(_) => SaveAction::Commit,
            Self::Handoff(h) => if h.commit_scope { SaveAction::Commit } else { SaveAction::None },
        }
    }
    /// Return `true` when `immutable: true` is configured.
    pub fn immutable(&self) -> bool {
        match self {
            Self::None => false,
            Self::Readonly(o) | Self::Snapshot(o) | Self::Commit(o) => o.immutable,
            Self::Handoff(h) => h.immutable,
        }
    }
    /// Return `true` when `archive: true` is configured (`handoff` only).
    pub fn archive(&self) -> bool { matches!(self, Self::Handoff(h) if h.archive) }
    /// Return `true` when `prune: true` is configured (`handoff` only).
    pub fn prune(&self) -> bool { matches!(self, Self::Handoff(h) if h.prune) }
    /// Return the optional report template path.
    pub fn report(&self) -> Option<&str> {
        match self {
            Self::None => None,
            Self::Readonly(o) | Self::Snapshot(o) | Self::Commit(o) => o.report.as_deref(),
            Self::Handoff(h) => h.report.as_deref(),
        }
    }
    /// Return `true` when passing this gate produces a durable receipt (`Commit` or `Handoff`).
    pub fn produces_receipt(&self) -> bool { matches!(self, Self::Commit(_) | Self::Handoff(_)) }
    /// Clear `immutable` flag for preflight/staleness probe profiles.
    pub(crate) fn clear_immutable(&mut self) {
        match self { Self::None => {} Self::Readonly(o) | Self::Snapshot(o) | Self::Commit(o) => o.immutable = false, Self::Handoff(h) => h.immutable = false }
    }
}

impl serde::Serialize for SavePolicy {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        use serde::ser::SerializeMap as _;
        if matches!(self, Self::None) { return s.serialize_str("none"); }
        let mut map = s.serialize_map(Some(1))?;
        match self {
            Self::None => unreachable!(),
            Self::Readonly(o) => map.serialize_entry("readonly", o)?,
            Self::Snapshot(o) => map.serialize_entry("snapshot", o)?,
            Self::Commit(o) => map.serialize_entry("commit", o)?,
            Self::Handoff(h) => map.serialize_entry("handoff", h)?,
        }
        map.end()
    }
}

impl<'de> Deserialize<'de> for SavePolicy {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)] #[serde(rename_all = "snake_case")]
        enum ScalarKind { None, Readonly, Snapshot, Commit, Handoff }
        #[derive(Deserialize)] #[serde(deny_unknown_fields, rename_all = "snake_case")]
        enum MapVariant { Readonly(SaveOptions), Snapshot(SaveOptions), Commit(SaveOptions), Handoff(HandoffSaveConfig) }
        #[derive(Deserialize)] #[serde(untagged)]
        enum Helper { Scalar(ScalarKind), Map(MapVariant) }
        Ok(match Helper::deserialize(d)? {
            Helper::Scalar(ScalarKind::None) => Self::None,
            Helper::Scalar(ScalarKind::Readonly) => Self::Readonly(SaveOptions::default()),
            Helper::Scalar(ScalarKind::Snapshot) => Self::Snapshot(SaveOptions::default()),
            Helper::Scalar(ScalarKind::Commit) => Self::Commit(SaveOptions::default()),
            Helper::Scalar(ScalarKind::Handoff) => Self::Handoff(HandoffSaveConfig::default()),
            Helper::Map(MapVariant::Readonly(o)) => Self::Readonly(o),
            Helper::Map(MapVariant::Snapshot(o)) => Self::Snapshot(o),
            Helper::Map(MapVariant::Commit(o)) => Self::Commit(o),
            Helper::Map(MapVariant::Handoff(h)) => Self::Handoff(h),
        })
    }
}

/// Field-wise patch for `SubsystemRegistry` (`modules:`).
#[derive(Debug, Clone, PartialEq, Eq, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct SubsystemRegistryPatch {
    /// Override preset.
    pub preset: Option<SubsystemPreset>,
    /// Replace `enabled` set.
    pub enabled: PatchField<BTreeSet<String>>,
    /// Replace `disabled` set.
    pub disabled: PatchField<BTreeSet<String>>,
    /// Replace `required` set.
    pub required: PatchField<BTreeSet<String>>,
    /// Key-wise merge on `domains` (`null` deletes domain toggle).
    pub domains: BTreeMap<String, Option<bool>>,
}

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
    #[serde(skip_serializing_if = "Option::is_none")] pub agent: Option<String>,
    /// Optional coordinator agent bound to `thread_id = <container_cursor>` on container/swarm nodes.
    #[serde(skip_serializing_if = "Option::is_none")] pub coordinator: Option<String>,
    /// Container execution mode (`linear` or `parallel`).
    pub mode: GateMode,
    /// Maximum concurrent child gates/shards admitted simultaneously (`mode: parallel` / `swarm:`).
    #[serde(skip_serializing_if = "Option::is_none")] pub max_concurrency: Option<usize>,
    /// Optional named command slot from `profile.commands`.
    #[serde(skip_serializing_if = "Option::is_none")] pub command: Option<String>,
    /// Optional domain action `<domain>.<action>`.
    #[serde(skip_serializing_if = "Option::is_none")] pub call: Option<String>,
    /// Optional parameters passed to `call`.
    #[serde(skip_serializing_if = "Option::is_none")] pub with: Option<Value>,
    /// Domain check verifiers (`[<domain>.<check>]`).
    #[serde(skip_serializing_if = "Vec::is_empty")] pub checks: Vec<CheckRef>,
    /// Domain context lenses (`[<domain>.<lens>]` or `{ context, with }`).
    #[serde(skip_serializing_if = "Vec::is_empty")] pub context: Vec<ContextEntry>,
    /// Nested child gates (making this node a container).
    #[serde(skip_serializing_if = "Vec::is_empty")] pub gates: Vec<GateDef>,
    /// First-class dynamic `swarm:` executor (`over`, `gates`, `max_concurrency`, `supervisor?`).
    #[serde(skip_serializing_if = "Option::is_none")] pub swarm: Option<SwarmDef<GateDef>>,
    /// Template name expanded into this gate (retained for diagnostics).
    #[serde(rename = "use", skip_serializing_if = "Option::is_none")] pub use_template: Option<String>,
    /// Conditional predicate (`when:`).
    #[serde(skip_serializing_if = "Option::is_none")] pub when: Option<String>,
    /// Declared proof contract (`none` when omitted).
    pub proof: ProofDef,
    /// Optional per-gate tool allowlist override (`None` inherits `profile.default_tools`; `Some([])` clears).
    #[serde(default, skip_serializing_if = "Option::is_none")] pub tools: Option<Vec<String>>,
    /// Tools referenced in `tools_remove` patches, retained strictly for fail-closed validation.
    #[serde(skip)] pub(crate) tools_removed_for_validation: Vec<String>,
    /// Guidance slot references and/or inline entries.
    #[serde(skip_serializing_if = "Vec::is_empty")] pub guidance: Vec<GateGuidanceRef>,
    /// Review contour names required on `proof: review`.
    #[serde(skip_serializing_if = "Vec::is_empty")] pub contours: Vec<String>,
    /// Explicit admitted write scope globs for this gate (e.g. `polish`).
    #[serde(skip_serializing_if = "Vec::is_empty")] pub scope: Vec<String>,
    /// Mutually exclusive persistence policy (`none | readonly | snapshot | commit | handoff`).
    pub save: SavePolicy,
    /// Maximum failure/rejection attempts before escalation (`>= 1`, default `3`).
    pub max_attempts: u32,
    /// Gate selectors whose claiming worker must differ from this gate's worker.
    #[serde(skip_serializing_if = "Vec::is_empty")] pub independent_from: Vec<GateSelector>,
    /// Predecessor gates whose accepted candidate snapshots must match at submit.
    #[serde(skip_serializing_if = "Vec::is_empty")] pub need: Vec<GateSelector>,
    /// Target sibling gate activated on pass.
    #[serde(skip_serializing_if = "Option::is_none")] pub pass: Option<GateId>,
    /// Target sibling gate activated on reject/failure.
    #[serde(skip_serializing_if = "Option::is_none")] pub fail: Option<GateId>,
    /// Target sibling gate activated on `architectural_drift` rejection.
    #[serde(skip_serializing_if = "Option::is_none")] pub fail_drift: Option<GateId>,
}

impl PartialEq for GateDef {
    fn eq(&self, other: &Self) -> bool {
        self.id == other.id && self.agent == other.agent && self.coordinator == other.coordinator
            && self.mode == other.mode && self.max_concurrency == other.max_concurrency
            && self.command == other.command && self.call == other.call && self.with == other.with
            && self.checks == other.checks && self.context == other.context
            && self.gates == other.gates && self.swarm == other.swarm
            && self.use_template == other.use_template && self.when == other.when
            && self.proof == other.proof && self.tools == other.tools
            && self.guidance == other.guidance && self.contours == other.contours
            && self.scope == other.scope && self.save == other.save
            && self.max_attempts == other.max_attempts
            && self.independent_from == other.independent_from && self.need == other.need
            && self.pass == other.pass && self.fail == other.fail && self.fail_drift == other.fail_drift
    }
}

impl Default for GateDef {
    fn default() -> Self {
        Self {
            id: String::new(), agent: None, coordinator: None, mode: GateMode::Linear,
            max_concurrency: None, command: None, call: None, with: None,
            checks: Vec::new(), context: Vec::new(), gates: Vec::new(), swarm: None,
            use_template: None, when: None, proof: ProofDef::default(), tools: None,
            tools_removed_for_validation: Vec::new(), guidance: Vec::new(),
            contours: Vec::new(), scope: Vec::new(), save: SavePolicy::default(),
            max_attempts: DEFAULT_MAX_ATTEMPTS, independent_from: Vec::new(),
            need: Vec::new(), pass: None, fail: None, fail_drift: None,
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
    #[serde(skip_serializing)] pub agent: PatchField<String>,
    /// Coordinator agent assignment.
    #[serde(skip_serializing)] pub coordinator: PatchField<String>,
    /// Container execution mode (`linear` or `parallel`).
    #[serde(skip_serializing)] pub mode: PatchField<GateMode>,
    /// Maximum concurrency for `mode: parallel`.
    #[serde(skip_serializing)] pub max_concurrency: PatchField<usize>,
    /// Command slot assignment.
    #[serde(skip_serializing)] pub command: PatchField<String>,
    /// Domain action `<domain>.<action>`.
    #[serde(skip_serializing)] pub call: PatchField<String>,
    /// Action input parameters.
    #[serde(skip_serializing)] pub with: PatchField<Value>,
    /// Domain checks list.
    #[serde(skip_serializing)] pub checks: PatchField<Vec<CheckRef>>,
    /// Domain context lenses list.
    #[serde(skip_serializing)] pub context: PatchField<Vec<ContextEntry>>,
    /// Nested child gates / patches.
    #[serde(skip_serializing)] pub gates: PatchField<Vec<RawGateItem>>,
    /// Dynamic `swarm:` executor block.
    #[serde(skip_serializing)] pub swarm: Option<RawSwarmDef>,
    /// Template reference (`use:`).
    #[serde(rename = "use", skip_serializing)] pub use_template: PatchField<String>,
    /// Conditional `when:` expression.
    #[serde(skip_serializing)] pub when: PatchField<String>,
    /// Proof definition.
    #[serde(skip_serializing)] pub proof: PatchField<ProofDef>,
    /// Full replacement for `tools`.
    #[serde(skip_serializing)] pub tools: PatchField<Vec<String>>,
    /// Incremental additions to inherited `tools` (or `default_tools`).
    #[serde(skip_serializing)] pub tools_add: Vec<String>,
    /// Incremental removals from inherited `tools` (or `default_tools`).
    #[serde(skip_serializing)] pub tools_remove: Vec<String>,
    /// Guidance slots/inline entries.
    #[serde(skip_serializing)] pub guidance: PatchField<Vec<GateGuidanceRef>>,
    /// Review contour names.
    #[serde(skip_serializing)] pub contours: PatchField<Vec<String>>,
    /// Explicit admitted scope globs.
    #[serde(skip_serializing)] pub scope: PatchField<Vec<String>>,
    /// Persistence variant override.
    #[serde(skip_serializing)] pub save: PatchField<SavePolicy>,
    /// Retry limit override.
    #[serde(skip_serializing)] pub max_attempts: PatchField<u32>,
    /// Independence selector list.
    #[serde(skip_serializing)] pub independent_from: PatchField<Vec<GateSelector>>,
    /// Predecessor snapshot dependency list.
    #[serde(skip_serializing)] pub need: PatchField<Vec<GateSelector>>,
    /// Pass transition target.
    #[serde(skip_serializing)] pub pass: PatchField<GateId>,
    /// Fail transition target.
    #[serde(skip_serializing)] pub fail: PatchField<GateId>,
    /// Architectural-drift fail transition target.
    #[serde(skip_serializing)] pub fail_drift: PatchField<GateId>,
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
