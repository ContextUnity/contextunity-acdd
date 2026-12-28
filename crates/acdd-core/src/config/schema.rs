//! Adapter schema definitions and validation.

use super::constants::{
    DEFAULT_FRAMEWORKS_DIR, DEFAULT_LINT_DIR, DEFAULT_RETAIN_TRACES, DEFAULT_SPECS_DIR,
    DEFAULT_STATE_DB, DEFAULT_STATE_STORE, DEFAULT_WORKFLOWS_DIR,
};
use super::hooks::HooksConfig;
use crate::response::ResponsePolicy;
use crate::subsystems::SubsystemRegistry;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

pub use super::limits::ScannerLimits;
pub use super::specs::{
    default_specs, ensure_not_blank, RoadmapColorMode, RoadmapDisplayConfig, RoadmapGroupBy,
    SpecConfig, SpecItemConfig,
};
pub(super) use super::specs::{
    deserialize_optional_spec_fields, normalize_spec_collection_path, validate_and_normalize_specs,
};

pub(super) fn default_specs_dirs() -> Vec<String> {
    vec![DEFAULT_SPECS_DIR.into()]
}

pub(super) fn default_workflows_dirs() -> Vec<String> {
    vec![DEFAULT_WORKFLOWS_DIR.into()]
}

pub(super) fn default_lint_dirs() -> Vec<String> {
    vec![DEFAULT_LINT_DIR.into()]
}

pub(super) fn default_frameworks_dirs() -> Vec<String> {
    vec![DEFAULT_FRAMEWORKS_DIR.into()]
}

fn deserialize_optional_scalar_string<'de, D>(
    deserializer: D,
) -> std::result::Result<Option<String>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    struct OptScalarStringVisitor;

    impl<'de> serde::de::Visitor<'de> for OptScalarStringVisitor {
        type Value = Option<String>;

        fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            f.write_str("a string, number, boolean, or null")
        }

        fn visit_none<E>(self) -> std::result::Result<Self::Value, E> {
            Ok(None)
        }

        fn visit_unit<E>(self) -> std::result::Result<Self::Value, E> {
            Ok(None)
        }

        fn visit_some<D>(self, deserializer: D) -> std::result::Result<Self::Value, D::Error>
        where
            D: serde::Deserializer<'de>,
        {
            deserializer.deserialize_any(self)
        }

        fn visit_str<E>(self, v: &str) -> std::result::Result<Self::Value, E> {
            Ok(Some(v.to_owned()))
        }

        fn visit_string<E>(self, v: String) -> std::result::Result<Self::Value, E> {
            Ok(Some(v))
        }

        fn visit_i64<E>(self, v: i64) -> std::result::Result<Self::Value, E> {
            Ok(Some(v.to_string()))
        }

        fn visit_u64<E>(self, v: u64) -> std::result::Result<Self::Value, E> {
            Ok(Some(v.to_string()))
        }

        fn visit_f64<E>(self, v: f64) -> std::result::Result<Self::Value, E> {
            Ok(Some(v.to_string()))
        }

        fn visit_bool<E>(self, v: bool) -> std::result::Result<Self::Value, E> {
            Ok(Some(v.to_string()))
        }
    }

    deserializer.deserialize_option(OptScalarStringVisitor)
}

#[derive(Debug, Clone, Deserialize, Default)]
#[serde(deny_unknown_fields)]
/// Raw deserialized `acdd.yaml` workspace adapter manifest.
pub struct AdapterFile {
    /// Workspace-relative glob patterns blocked by the reader.
    #[serde(default)]
    pub sensitive: Vec<String>,
    #[serde(default)]
    /// The response policy.
    pub response: ResponsePolicy,
    #[serde(default)]
    /// Optional MCP subsystem selection.
    #[serde(deserialize_with = "deserialize_subsystem_registry")]
    pub modules: SubsystemRegistry,
    /// Optional top-level subsystem preset (`index | spec | state | full | minimal`).
    #[serde(default)]
    pub preset: Option<crate::subsystems::SubsystemPreset>,
    #[serde(default)]
    /// Optional scanner limits.
    pub limits: Option<ScannerLimits>,
    /// Optional adapter version.
    #[serde(default, deserialize_with = "deserialize_optional_scalar_string")]
    pub adapter_version: Option<String>,
    /// Optional roots list.
    pub roots: Option<Vec<String>>,
    /// Optional ignore list.
    pub ignore: Option<Vec<String>>,
    #[serde(default)]
    /// Optional documentation roots.
    pub docs: Option<Vec<String>>,
    /// Configured spec collections (`specs:`).
    #[serde(default)]
    pub specs: Option<BTreeMap<String, SpecConfig>>,
    /// Directories searched for external spec schema files (`specs_dirs:`).
    #[serde(default)]
    pub specs_dirs: Option<Vec<String>>,
    /// Directories searched for custom workflows.
    #[serde(default)]
    pub workflows_dirs: Option<Vec<String>>,
    /// Directories searched for externalized lint/architecture rules (`lint_dirs:`).
    #[serde(default)]
    pub lint_dirs: Option<Vec<String>>,
    /// Directories searched for framework definitions (`frameworks_dirs:`).
    #[serde(default)]
    pub frameworks_dirs: Option<Vec<String>>,
    /// Optional CLI roadmap display settings (`roadmap:`).
    #[serde(default)]
    pub roadmap: Option<RoadmapDisplayConfig>,
    /// PreToolUse hook settings (`hooks:`).
    #[serde(default)]
    pub hooks: HooksConfig,
    /// State store connection URI (defaults to `sqlite://<state_db>`).
    #[serde(default)]
    pub state_store: Option<String>,
    /// State SQLite database path relative to primary worktree root.
    #[serde(default)]
    pub state_db: Option<String>,
    /// Number of retained trace files under `.acdd/run/`.
    #[serde(default)]
    pub retain_traces: Option<usize>,
    /// Declared file-role overrides (`file_roles:` with `production`, `test`, `generated` pattern lists).
    #[serde(default)]
    pub file_roles: crate::file_roles::FileRolePatterns,
    /// Optional linked workspaces configuration.
    pub linked_workspaces: Option<Vec<LinkedWorkspaceConfig>>,
    /// Optional owners map.
    pub owners: Option<BTreeMap<String, String>>,
    /// Optional aliases map.
    pub aliases: Option<BTreeMap<String, String>>,
    #[serde(default, rename = "DEBUG", alias = "debug")]
    /// Debug mode flag.
    pub debug: bool,
}

#[derive(Deserialize)]
#[serde(untagged)]
enum SubsystemToggleValue {
    Bool(bool),
    Domains(BTreeMap<String, bool>),
}

#[derive(Deserialize)]
#[serde(untagged)]
enum SubsystemRegistryFile {
    Registry(SubsystemRegistry),
    Toggles(BTreeMap<String, SubsystemToggleValue>),
}

fn deserialize_subsystem_registry<'de, D>(
    deserializer: D,
) -> std::result::Result<SubsystemRegistry, D::Error>
where
    D: serde::Deserializer<'de>,
{
    match SubsystemRegistryFile::deserialize(deserializer)? {
        SubsystemRegistryFile::Registry(registry) => Ok(registry),
        SubsystemRegistryFile::Toggles(toggles) => {
            let mut registry = SubsystemRegistry::default();
            for (name, value) in toggles {
                match (name.as_str(), value) {
                    ("domains", SubsystemToggleValue::Domains(domains)) => {
                        registry.domains = domains;
                    }
                    (_, SubsystemToggleValue::Bool(enabled)) => {
                        if enabled {
                            registry.enabled.insert(name);
                        } else {
                            registry.disabled.insert(name);
                        }
                    }
                    (_, SubsystemToggleValue::Domains(_)) => {
                        return Err(serde::de::Error::custom(format!(
                            "modules.{name} must be a boolean toggle"
                        )));
                    }
                }
            }
            Ok(registry)
        }
    }
}

fn deserialize_non_null_opt_bool<'de, D>(
    deserializer: D,
) -> std::result::Result<Option<bool>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    bool::deserialize(deserializer).map(Some)
}

#[derive(Debug, Clone, Deserialize, Default, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
/// Raw YAML configuration entry for one linked secondary workspace.
pub struct LinkedWorkspaceConfig {
    /// Unique alias referencing this linked workspace.
    pub name: String,
    /// Relative or canonical filesystem path to the linked workspace root.
    pub path: String,
    #[serde(default)]
    /// Optional flag to disable linking without deleting the config block.
    pub enabled: Option<bool>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "deserialize_non_null_opt_bool"
    )]
    /// Whether `acdd lint` emits violations originating in this linked workspace (default `false`).
    pub lint: Option<bool>,
    #[serde(default)]
    /// Optional source root overrides for the linked workspace.
    pub roots: Option<Vec<String>>,
    #[serde(default)]
    /// Optional documentation root overrides for the linked workspace.
    pub docs: Option<Vec<String>>,
    #[serde(default)]
    /// Optional directory/file names ignored when scanning the linked workspace.
    pub ignore: Option<Vec<String>>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
/// Normalized and resolved secondary workspace configuration.
pub struct LinkedWorkspace {
    /// Unique alias referencing this linked workspace.
    pub name: String,
    /// Canonical filesystem root of the linked workspace.
    pub path: PathBuf,
    /// Resolved source roots inside the linked workspace.
    pub roots: Vec<PathBuf>,
    /// Directory and file names ignored when scanning this workspace.
    pub ignored_names: BTreeSet<String>,
    /// Whether `acdd lint` emits violations originating in this linked workspace (default `false`).
    #[serde(default)]
    pub lint: bool,
}

#[derive(Debug, Clone)]
/// Validated, normalized workspace adapter configuration resolved from `acdd.yaml`.
pub struct Adapter {
    /// Workspace-relative glob patterns blocked by the reader.
    pub sensitive: Vec<String>,
    /// Resolved path to the `acdd.yaml` manifest, if present.
    pub adapter_path: Option<PathBuf>,
    /// Response pagination and byte-budget defaults.
    pub response: ResponsePolicy,
    /// Enabled ACDD MCP subsystems.
    pub modules: SubsystemRegistry,
    /// File count and byte-size limits for workspace scanning.
    pub limits: ScannerLimits,
    /// Normalized source roots admitted for indexing.
    pub roots: Vec<PathBuf>,
    /// Declared file-role overrides (`file_roles:`).
    pub file_roles: crate::file_roles::FileRolePatterns,
    /// Configured documentation root patterns/files (`docs:`).
    pub docs: Vec<String>,
    /// Exact directory/file names excluded from workspace scans.
    pub ignored_names: BTreeSet<String>,
    /// Optional `adapter_version` pin declared in `acdd.yaml`.
    pub adapter_version: Option<String>,
    /// Content hash of the normalized adapter configuration.
    pub digest: String,
    /// Resolved linked secondary workspaces.
    pub linked_workspaces: Vec<LinkedWorkspace>,
    /// Path-pattern to owner-name mappings (`owners:`).
    pub owners: BTreeMap<String, String>,
    /// Path/symbol alias mappings (`aliases:`).
    pub aliases: BTreeMap<String, String>,
    /// Milestone directories for task discovery; Markdown documents remain indexed.
    pub milestones: Vec<String>,
    /// Plan directories for task discovery; Markdown documents remain indexed.
    pub plans: Vec<String>,
    /// Configured spec collections (`specs:`).
    pub specs: BTreeMap<String, SpecConfig>,
    /// Directories searched for external spec schema files (`specs_dirs:`).
    pub specs_dirs: Vec<String>,
    /// Directories searched for custom workflows.
    pub workflows_dirs: Vec<String>,
    /// Directories searched for externalized lint/architecture rules (`lint_dirs:`).
    pub lint_dirs: Vec<String>,
    /// Directories searched for framework definitions (`frameworks_dirs:`).
    pub frameworks_dirs: Vec<String>,
    /// Resolved CLI roadmap display settings (`roadmap:`).
    pub roadmap: RoadmapDisplayConfig,
    /// Resolved PreToolUse hook settings (`hooks:`); not persisted with the index.
    pub hooks: HooksConfig,
    /// Resolved state store URI (defaults to `sqlite://<state_db>`).
    pub state_store: String,
    /// State SQLite database path.
    pub state_db: String,
    /// Number of retained run trace files.
    pub retain_traces: usize,
    /// Lint zone definitions that shape indexed facts, bound by [`Adapter::with_index_zones`].
    pub index_zones: BTreeMap<String, Vec<String>>,
    /// Enables daily redacted JSONL CLI/MCP telemetry logs under `.acdd/logs/`.
    pub debug: bool,
}

impl Adapter {
    /// Returns all configured spec collection directory patterns (`specs.*.path` / `specs.*.paths`).
    pub fn spec_paths(&self) -> Vec<String> {
        self.specs
            .values()
            .flat_map(|s| s.patterns().into_iter().map(str::to_owned))
            .collect()
    }

    /// Resolves the configured `state_db` path against the primary worktree root.
    pub fn resolve_state_db_path(&self, base_root: &Path) -> PathBuf {
        let p = Path::new(&self.state_db);
        if p.is_absolute() {
            p.to_path_buf()
        } else {
            base_root.join(p)
        }
    }

    /// Binds the lint zone definitions that shape indexed facts and folds them into the index `digest`.
    ///
    /// Called once by the loader that resolves lint configuration; core never parses lint files.
    #[must_use]
    pub fn with_index_zones(mut self, zones: BTreeMap<String, Vec<String>>) -> Self {
        if !zones.is_empty() {
            self.digest = crate::format::json::canonical_json_sha256(
                &serde_json::json!({ "digest": self.digest, "zones": zones }),
            );
            self.index_zones = zones;
        }
        self
    }
}

impl Default for Adapter {
    fn default() -> Self {
        Self {
            adapter_path: None,
            sensitive: Vec::new(),
            response: ResponsePolicy::default(),
            modules: SubsystemRegistry::default(),
            limits: ScannerLimits::default(),
            roots: Vec::new(),
            file_roles: Default::default(),
            docs: Vec::new(),
            ignored_names: BTreeSet::new(),
            adapter_version: None,
            digest: String::new(),
            linked_workspaces: Vec::new(),
            owners: BTreeMap::new(),
            aliases: BTreeMap::new(),
            milestones: vec!["docs/milestones".into()],
            plans: vec!["docs/plans".into()],
            specs: default_specs(),
            specs_dirs: default_specs_dirs(),
            workflows_dirs: default_workflows_dirs(),
            lint_dirs: default_lint_dirs(),
            frameworks_dirs: default_frameworks_dirs(),
            roadmap: RoadmapDisplayConfig::default(),
            hooks: HooksConfig::default(),
            state_store: DEFAULT_STATE_STORE.into(),
            state_db: DEFAULT_STATE_DB.into(),
            retain_traces: DEFAULT_RETAIN_TRACES,
            index_zones: BTreeMap::new(),
            debug: false,
        }
    }
}

/// Strict adapter validation report returning the loaded adapter plus any linked-workspace issues.
#[derive(Debug, Clone)]
pub struct StrictAdapterReport {
    /// Normalized workspace adapter configuration.
    pub adapter: Adapter,
    /// Validation errors collected for `linked_workspaces` entries.
    pub linked_workspace_errors: Vec<String>,
}
