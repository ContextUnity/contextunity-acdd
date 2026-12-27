//! Typed registries shared by ACDD workflows and workspace adapters.

use crate::errors::{AcddError, ErrorCode};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::str::FromStr;
use std::sync::OnceLock;

/// Typed identifier for built-in ACDD subsystems.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SubsystemId {
    /// Code indexing, AST, and graph query subsystem (`code`, alias `codemap`).
    Code,
    /// Documentation indexing and lookup subsystem (`docs`).
    Docs,
    /// Specification discovery, validation, drafting, and static roadmap subsystem (`spec`).
    Spec,
    /// Task state machine and run lifecycle subsystem (`state`, alias `acdd`).
    State,
    /// Shared run blackboard subsystem (`blackboard`).
    Blackboard,
    /// Reserved memory subsystem (`memory`), inactive unless explicitly enabled.
    Memory,
    /// Architecture and documentation lint subsystem (`lint`); requires `code`.
    Lint,
}

/// One built-in gate check a provider declares.
#[derive(Debug, Clone, Copy)]
pub struct CheckDecl {
    /// Check name within the provider domain.
    pub name: &'static str,
    /// Whether the check result depends on changed paths, so freshness must observe them.
    pub observes_changed_paths: bool,
}

const fn check(name: &'static str) -> CheckDecl {
    CheckDecl {
        name,
        observes_changed_paths: false,
    }
}

/// Static facts one built-in subsystem declares; every surface reads these and nothing else.
#[derive(Debug, Clone, Copy)]
pub struct SubsystemDecl {
    /// Typed identifier (declaration order must match [`SubsystemId`] order).
    pub id: SubsystemId,
    /// Canonical lowercase identifier.
    pub name: &'static str,
    /// Accepted legacy or short aliases.
    pub aliases: &'static [&'static str],
    /// Presets that enable this subsystem; empty means explicit enablement only.
    pub presets: &'static [SubsystemPreset],
    /// Subsystems that must be enabled for this one to be active.
    pub requires: &'static [SubsystemId],
    /// Built-in MCP tools owned by this subsystem.
    pub tools: &'static [ToolId],
    /// `DomainProvider` id this subsystem contributes, if any.
    pub provider_domain: Option<&'static str>,
    /// Built-in `<domain>.<name>` gate checks the provider declares.
    pub checks: &'static [CheckDecl],
    /// Built-in `<domain>.<name>` context lens names the provider declares.
    pub lenses: &'static [&'static str],
    /// Retired `<domain>.<name>` keys that stay reserved so they never parse as rule ids.
    pub retired_keys: &'static [&'static str],
    /// CLI command groups guarded by this subsystem.
    pub cli_groups: &'static [&'static str],
    /// Cargo feature gating this subsystem at compile time (`None` = always compiled).
    pub cargo_feature: Option<&'static str>,
}

use SubsystemPreset::{Full, Index, Spec as SpecPreset, State as StatePreset};

/// The single subsystem declaration table.
pub static SUBSYSTEMS: [SubsystemDecl; 7] = [
    SubsystemDecl {
        id: SubsystemId::Code,
        name: "code",
        aliases: &["codemap"],
        presets: &[Full, Index],
        requires: &[],
        tools: &[
            ToolId::CodeMapOverview,
            ToolId::CodeMapInspect,
            ToolId::CodeMapImpact,
            ToolId::CodeMapAnalyze,
            ToolId::CodeMapExplain,
            ToolId::CodeMapQuery,
            ToolId::AstGrepSearch,
        ],
        provider_domain: Some("code"),
        checks: &[
            check("seam"),
            check("signature_scope"),
            check("claims"),
            check("score"),
            check("diff_bounds"),
        ],
        lenses: &["symbols", "tests", "external_callers", "review_signals"],
        retired_keys: &["lint", "edit_pulse"],
        cli_groups: &["ast", "query"],
        cargo_feature: None,
    },
    SubsystemDecl {
        id: SubsystemId::Docs,
        name: "docs",
        aliases: &[],
        presets: &[Full, Index, SpecPreset],
        requires: &[],
        tools: &[ToolId::GetDoc],
        provider_domain: Some("docs"),
        checks: &[check("links"), check("specs")],
        lenses: &["invariants", "workspace_config"],
        retired_keys: &["adrs", "instructions"],
        cli_groups: &["docs"],
        cargo_feature: None,
    },
    SubsystemDecl {
        id: SubsystemId::Spec,
        name: "spec",
        aliases: &[],
        presets: &[Full, SpecPreset, StatePreset],
        requires: &[],
        tools: &[],
        provider_domain: Some("spec"),
        checks: &[check("deltas_applied")],
        lenses: &[],
        retired_keys: &[],
        cli_groups: &[],
        cargo_feature: None,
    },
    SubsystemDecl {
        id: SubsystemId::State,
        name: "state",
        aliases: &["acdd"],
        presets: &[Full, StatePreset],
        requires: &[],
        tools: &[
            ToolId::AcddState,
            ToolId::AcddClaim,
            ToolId::AcddVerify,
            ToolId::AcddSubmit,
        ],
        provider_domain: None,
        checks: &[],
        lenses: &[],
        retired_keys: &[],
        cli_groups: &[],
        cargo_feature: None,
    },
    SubsystemDecl {
        id: SubsystemId::Blackboard,
        name: "blackboard",
        aliases: &[],
        presets: &[Full, StatePreset],
        requires: &[SubsystemId::State],
        tools: &[ToolId::AcddBlackboard],
        provider_domain: None,
        checks: &[],
        lenses: &[],
        retired_keys: &[],
        cli_groups: &[],
        cargo_feature: None,
    },
    SubsystemDecl {
        id: SubsystemId::Memory,
        name: "memory",
        aliases: &[],
        presets: &[],
        requires: &[],
        tools: &[],
        provider_domain: None,
        checks: &[],
        lenses: &[],
        retired_keys: &[],
        cli_groups: &[],
        cargo_feature: None,
    },
    SubsystemDecl {
        id: SubsystemId::Lint,
        name: "lint",
        aliases: &[],
        presets: &[Full, Index],
        requires: &[SubsystemId::Code],
        tools: &[ToolId::CodeMapLint],
        provider_domain: Some("lint"),
        checks: &[CheckDecl {
            name: "lint",
            observes_changed_paths: true,
        }],
        lenses: &["edit_pulse"],
        retired_keys: &[],
        cli_groups: &["lint"],
        cargo_feature: Some("lint"),
    },
];

/// Declares [`ToolId`] with its stable MCP tool names in one place.
macro_rules! tool_ids {
    ($($(#[$doc:meta])* $variant:ident => $name:literal,)+) => {
        /// Closed identifier of every built-in MCP tool (`SSOT` for tool-name strings).
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
        pub enum ToolId {
            $($(#[$doc])* $variant,)+
        }

        impl ToolId {
            /// Every built-in tool in declaration order.
            pub const ALL: &'static [Self] = &[$(Self::$variant,)+];

            /// Stable wire name of the tool.
            pub const fn as_str(self) -> &'static str {
                match self {
                    $(Self::$variant => $name,)+
                }
            }
        }
    };
}

tool_ids! {
    /// Always-on `acdd_search`.
    AcddSearch => "acdd_search",
    /// Always-on `acdd_read`.
    AcddRead => "acdd_read",
    /// Always-on `acdd_guide`.
    AcddGuide => "acdd_guide",
    /// `code_map_overview`.
    CodeMapOverview => "code_map_overview",
    /// `code_map_inspect`.
    CodeMapInspect => "code_map_inspect",
    /// `code_map_impact`.
    CodeMapImpact => "code_map_impact",
    /// `code_map_analyze`.
    CodeMapAnalyze => "code_map_analyze",
    /// `code_map_explain`.
    CodeMapExplain => "code_map_explain",
    /// `code_map_query`.
    CodeMapQuery => "code_map_query",
    /// `ast_grep_search`.
    AstGrepSearch => "ast_grep_search",
    /// `get_doc`.
    GetDoc => "get_doc",
    /// `acdd_state`.
    AcddState => "acdd_state",
    /// `acdd_claim`.
    AcddClaim => "acdd_claim",
    /// `acdd_verify`.
    AcddVerify => "acdd_verify",
    /// `acdd_submit`.
    AcddSubmit => "acdd_submit",
    /// `acdd_blackboard`.
    AcddBlackboard => "acdd_blackboard",
    /// `code_map_lint`.
    CodeMapLint => "code_map_lint",
}

impl ToolId {
    /// Subsystem that owns this tool; `None` for always-on core tools.
    pub fn subsystem(self) -> Option<SubsystemId> {
        SUBSYSTEMS
            .iter()
            .find(|decl| decl.tools.contains(&self))
            .map(|decl| decl.id)
    }
}

impl FromStr for ToolId {
    type Err = ();

    /// Fails closed for names that are not built-in tools (plugin tools stay unowned).
    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Self::ALL
            .iter()
            .copied()
            .find(|tool| tool.as_str() == s)
            .ok_or(())
    }
}

/// Closed identity of a rendered response title: a built-in tool or a CLI-only presentation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PresentationKey {
    Tool(ToolId),
    Search,
    Tests,
    SearchDocs,
    ProveRemoval,
    Swarm,
    Init,
    Exec,
}

impl PresentationKey {
    /// Stable title string of this presentation.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Tool(tool) => tool.as_str(),
            Self::Search => "code_map_search",
            Self::Tests => "code_map_tests",
            Self::SearchDocs => "search_docs",
            Self::ProveRemoval => "code_map_prove_removal",
            Self::Swarm => "acdd_swarm",
            Self::Init => "acdd_init",
            Self::Exec => "acdd_exec",
        }
    }

    /// Resolves a response title; `None` for free-form titles.
    pub fn parse(title: &str) -> Option<Self> {
        let cli_only = [
            Self::Search,
            Self::Tests,
            Self::SearchDocs,
            Self::ProveRemoval,
            Self::Swarm,
            Self::Init,
            Self::Exec,
        ];
        title
            .parse()
            .ok()
            .map(Self::Tool)
            .or_else(|| cli_only.into_iter().find(|key| key.as_str() == title))
    }
}

/// Iterate every built-in MCP tool name (core tools plus every subsystem-owned tool).
pub(crate) fn builtin_tool_names() -> impl Iterator<Item = &'static str> {
    ToolId::ALL.iter().map(|tool| tool.as_str())
}

impl SubsystemId {
    /// All canonical built-in subsystem identifiers in stable declaration order.
    pub const ALL: [Self; 7] = [
        Self::Code,
        Self::Docs,
        Self::Spec,
        Self::State,
        Self::Blackboard,
        Self::Memory,
        Self::Lint,
    ];

    /// The declaration row for this subsystem.
    pub const fn decl(self) -> &'static SubsystemDecl {
        &SUBSYSTEMS[self as usize]
    }

    /// Canonical lowercase identifier for this subsystem.
    pub const fn as_str(self) -> &'static str {
        self.decl().name
    }

    /// Accepted legacy or short aliases that resolve to this subsystem.
    pub const fn aliases(self) -> &'static [&'static str] {
        self.decl().aliases
    }

    /// Return the subsystem guarding the declared CLI command group `group`.
    pub fn for_cli_group(group: &str) -> Option<Self> {
        SUBSYSTEMS
            .iter()
            .find(|decl| decl.cli_groups.contains(&group))
            .map(|decl| decl.id)
    }

    /// Return the subsystem whose declared provider domain is `domain`.
    pub fn for_provider_domain(domain: &str) -> Option<Self> {
        SUBSYSTEMS
            .iter()
            .find(|decl| decl.provider_domain == Some(domain))
            .map(|decl| decl.id)
    }
}

impl fmt::Display for SubsystemId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for SubsystemId {
    type Err = anyhow::Error;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        SUBSYSTEMS
            .iter()
            .find(|decl| decl.name == s || decl.aliases.contains(&s))
            .map(|decl| decl.id)
            .ok_or_else(|| {
                let known = SUBSYSTEMS.iter().map(|decl| decl.name).collect::<Vec<_>>();
                anyhow::anyhow!(
                    "unknown ACDD subsystem '{s}' (declared: {})",
                    known.join(", ")
                )
            })
    }
}

/// Built-in three-layer subsystem presets for `acdd.yaml` `preset:`.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "snake_case")]
pub enum SubsystemPreset {
    /// Enable every active built-in subsystem (`code`, `docs`, `spec`, `state`, `blackboard`).
    #[default]
    Full,
    /// Enable code navigation and documentation tools (`code`, `docs`).
    Index,
    /// Enable stateless specification commands and documentation tools (`spec`, `docs`).
    Spec,
    /// Enable task orchestration, blackboard, and specification tools (`state`, `blackboard`, `spec`).
    State,
    /// Enable no module-owned tools; `acdd_search`, `acdd_read`, and `acdd_guide` remain available as core tools.
    Minimal,
}

/// Configurable enablement for the ACDD MCP subsystems and external domains.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default, deny_unknown_fields)]
pub struct SubsystemRegistry {
    /// Named built-in preset used when no per-subsystem override is present.
    pub preset: SubsystemPreset,
    /// Explicitly enabled subsystem identifiers.
    pub enabled: BTreeSet<String>,
    /// Explicitly disabled subsystem identifiers.
    pub disabled: BTreeSet<String>,
    /// Subsystems required by the active workflow.
    pub required: BTreeSet<String>,
    /// Enablement toggles for external `DomainProvider` plugins (`domains.<name>`).
    pub domains: BTreeMap<String, bool>,
}

impl Default for SubsystemRegistry {
    fn default() -> Self {
        Self {
            preset: SubsystemPreset::Full,
            enabled: BTreeSet::new(),
            disabled: BTreeSet::new(),
            required: BTreeSet::new(),
            domains: BTreeMap::new(),
        }
    }
}

fn set_contains_subsystem(set: &BTreeSet<String>, id: SubsystemId) -> bool {
    set.contains(id.as_str()) || id.aliases().iter().any(|alias| set.contains(*alias))
}

impl SubsystemRegistry {
    /// Validate names and fail closed on contradictory, unsatisfied, dependency-less, or not-compiled
    /// enablement against the subsystems compiled into the running binary.
    pub fn validate(&self) -> Result<(), AcddError> {
        self.validate_compiled(ResolvedSubsystems::compiled())
    }

    /// [`Self::validate`] against an explicit compiled subsystem set: explicit enablement or a
    /// requirement of a compiled-out subsystem fails `FEATURE_NOT_COMPILED`, other defects
    /// `WORKFLOW_SCHEMA_INVALID`.
    pub fn validate_compiled(&self, compiled: ResolvedSubsystems) -> Result<(), AcddError> {
        let invalid = |message: String| AcddError::new(ErrorCode::WorkflowSchemaInvalid, message);
        let parse = |name: &str| {
            name.parse::<SubsystemId>()
                .map_err(|e| invalid(e.to_string()))
        };
        for name in self
            .enabled
            .iter()
            .chain(&self.disabled)
            .chain(&self.required)
        {
            parse(name)?;
        }
        for name in &self.enabled {
            if set_contains_subsystem(&self.disabled, parse(name)?) {
                return Err(invalid(format!(
                    "ACDD subsystem '{name}' cannot be both enabled and disabled"
                )));
            }
        }
        let resolved = self.resolve_compiled(compiled);
        for id in SubsystemId::ALL {
            let required = set_contains_subsystem(&self.required, id);
            if !(required || set_contains_subsystem(&self.enabled, id)) {
                continue;
            }
            let state = if required { "required" } else { "enabled" };
            if !compiled.contains(id) {
                let message = format!("{} (it is {state})", not_compiled_message(id));
                return Err(AcddError::new(ErrorCode::FeatureNotCompiled, message));
            }
            if let Some(missing) = id
                .decl()
                .requires
                .iter()
                .find(|&&dep| !resolved.contains(dep))
            {
                return Err(invalid(format!(
                    "FEATURE_REQUIRED_BY_PRESET: ACDD subsystem '{id}' is {state} but requires subsystem '{missing}', which is disabled"
                )));
            }
            if required && !resolved.contains(id) {
                return Err(invalid(format!(
                    "FEATURE_REQUIRED_BY_PRESET: ACDD subsystem '{id}' is required but disabled"
                )));
            }
        }
        Ok(())
    }

    /// Resolve the enabled subsystem set once from presets, overrides, and declared requirements
    /// over the subsystems compiled into the running binary ([`ResolvedSubsystems::compiled`]).
    /// Declaration order guarantees a requirement is resolved before its dependents.
    /// Consumers with several lookups resolve once and reuse the `Copy` result; the registry
    /// keeps no cache because its public fields stay mutable after construction.
    pub fn resolve(&self) -> ResolvedSubsystems {
        self.resolve_compiled(ResolvedSubsystems::compiled())
    }

    /// [`Self::resolve`] over an explicit compiled subsystem set.
    pub fn resolve_compiled(&self, compiled: ResolvedSubsystems) -> ResolvedSubsystems {
        let mut resolved = ResolvedSubsystems::default();
        for decl in SUBSYSTEMS.iter().filter(|decl| compiled.contains(decl.id)) {
            if self.selects(decl) && decl.requires.iter().all(|&dep| resolved.contains(dep)) {
                resolved.0 |= ResolvedSubsystems::bit(decl.id);
            }
        }
        resolved
    }

    fn selects(&self, decl: &SubsystemDecl) -> bool {
        !set_contains_subsystem(&self.disabled, decl.id)
            && (set_contains_subsystem(&self.enabled, decl.id)
                || decl.presets.contains(&self.preset))
    }

    /// Subsystems the preset or overrides select that `compiled` leaves out: reported, never enabled.
    pub fn compiled_out(&self, compiled: ResolvedSubsystems) -> Vec<SubsystemId> {
        let selected = SUBSYSTEMS.iter().filter(|decl| self.selects(decl));
        (selected.map(|decl| decl.id))
            .filter(|&id| !compiled.contains(id))
            .collect()
    }

    /// Names of [`Self::compiled_out`] for the running binary, reported by overview, guide, and validate (`None` when none).
    pub fn compiled_out_names(&self) -> Option<Vec<&'static str>> {
        let compiled_out = self.compiled_out(ResolvedSubsystems::compiled());
        let names: Vec<_> = compiled_out.into_iter().map(SubsystemId::as_str).collect();
        (!names.is_empty()).then_some(names)
    }

    /// Return whether a typed built-in subsystem is enabled by the preset, overrides, and requirements.
    pub fn is_subsystem_enabled(&self, id: SubsystemId) -> bool {
        self.resolve().contains(id)
    }

    /// Return whether a subsystem (or `domain:<name>`) is enabled by the preset and overrides.
    pub fn is_enabled(&self, name: &str) -> bool {
        if let Some(domain) = name.strip_prefix("domain:") {
            return self.is_domain_enabled(domain);
        }
        name.parse::<SubsystemId>()
            .is_ok_and(|id| self.is_subsystem_enabled(id))
    }

    /// Return whether an external `DomainProvider` plugin is enabled.
    pub fn is_domain_enabled(&self, domain: &str) -> bool {
        self.domains.get(domain).copied().unwrap_or(false)
    }

    /// Return whether the provider registered under `domain` is enabled: built-in provider
    /// domains follow their subsystem, external domains follow `domains.<name>`.
    pub fn is_provider_enabled(&self, domain: &str) -> bool {
        SubsystemId::for_provider_domain(domain).map_or_else(
            || self.is_domain_enabled(domain),
            |id| self.is_subsystem_enabled(id),
        )
    }

    /// Return the typed subsystem assigned to an MCP tool, if it is registered here.
    pub fn subsystem_id_for_tool(tool: &str) -> Option<SubsystemId> {
        tool.parse::<ToolId>().ok()?.subsystem()
    }

    /// Return the subsystem assigned to an MCP tool, if it is registered here.
    pub fn subsystem_for_tool(tool: &str) -> Option<&'static str> {
        Self::subsystem_id_for_tool(tool).map(SubsystemId::as_str)
    }
}

/// One resolved enablement set over the declared subsystems (one bit per `SubsystemId`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ResolvedSubsystems(u8);

/// Subsystems the host compiled into the running binary, installed once at process start.
static COMPILED: OnceLock<ResolvedSubsystems> = OnceLock::new();

impl ResolvedSubsystems {
    const fn bit(id: SubsystemId) -> u8 {
        1 << id as u8
    }

    /// Declared subsystems whose cargo feature `is_compiled` reports on (always-compiled rows included).
    pub fn with_features(is_compiled: impl Fn(&str) -> bool) -> Self {
        let compiled = SUBSYSTEMS
            .iter()
            .filter(|decl| decl.cargo_feature.is_none_or(&is_compiled));
        Self(compiled.fold(0, |bits, decl| bits | Self::bit(decl.id)))
    }

    /// Subsystems compiled into the running binary: the host-installed set, else every declared one.
    pub fn compiled() -> Self {
        COMPILED
            .get()
            .copied()
            .unwrap_or_else(|| Self::with_features(|_| true))
    }

    /// Install the host's compiled subsystem set once per process; later calls keep the first set.
    pub fn install_compiled(self) {
        let _first_wins = COMPILED.set(self);
    }

    /// Return whether `id` is enabled in this resolved set.
    pub fn contains(self, id: SubsystemId) -> bool {
        self.0 & Self::bit(id) != 0
    }

    /// Return whether an MCP tool is visible: its owner is enabled or it has no registered owner,
    /// so adding a new tool cannot silently hide it before its owner is assigned.
    pub fn is_tool_enabled(self, tool: &str) -> bool {
        SubsystemRegistry::subsystem_id_for_tool(tool).is_none_or(|id| self.contains(id))
    }
}

/// Keep only tools whose owning subsystem is enabled, resolving enablement once for the batch.
pub fn filter_subsystem_tools<'a>(
    tools: impl IntoIterator<Item = &'a str>,
    registry: &SubsystemRegistry,
) -> Vec<&'a str> {
    let resolved = registry.resolve();
    tools
        .into_iter()
        .filter(|tool| resolved.is_tool_enabled(tool))
        .collect()
}

/// Stable `FEATURE_NOT_COMPILED` message naming `id` and its cargo feature.
pub fn not_compiled_message(id: SubsystemId) -> String {
    let feature = id.decl().cargo_feature.unwrap_or(id.as_str());
    format!("FEATURE_NOT_COMPILED: ACDD subsystem '{id}' is not compiled into this binary (cargo feature '{feature}')")
}

/// Return a stable `FEATURE_NOT_COMPILED` error when `name` is a subsystem the running binary does not compile.
pub fn not_compiled_error(name: &str) -> Option<String> {
    let id = name.parse::<SubsystemId>().ok()?;
    (!ResolvedSubsystems::compiled().contains(id)).then(|| not_compiled_message(id))
}

/// Return a stable typed error when a request names a tool of a compiled-out or disabled subsystem.
pub fn disabled_tool_error(tool: &str, registry: &SubsystemRegistry) -> Option<AcddError> {
    let subsystem = SubsystemRegistry::subsystem_id_for_tool(tool)?;
    if let Some(message) = not_compiled_error(subsystem.as_str()) {
        return Some(AcddError::new(ErrorCode::FeatureNotCompiled, message));
    }
    (!registry.is_subsystem_enabled(subsystem)).then(|| {
        let message = format!(
            "FEATURE_DISABLED: MCP tool '{tool}' belongs to disabled subsystem '{subsystem}'"
        );
        AcddError::new(ErrorCode::FeatureDisabled, message)
    })
}

/// Return a disabled-feature error for a layered reader operation.
pub fn disabled_read_mode_error(
    mode: crate::contracts::model::ReadMode,
    markdown: bool,
    registry: &SubsystemRegistry,
) -> Option<String> {
    use crate::contracts::model::ReadMode;
    let subsystem = match mode {
        ReadMode::Snippet => SubsystemId::Code,
        ReadMode::Outline if markdown => SubsystemId::Docs,
        ReadMode::Outline => SubsystemId::Code,
        _ => return None,
    };
    (!registry.is_subsystem_enabled(subsystem)).then(|| {
        format!(
            "FEATURE_DISABLED: reader mode '{mode:?}' requires disabled subsystem '{subsystem}'"
        )
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn subsystem_id_aliases_parse_and_reject_matrix() {
        let parse_cases: &[(&str, Option<SubsystemId>)] = &[
            ("code", Some(SubsystemId::Code)),
            ("codemap", Some(SubsystemId::Code)),
            ("docs", Some(SubsystemId::Docs)),
            ("spec", Some(SubsystemId::Spec)),
            ("state", Some(SubsystemId::State)),
            ("acdd", Some(SubsystemId::State)),
            ("blackboard", Some(SubsystemId::Blackboard)),
            ("memory", Some(SubsystemId::Memory)),
            ("lint", Some(SubsystemId::Lint)),
            ("", None),
            ("CODE", None),
            ("unknown", None),
            ("domain:http", None),
        ];
        for &(raw, expected) in parse_cases {
            let parsed = raw.parse::<SubsystemId>().ok();
            assert_eq!(parsed, expected, "parse({raw:?})");
        }

        for id in SubsystemId::ALL {
            assert_eq!(id.to_string(), id.as_str());
            assert_eq!(id.as_str().parse::<SubsystemId>().unwrap(), id);
            for &alias in id.aliases() {
                assert_eq!(alias.parse::<SubsystemId>().unwrap(), id);
            }
        }

        let mut conflict = SubsystemRegistry::default();
        conflict.enabled.insert("code".into());
        conflict.disabled.insert("codemap".into());
        assert!(conflict.validate().is_err());

        let mut unknown = SubsystemRegistry::default();
        unknown.enabled.insert("bogus".into());
        assert!(unknown
            .validate()
            .unwrap_err()
            .to_string()
            .contains("unknown ACDD subsystem 'bogus'"));

        let tool_cases: &[(&str, Option<SubsystemId>, Option<&str>)] = &[
            ("acdd_read", None, None),
            ("acdd_guide", None, None),
            (
                "acdd_blackboard",
                Some(SubsystemId::Blackboard),
                Some("blackboard"),
            ),
            ("get_doc", Some(SubsystemId::Docs), Some("docs")),
            ("acdd_search", None, None),
            ("acdd_state", Some(SubsystemId::State), Some("state")),
            ("code_map_inspect", Some(SubsystemId::Code), Some("code")),
            ("ast_grep_search", Some(SubsystemId::Code), Some("code")),
            ("custom_plugin", None, None),
        ];
        for &(tool, expected_id, expected_str) in tool_cases {
            assert_eq!(SubsystemRegistry::subsystem_id_for_tool(tool), expected_id);
            assert_eq!(SubsystemRegistry::subsystem_for_tool(tool), expected_str);
        }
    }

    #[test]
    fn declaration_table_owns_every_tool_once_and_requirements_fail_closed() {
        for (idx, decl) in SUBSYSTEMS.iter().enumerate() {
            assert_eq!(decl.id as usize, idx, "table order matches enum order");
            assert_eq!(SubsystemId::ALL[idx], decl.id);
        }
        let tools: Vec<&str> = builtin_tool_names().collect();
        let unique: BTreeSet<&str> = tools.iter().copied().collect();
        for tool in ToolId::ALL {
            assert_eq!(tool.as_str().parse::<ToolId>(), Ok(*tool));
        }
        assert!("custom_plugin".parse::<ToolId>().is_err());
        assert_eq!((tools.len(), unique.len()), (17, 17), "one owner per tool");
        for tool in ["acdd_search", "acdd_read", "acdd_guide"] {
            assert_eq!(SubsystemRegistry::subsystem_id_for_tool(tool), None);
        }
        assert!(
            SubsystemRegistry::subsystem_id_for_tool("code_map_lint") == Some(SubsystemId::Lint)
        );

        // (enabled, disabled, required, preset, error fragment)
        type Row = (
            &'static [&'static str],
            &'static [&'static str],
            &'static [&'static str],
        );
        let rows: &[(Row, SubsystemPreset, Option<&str>)] = &[
            (
                (&["blackboard"], &["state"], &[]),
                SubsystemPreset::Full,
                Some("requires subsystem 'state'"),
            ),
            (
                (&[], &["state"], &["blackboard"]),
                SubsystemPreset::Full,
                Some("'blackboard' is required but requires subsystem 'state'"),
            ),
            (
                (&[], &["docs"], &["docs"]),
                SubsystemPreset::Full,
                Some("'docs' is required but disabled"),
            ),
            (
                (&["blackboard"], &[], &[]),
                SubsystemPreset::Spec,
                Some("requires subsystem 'state'"),
            ),
            ((&[], &["state"], &[]), SubsystemPreset::Full, None),
            (
                (&["lint"], &[], &[]),
                SubsystemPreset::Spec,
                Some("'lint' is enabled but requires subsystem 'code'"),
            ),
            ((&[], &["code"], &[]), SubsystemPreset::Full, None),
            (
                (&["blackboard", "state"], &[], &[]),
                SubsystemPreset::Minimal,
                None,
            ),
            (
                (&["bogus"], &[], &[]),
                SubsystemPreset::Full,
                Some("declared: code, docs, spec, state, blackboard, memory, lint"),
            ),
        ];
        for &((enabled, disabled, required), preset, expected) in rows {
            let collect = |names: &[&str]| names.iter().map(|n| (*n).to_owned()).collect();
            let reg = SubsystemRegistry {
                preset,
                enabled: collect(enabled),
                disabled: collect(disabled),
                required: collect(required),
                ..Default::default()
            };
            match (reg.validate(), expected) {
                (Ok(()), None) => {}
                (Err(err), Some(fragment)) => assert!(err.to_string().contains(fragment), "{err}"),
                (other, _) => panic!("{enabled:?}/{disabled:?}/{required:?}/{preset:?}: {other:?}"),
            }
        }
        let silent = SubsystemRegistry {
            disabled: ["state".to_owned()].into(),
            ..Default::default()
        };
        assert!(!silent.is_subsystem_enabled(SubsystemId::Blackboard));

        let mut providers = SubsystemRegistry::default();
        providers.disabled.insert("docs".into());
        providers.domains.insert("http".into(), true);
        let provider_cases = [
            ("code", true),
            ("docs", false),
            ("http", true),
            ("sql", false),
        ];
        for (domain, expected) in provider_cases {
            assert_eq!(providers.is_provider_enabled(domain), expected, "{domain}");
        }
    }

    #[test]
    fn subsystem_registry_aliases_memory_domains_and_blackboard_coupling() {
        let mut reg = SubsystemRegistry::default();
        assert!(reg.is_enabled("code"));
        assert!(reg.is_enabled("codemap"));
        assert!(reg.is_enabled("state"));
        assert!(reg.is_enabled("acdd"));
        assert!(reg.is_enabled("blackboard"));
        assert!(!reg.is_enabled("memory"));
        assert!(!reg.is_domain_enabled("http"));

        reg.disabled.insert("state".into());
        assert!(!reg.is_enabled("state"));
        assert!(!reg.is_enabled("acdd"));
        assert!(!reg.is_enabled("blackboard"));
        assert!(disabled_tool_error("acdd_blackboard", &reg).is_some());
        assert!(disabled_tool_error("acdd_state", &reg).is_some());

        reg.enabled.insert("blackboard".into());
        assert!(
            !reg.is_enabled("blackboard"),
            "blackboard stays disabled while state is disabled"
        );

        reg.disabled.clear();
        reg.enabled.insert("memory".into());
        reg.domains.insert("http".into(), true);
        reg.domains.insert("sql".into(), false);
        assert!(reg.is_enabled("memory"));
        assert!(reg.is_domain_enabled("http"));
        assert!(!reg.is_domain_enabled("sql"));

        // Three-layer presets matrix (`full`, `index`, `spec`, `state`, `minimal`).
        let preset_cases: &[(SubsystemPreset, [bool; 6])] = &[
            // [code, docs, spec, state, blackboard, lint]
            (SubsystemPreset::Full, [true, true, true, true, true, true]),
            (
                SubsystemPreset::Index,
                [true, true, false, false, false, true],
            ),
            (
                SubsystemPreset::Spec,
                [false, true, true, false, false, false],
            ),
            (
                SubsystemPreset::State,
                [false, false, true, true, true, false],
            ),
            (
                SubsystemPreset::Minimal,
                [false, false, false, false, false, false],
            ),
        ];
        for &(preset, expected) in preset_cases {
            let r = SubsystemRegistry {
                preset,
                ..Default::default()
            };
            let resolved = r.resolve();
            let ids = [
                SubsystemId::Code,
                SubsystemId::Docs,
                SubsystemId::Spec,
                SubsystemId::State,
                SubsystemId::Blackboard,
                SubsystemId::Lint,
            ];
            assert_eq!(ids.map(|id| resolved.contains(id)), expected, "{preset:?}");
            assert_eq!(resolved.is_tool_enabled("code_map_overview"), expected[0]);
            assert!(resolved.is_tool_enabled("unowned_future_tool"));
        }
    }

    #[test]
    fn compiled_out_subsystem_fails_explicit_enablement_and_skips_presets() {
        use SubsystemPreset::{Full, Index, Minimal};
        let without_lint = ResolvedSubsystems::with_features(|feature| feature != "lint");
        let not_compiled =
            "FEATURE_NOT_COMPILED: ACDD subsystem 'lint' is not compiled into this binary";
        type Row = (
            &'static [&'static str],
            &'static [&'static str],
            SubsystemPreset,
            Option<&'static str>,
        );
        let rows: &[Row] = &[
            (&["lint"], &[], Minimal, Some("(it is enabled)")),
            (&[], &["lint"], Full, Some("(it is required)")),
            (&[], &[], Full, None),
            (&[], &[], Index, None),
        ];
        for &(enabled, required, preset, error) in rows {
            let collect = |names: &[&str]| names.iter().map(|n| (*n).to_owned()).collect();
            let reg = SubsystemRegistry {
                preset,
                enabled: collect(enabled),
                required: collect(required),
                ..Default::default()
            };
            match (reg.validate_compiled(without_lint), error) {
                (Ok(()), None) => {}
                (Err(err), Some(tail)) => {
                    assert_eq!(err.code, ErrorCode::FeatureNotCompiled);
                    let msg = err.message;
                    assert!(
                        msg.starts_with(not_compiled) && msg.ends_with(tail),
                        "{msg}"
                    );
                }
                (other, _) => panic!("{enabled:?}/{required:?}/{preset:?}: {other:?}"),
            }
            let resolved = reg.resolve_compiled(without_lint);
            assert!(
                !resolved.contains(SubsystemId::Lint)
                    && resolved.contains(SubsystemId::Code) != (preset == Minimal)
            );
            assert_eq!(reg.compiled_out(without_lint), [SubsystemId::Lint]);
            assert!(reg.compiled_out(ResolvedSubsystems::compiled()).is_empty());
        }
    }
}
