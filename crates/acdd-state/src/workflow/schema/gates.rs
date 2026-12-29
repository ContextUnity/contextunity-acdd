//! Gate definitions, reusable templates, raw YAML gate patches, and swarm blocks.

use super::commands_proofs::{CheckRef, ContextEntry, GateGuidanceRef, ProofDef};
use super::common::{PatchField, DEFAULT_MAX_ATTEMPTS};
use super::save::SavePolicy;
use crate::types::RejectionKind;
use crate::workflow::when::normalize_optional_when;
use acdd_core::contracts::ids::{GateId, GateSelector};
use acdd_core::errors::{AcddError, ErrorCode};
use acdd_core::format::json::canonical_json_sha256;
use acdd_core::{GateMode, SwarmDef, SwarmSupervisorDef, WithSource};
use serde::de::{self, Deserializer, MapAccess, SeqAccess, Visitor};
use serde::{Deserialize, Serialize, Serializer};
use serde_json::Value;
use std::collections::BTreeSet;
use std::fmt;

/// Single ordered route entry inside [`FailRouting::Routes`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FailRouteEntry {
    /// Rejection kind matched by this route.
    pub kind: RejectionKind,
    /// Target sibling gate ID activated on match.
    pub to: GateId,
    /// When `true`, marks cached worker context for reset on the resumed gate.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub reset_context: bool,
}

/// Declarative gate rejection routing (`fail: <gate>` or priority-ordered `fail: { <kind>: <target> }`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FailRouting {
    /// Compact scalar fallback (`fail: build`) routing any rejection kind without context reset.
    Scalar(GateId),
    /// Priority-ordered declarative route list preserving YAML declaration order.
    Routes(Vec<FailRouteEntry>),
}

impl FailRouting {
    /// Return all target gate IDs referenced by this routing policy.
    pub fn target_gates(&self) -> Vec<&GateId> {
        match self {
            Self::Scalar(id) => vec![id],
            Self::Routes(entries) => entries.iter().map(|e| &e.to).collect(),
        }
    }
}

impl Serialize for FailRouting {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        match self {
            Self::Scalar(id) => serializer.serialize_str(id.as_str()),
            // Serialize as an ordered array so canonical JSON key sorting never scrambles barrier priority.
            Self::Routes(entries) => entries.serialize(serializer),
        }
    }
}

impl<'de> Deserialize<'de> for FailRouting {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        #[derive(Deserialize)]
        #[serde(deny_unknown_fields)]
        struct TargetObj {
            to: GateId,
            #[serde(default)]
            reset_context: bool,
        }

        #[derive(Deserialize)]
        #[serde(untagged)]
        enum TargetRepr {
            Gate(GateId),
            Object(TargetObj),
        }

        fn finish_routes<E: de::Error>(entries: Vec<FailRouteEntry>) -> Result<FailRouting, E> {
            if entries.is_empty() {
                return Err(de::Error::custom("fail route map cannot be empty"));
            }
            let mut seen = BTreeSet::new();
            for entry in &entries {
                if !seen.insert(&entry.kind) {
                    return Err(de::Error::custom(format!(
                        "duplicate fail route for rejection kind '{}'",
                        entry.kind
                    )));
                }
            }
            Ok(FailRouting::Routes(entries))
        }

        struct FailRoutingVisitor;

        impl<'de> Visitor<'de> for FailRoutingVisitor {
            type Value = FailRouting;

            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("a gate ID string or non-empty declarative fail route map")
            }

            fn visit_str<E: de::Error>(self, v: &str) -> Result<Self::Value, E> {
                GateId::new(v).map(FailRouting::Scalar).map_err(E::custom)
            }

            fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Self::Value, A::Error> {
                let mut entries = Vec::new();
                while let Some(entry) = seq.next_element::<FailRouteEntry>()? {
                    entries.push(entry);
                }
                finish_routes(entries)
            }

            fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
                let mut entries = Vec::new();
                while let Some((kind, target)) = map.next_entry::<RejectionKind, TargetRepr>()? {
                    let (to, reset_context) = match target {
                        TargetRepr::Gate(to) => (to, false),
                        TargetRepr::Object(obj) => (obj.to, obj.reset_context),
                    };
                    entries.push(FailRouteEntry {
                        kind,
                        to,
                        reset_context,
                    });
                }
                finish_routes(entries)
            }
        }

        deserializer.deserialize_any(FailRoutingVisitor)
    }
}

/// Predecessor requirement in a gate's `need:` list: a single selector or an `any_of` group.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NeedRequirement {
    /// Single required predecessor selector (`need: [build]`).
    Single(GateSelector),
    /// Satisfied when at least one `Completed` member matches the live tree (`need: [{ any_of: [review, quick_fix] }]`).
    AnyOf {
        /// Alternative predecessor selectors.
        any_of: Vec<GateSelector>,
    },
}

impl NeedRequirement {
    /// Return all predecessor selectors referenced by this requirement.
    pub fn selectors(&self) -> &[GateSelector] {
        match self {
            Self::Single(sel) => std::slice::from_ref(sel),
            Self::AnyOf { any_of } => any_of.as_slice(),
        }
    }
}

impl Serialize for NeedRequirement {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        match self {
            Self::Single(sel) => sel.serialize(serializer),
            Self::AnyOf { any_of } => {
                use serde::ser::SerializeMap;
                let mut map = serializer.serialize_map(Some(1))?;
                map.serialize_entry("any_of", any_of)?;
                map.end()
            }
        }
    }
}

impl<'de> Deserialize<'de> for NeedRequirement {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        struct NeedRequirementVisitor;

        impl<'de> Visitor<'de> for NeedRequirementVisitor {
            type Value = NeedRequirement;

            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("a gate selector string or a map `{ any_of: [<selector>, ...] }`")
            }

            fn visit_str<E: de::Error>(self, v: &str) -> Result<Self::Value, E> {
                v.parse::<GateSelector>()
                    .map(NeedRequirement::Single)
                    .map_err(E::custom)
            }

            fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
                let mut any_of: Option<Vec<GateSelector>> = None;
                while let Some(key) = map.next_key::<String>()? {
                    if key != "any_of" {
                        return Err(de::Error::unknown_field(&key, &["any_of"]));
                    }
                    if any_of.is_some() {
                        return Err(de::Error::duplicate_field("any_of"));
                    }
                    let vals = map.next_value::<Vec<GateSelector>>()?;
                    if vals.is_empty() {
                        return Err(de::Error::custom("need.any_of cannot be empty"));
                    }
                    any_of = Some(vals);
                }
                let any_of = any_of.ok_or_else(|| de::Error::missing_field("any_of"))?;
                Ok(NeedRequirement::AnyOf { any_of })
            }
        }

        deserializer.deserialize_any(NeedRequirementVisitor)
    }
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

/// Single normalized domain action call (`<domain>.<action>` + optional `with:` params).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CallRef {
    /// Qualified action identifier (`<domain>.<action>`).
    pub call: String,
    /// Optional parameters passed to `call`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub with: Option<Value>,
}

/// Entry inside a `call: [...]` list: either `"<domain>.<action>"` or `{ call, with? }`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum CallEntry {
    /// Shorthand scalar action string.
    Scalar(String),
    /// Structured call entry with optional `with:` parameters.
    Object(CallRef),
}

impl CallEntry {
    /// Normalize this entry into a [`CallRef`].
    pub fn into_call_ref(self) -> CallRef {
        match self {
            Self::Scalar(call) => CallRef { call, with: None },
            Self::Object(c) => c,
        }
    }
}

/// Raw YAML representation of `call:` supporting both scalar `<ext>.<action>` and ordered list forms.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum RawCallSpec {
    /// Scalar action identifier (`call: ext.action`).
    Scalar(String),
    /// Ordered sequence of action calls (`call: [ext.a, { call: ext.b, with: ... }]`).
    List(Vec<CallEntry>),
}

/// Reference to a gate executor (`agent`, `command`, `call`, or custom executor identifier).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct ExecutorRef(pub String);

impl ExecutorRef {
    /// Borrow the executor identifier as `&str`.
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// Parallel container retry policy (`retry: all | failed_only`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ParallelRetryPolicy {
    /// Reset all non-skipped child shards when the parallel barrier fails.
    #[default]
    All,
    /// Reset only rejected child shards, keeping passed siblings `Completed` and `Skipped` nodes untouched.
    FailedOnly,
}

impl ParallelRetryPolicy {
    /// Return `true` when this policy is the default ([`Self::All`]).
    pub fn is_all(&self) -> bool {
        *self == Self::All
    }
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
    /// Retry policy for `mode: parallel` containers (`all` or `failed_only`).
    #[serde(default, skip_serializing_if = "ParallelRetryPolicy::is_all")]
    pub retry: ParallelRetryPolicy,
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
    /// Normalized ordered domain action calls (mirrors scalar `call` + `with` when single).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub calls: Vec<CallRef>,
    /// Optional explicit executor reference for this gate.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub executor: Option<ExecutorRef>,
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
    /// Contour keys required when the gate's proof schema declares `contours`.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub contours: Vec<String>,
    /// Explicit admitted write scope globs for this gate (e.g. `polish`).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub scope: Vec<String>,
    /// Protected path globs explicitly exempted for this gate (must be covered by non-empty `scope:`).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub allow_protected_paths: Vec<String>,
    /// Mutually exclusive persistence policy (`none | readonly | snapshot | commit | handoff`).
    pub save: SavePolicy,
    /// True when `in_place` isolation neutralized `save: commit` -> `readonly`
    /// (Git commit is suppressed, while the gate still mutates workspace files).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub mutates_workspace: bool,
    /// Maximum failure/rejection attempts before escalation (`>= 1`, default `3`).
    pub max_attempts: u32,
    /// Gate selectors whose claiming worker must differ from this gate's worker.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub independent_from: Vec<GateSelector>,
    /// Predecessor gates whose accepted candidate snapshots must match at submit.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub need: Vec<NeedRequirement>,
    /// Target sibling gate activated on pass.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pass: Option<GateId>,
    /// Declarative rejection/failure routing (`fail: <gate>` or ordered `fail: { <kind>: ... }`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fail: Option<FailRouting>,
    /// Recovery sibling gate activated with `reset_context: true` when `max_attempts` is exhausted below `limits.max_review_cycles`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub on_exhausted: Option<GateId>,
}

impl PartialEq for GateDef {
    fn eq(&self, other: &Self) -> bool {
        self.id == other.id
            && self.agent == other.agent
            && self.coordinator == other.coordinator
            && self.mode == other.mode
            && self.retry == other.retry
            && self.max_concurrency == other.max_concurrency
            && self.command == other.command
            && self.call == other.call
            && self.with == other.with
            && self.calls == other.calls
            && self.executor == other.executor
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
            && self.allow_protected_paths == other.allow_protected_paths
            && self.save == other.save
            && self.mutates_workspace == other.mutates_workspace
            && self.max_attempts == other.max_attempts
            && self.independent_from == other.independent_from
            && self.need == other.need
            && self.pass == other.pass
            && self.fail == other.fail
            && self.on_exhausted == other.on_exhausted
    }
}

impl Default for GateDef {
    fn default() -> Self {
        Self {
            id: String::new(),
            agent: None,
            coordinator: None,
            mode: GateMode::Linear,
            retry: ParallelRetryPolicy::All,
            max_concurrency: None,
            command: None,
            call: None,
            with: None,
            calls: Vec::new(),
            executor: None,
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
            allow_protected_paths: Vec::new(),
            save: SavePolicy::default(),
            mutates_workspace: false,
            max_attempts: DEFAULT_MAX_ATTEMPTS,
            independent_from: Vec::new(),
            need: Vec::new(),
            pass: None,
            fail: None,
            on_exhausted: None,
        }
    }
}

fn has_domain_prefix(qualified: &str, domain: &str) -> bool {
    qualified
        .split_once('.')
        .is_some_and(|(prefix, _)| prefix == domain)
}

fn context_belongs_to_domain(
    qualified: &str,
    domain: &str,
    collection_context_domain: Option<&str>,
) -> bool {
    has_domain_prefix(qualified, domain)
        || (collection_context_domain == Some(domain)
            && (has_domain_prefix(qualified, "paths") || has_domain_prefix(qualified, "specs")))
}

/// Whether the MCP `tool` belongs to the capability `domain`.
pub(crate) fn tool_belongs_to_domain(tool: &str, domain: &str) -> bool {
    if acdd_core::subsystems::SubsystemRegistry::subsystem_for_tool(tool) == Some(domain) {
        return true;
    }
    if !acdd_core::ports::is_builtin_mcp_tool(tool) {
        if let Some((prefix, _)) = tool.split_once('_') {
            return prefix == domain;
        }
    }
    false
}

impl GateDef {
    /// Applies the scalar fields of a gate patch; the resolver owns gate-tree (`gates`, `swarm`) and tool
    /// add/remove bookkeeping.
    pub(crate) fn apply_patch_fields(&mut self, raw: &RawGateDef) -> Result<(), AcddError> {
        raw.agent.apply_to_option(&mut self.agent, Clone::clone);
        raw.coordinator
            .apply_to_option(&mut self.coordinator, Clone::clone);
        raw.mode.clone().apply(&mut self.mode, || GateMode::Linear);
        raw.retry
            .clone()
            .apply(&mut self.retry, ParallelRetryPolicy::default);
        raw.max_concurrency
            .apply_to_option(&mut self.max_concurrency, |v| *v);
        raw.command.apply_to_option(&mut self.command, Clone::clone);
        match &raw.call {
            PatchField::Unset => {
                if !matches!(raw.with, PatchField::Unset) {
                    raw.with.apply_to_option(&mut self.with, Clone::clone);
                    if let Some(first) = self.calls.first_mut() {
                        first.with = self.with.clone();
                    }
                }
            }
            PatchField::Clear => {
                self.calls.clear();
                self.call = None;
                self.with = None;
            }
            PatchField::Set(RawCallSpec::Scalar(action)) => {
                raw.with.apply_to_option(&mut self.with, Clone::clone);
                self.calls = vec![CallRef {
                    call: action.clone(),
                    with: self.with.clone(),
                }];
                self.call = Some(action.clone());
            }
            PatchField::Set(RawCallSpec::List(entries)) => {
                if !matches!(raw.with, PatchField::Unset | PatchField::Clear) {
                    return Err(AcddError::new(
                        ErrorCode::WorkflowSchemaInvalid,
                        format!(
                            "gate '{}': 'with:' cannot be combined with list form 'call: [...]'",
                            self.id
                        ),
                    ));
                }
                self.calls = entries
                    .iter()
                    .cloned()
                    .map(CallEntry::into_call_ref)
                    .collect();
                self.sync_call_from_calls();
            }
        }
        raw.executor
            .apply_to_option(&mut self.executor, Clone::clone);
        raw.checks.clone().apply(&mut self.checks, Default::default);
        raw.context
            .clone()
            .apply(&mut self.context, Default::default);
        raw.use_template
            .apply_to_option(&mut self.use_template, Clone::clone);
        raw.when.apply_to_option(&mut self.when, Clone::clone);
        self.when = normalize_optional_when(self.when.as_deref())?;
        raw.proof.clone().apply(&mut self.proof, ProofDef::default);
        match &raw.tools {
            PatchField::Unset => {}
            PatchField::Clear => self.tools = Some(Vec::new()),
            PatchField::Set(v) => self.tools = Some(v.clone()),
        }
        raw.guidance
            .clone()
            .apply(&mut self.guidance, Default::default);
        raw.contours
            .clone()
            .apply(&mut self.contours, Default::default);
        raw.scope.clone().apply(&mut self.scope, Default::default);
        raw.allow_protected_paths
            .clone()
            .apply(&mut self.allow_protected_paths, Default::default);
        raw.save.clone().apply(&mut self.save, || SavePolicy::None);
        match &raw.max_attempts {
            PatchField::Unset => {}
            PatchField::Clear => self.max_attempts = DEFAULT_MAX_ATTEMPTS,
            PatchField::Set(v) => self.max_attempts = *v,
        }
        raw.independent_from
            .clone()
            .apply(&mut self.independent_from, Default::default);
        raw.need.clone().apply(&mut self.need, Default::default);
        raw.pass.apply_to_option(&mut self.pass, Clone::clone);
        raw.fail.apply_to_option(&mut self.fail, Clone::clone);
        raw.on_exhausted
            .apply_to_option(&mut self.on_exhausted, Clone::clone);
        Ok(())
    }

    /// Fills `command`, `guidance`, and (unless explicitly set) `max_attempts` from a gate template.
    pub(crate) fn apply_template_defaults(
        &mut self,
        tpl: &GateTemplate,
        max_attempts_explicit: bool,
    ) {
        if self.command.is_none() {
            self.command = tpl.command.clone();
        }
        if self.guidance.is_empty() && !tpl.guidance.is_empty() {
            self.guidance = tpl.guidance.clone();
        }
        if let Some(max_att) = tpl.max_attempts {
            if !max_attempts_explicit {
                self.max_attempts = max_att;
            }
        }
    }

    fn sync_call_from_calls(&mut self) {
        if let Some(first) = self.calls.first() {
            self.call = Some(first.call.clone());
            self.with = first.with.clone();
        } else {
            self.call = None;
            self.with = None;
        }
    }

    /// Removes tools, context, guidance, checks, and `call`/`calls` that belong to disabled capability domains
    /// from this gate (not its children).
    pub(crate) fn strip_disabled_domains(
        &mut self,
        disabled: &BTreeSet<String>,
        collection_context_domain: Option<&str>,
    ) {
        if let Some(tools) = &mut self.tools {
            tools.retain(|tool| !disabled.iter().any(|d| tool_belongs_to_domain(tool, d)));
        }
        self.context.retain(|ctx| {
            !disabled
                .iter()
                .any(|d| context_belongs_to_domain(ctx.as_str(), d, collection_context_domain))
        });
        self.guidance.retain(|g| match g {
            GateGuidanceRef::Slot(slot) => !disabled.iter().any(|d| has_domain_prefix(slot, d)),
            GateGuidanceRef::Inline(_) => true,
        });
        self.checks
            .retain(|chk| !disabled.iter().any(|d| has_domain_prefix(&chk.check, d)));
        let before = self.calls.len();
        self.calls
            .retain(|c| !disabled.iter().any(|d| has_domain_prefix(&c.call, d)));
        if self.calls.len() != before {
            self.sync_call_from_calls();
        } else if self
            .call
            .as_deref()
            .is_some_and(|c| disabled.iter().any(|d| has_domain_prefix(c, d)))
        {
            self.call = None;
            self.with = None;
        }
    }

    /// Downgrades `save: commit` to `readonly` (and stops handoff commits) across this gate subtree
    /// for `in_place` runs, which never commit.
    pub fn neutralize_commit(&mut self) {
        match &mut self.save {
            SavePolicy::Commit(opts) => {
                self.save = SavePolicy::Readonly(opts.clone());
                self.mutates_workspace = true;
            }
            SavePolicy::Handoff(h) => h.commit_scope = false,
            SavePolicy::None | SavePolicy::Readonly(_) | SavePolicy::Snapshot(_) => {}
        }
        for child in &mut self.gates {
            child.neutralize_commit();
        }
        if let Some(sw) = &mut self.swarm {
            sw.for_each_gate_mut(GateDef::neutralize_commit);
        }
    }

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
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct RawSwarmDef {
    /// Collection source expression (`spec.tasks | blueprint.tasks`, `input.channels`, `{ count }`, `{ items, args }`).
    #[serde(skip_serializing_if = "PatchField::is_unset")]
    pub over: PatchField<WithSource>,
    /// Child gates or patch items inside this swarm block.
    #[serde(skip_serializing_if = "PatchField::is_unset")]
    pub gates: PatchField<Vec<RawGateItem>>,
    /// Maximum concurrent shards admitted simultaneously.
    #[serde(skip_serializing_if = "PatchField::is_unset")]
    pub max_concurrency: PatchField<usize>,
    /// Lazy supervisor configuration.
    #[serde(skip_serializing_if = "PatchField::is_unset")]
    pub supervisor: PatchField<SwarmSupervisorDef>,
}

/// Raw gate entry in a YAML profile supporting patch cursors, `after`/`before`, `tools_add`/`tools_remove`, and `null` clearing.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct RawGateDef {
    /// Gate ID or patch cursor (`"implement.build"`, `"blueprint_synthesis.review"`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    /// Patch insertion anchor: insert new gate immediately after `<gate_id>`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub after: Option<String>,
    /// Patch insertion anchor: insert new gate immediately before `<gate_id>`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub before: Option<String>,
    /// Agent assignment.
    #[serde(skip_serializing_if = "PatchField::is_unset")]
    pub agent: PatchField<String>,
    /// Coordinator agent assignment.
    #[serde(skip_serializing_if = "PatchField::is_unset")]
    pub coordinator: PatchField<String>,
    /// Container execution mode (`linear` or `parallel`).
    #[serde(skip_serializing_if = "PatchField::is_unset")]
    pub mode: PatchField<GateMode>,
    /// Parallel container retry policy override (`all` or `failed_only`).
    #[serde(skip_serializing_if = "PatchField::is_unset")]
    pub retry: PatchField<ParallelRetryPolicy>,
    /// Maximum concurrency for `mode: parallel`.
    #[serde(skip_serializing_if = "PatchField::is_unset")]
    pub max_concurrency: PatchField<usize>,
    /// Command slot assignment.
    #[serde(skip_serializing_if = "PatchField::is_unset")]
    pub command: PatchField<String>,
    /// Domain action `<domain>.<action>` or ordered list of calls.
    #[serde(skip_serializing_if = "PatchField::is_unset")]
    pub call: PatchField<RawCallSpec>,
    /// Action input parameters (for scalar `call:` form).
    #[serde(skip_serializing_if = "PatchField::is_unset")]
    pub with: PatchField<Value>,
    /// Optional explicit executor reference.
    #[serde(skip_serializing_if = "PatchField::is_unset")]
    pub executor: PatchField<ExecutorRef>,
    /// Domain checks list.
    #[serde(skip_serializing_if = "PatchField::is_unset")]
    pub checks: PatchField<Vec<CheckRef>>,
    /// Domain context lenses list.
    #[serde(skip_serializing_if = "PatchField::is_unset")]
    pub context: PatchField<Vec<ContextEntry>>,
    /// Nested child gates / patches.
    #[serde(skip_serializing_if = "PatchField::is_unset")]
    pub gates: PatchField<Vec<RawGateItem>>,
    /// Dynamic `swarm:` executor block.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub swarm: Option<RawSwarmDef>,
    /// Template reference (`use:`).
    #[serde(rename = "use", skip_serializing_if = "PatchField::is_unset")]
    pub use_template: PatchField<String>,
    /// Conditional `when:` expression.
    #[serde(skip_serializing_if = "PatchField::is_unset")]
    pub when: PatchField<String>,
    /// Proof definition.
    #[serde(skip_serializing_if = "PatchField::is_unset")]
    pub proof: PatchField<ProofDef>,
    /// Full replacement for `tools`.
    #[serde(skip_serializing_if = "PatchField::is_unset")]
    pub tools: PatchField<Vec<String>>,
    /// Incremental additions to inherited `tools` (or `default_tools`).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub tools_add: Vec<String>,
    /// Incremental removals from inherited `tools` (or `default_tools`).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub tools_remove: Vec<String>,
    /// Guidance slots/inline entries.
    #[serde(skip_serializing_if = "PatchField::is_unset")]
    pub guidance: PatchField<Vec<GateGuidanceRef>>,
    /// Review contour names.
    #[serde(skip_serializing_if = "PatchField::is_unset")]
    pub contours: PatchField<Vec<String>>,
    /// Explicit admitted scope globs.
    #[serde(skip_serializing_if = "PatchField::is_unset")]
    pub scope: PatchField<Vec<String>>,
    /// Protected path globs explicitly exempted for this gate.
    #[serde(skip_serializing_if = "PatchField::is_unset")]
    pub allow_protected_paths: PatchField<Vec<String>>,
    /// Persistence variant override.
    #[serde(skip_serializing_if = "PatchField::is_unset")]
    pub save: PatchField<SavePolicy>,
    /// Retry limit override.
    #[serde(skip_serializing_if = "PatchField::is_unset")]
    pub max_attempts: PatchField<u32>,
    /// Independence selector list.
    #[serde(skip_serializing_if = "PatchField::is_unset")]
    pub independent_from: PatchField<Vec<GateSelector>>,
    /// Predecessor snapshot dependency list.
    #[serde(skip_serializing_if = "PatchField::is_unset")]
    pub need: PatchField<Vec<NeedRequirement>>,
    /// Pass transition target.
    #[serde(skip_serializing_if = "PatchField::is_unset")]
    pub pass: PatchField<GateId>,
    /// Declarative fail transition routing.
    #[serde(skip_serializing_if = "PatchField::is_unset")]
    pub fail: PatchField<FailRouting>,
    /// Recovery sibling target on attempt exhaustion.
    #[serde(skip_serializing_if = "PatchField::is_unset")]
    pub on_exhausted: PatchField<GateId>,
}

/// Single element in a YAML `gates:` sequence: either a gate/patch object or `<id>: null` deletion.
#[derive(Debug, Clone, PartialEq)]
pub enum RawGateItem {
    /// Gate definition, container, `swarm:` container, or patch object.
    Gate(Box<RawGateDef>),
    /// Explicit gate deletion (`- <id_or_cursor>: null`) permitted inside `gates_patch`.
    Delete(String),
}

impl Serialize for RawGateItem {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        match self {
            Self::Gate(gate) => gate.serialize(serializer),
            Self::Delete(key) => {
                use serde::ser::SerializeMap;
                let mut map = serializer.serialize_map(Some(1))?;
                map.serialize_entry(key, &Option::<()>::None)?;
                map.end()
            }
        }
    }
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
