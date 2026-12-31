//! Workspace adapter loading, strict validation, and SQLite policy serialization.

use super::constants::{
    ACDD_CONFIG_FILE, DEFAULT_IGNORED_NAMES, DEFAULT_RETAIN_TRACES, DEFAULT_SPEC_DIGITS,
    DEFAULT_STATE_DB,
};
use super::env::AcddEnv;
use super::external_spec::ExternalSpecFile;
use super::linked::resolve_linked_workspaces;
use super::paths::resolve_state_store_and_db;
use super::refs::resolve_and_read_confined_ref;
use super::schema::{
    default_frameworks_dirs, default_lint_dirs, default_specs, default_specs_dirs,
    default_workflows_dirs, validate_and_normalize_specs, Adapter, AdapterFile, LinkedWorkspace,
    RoadmapDisplayConfig, ScannerLimits, SpecConfig, StrictAdapterReport,
};
use crate::errors::{AcddError, ErrorCode};
use crate::fs::confined_io::checked_child;
use crate::fs::workspace_paths::safe_relative;
use crate::response::ResponsePolicy;
use crate::subsystems::{SubsystemId, SubsystemRegistry};
use serde_json::{json, Map, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};

fn parse_external_spec_yaml(
    rel_path: &str,
    yaml: &str,
) -> std::result::Result<ExternalSpecFile, AcddError> {
    let ext: ExternalSpecFile = serde_yaml::from_str(yaml).map_err(|err| {
        AcddError::new(
            ErrorCode::SpecSchemaInvalid,
            format!("invalid external spec file '{rel_path}': {err}"),
        )
    })?;
    if ext.base.is_some() || ext.spec_ref.is_some() {
        return Err(AcddError::new(
            ErrorCode::SpecSchemaInvalid,
            format!(
                "external spec file '{rel_path}' must not declare 'base' or 'ref' (multi-hop spec inheritance is forbidden)"
            ),
        ));
    }
    Ok(ext)
}

/// Validate one external `.acdd/specs/*.yaml` definition file against `SpecConfig` external schema rules.
pub fn validate_external_spec_yaml(
    rel_path: &str,
    yaml: &str,
) -> std::result::Result<(), AcddError> {
    let ext = parse_external_spec_yaml(rel_path, yaml)?;
    let mut synthetic = BTreeMap::from([(
        rel_path.to_owned(),
        SpecConfig {
            path: Some("docs/specs".to_owned()),
            workflow: ext.workflow,
            roadmap: ext.roadmap,
            prefixes: ext.prefixes.unwrap_or_default(),
            digits: ext.digits.unwrap_or(DEFAULT_SPEC_DIGITS),
            fields: ext.fields,
            items: ext.items,
            ..SpecConfig::default()
        },
    )]);
    validate_and_normalize_specs(&mut synthetic)
}

fn resolve_specs_refs(
    canonical_root: &Path,
    specs_dirs: &[String],
    specs: &mut BTreeMap<String, SpecConfig>,
    raw_yaml: Option<&str>,
) -> std::result::Result<(), AcddError> {
    let raw_specs_map: Option<serde_yaml::Mapping> = raw_yaml
        .and_then(|s| serde_yaml::from_str::<serde_yaml::Value>(s).ok())
        .and_then(|v| {
            v.get("specs")
                .and_then(serde_yaml::Value::as_mapping)
                .cloned()
        });
    for (name, cfg) in specs.iter_mut() {
        let raw_entry = raw_specs_map
            .as_ref()
            .and_then(|m| m.get(serde_yaml::Value::String(name.clone())))
            .and_then(serde_yaml::Value::as_mapping);
        merge_external_spec_ref(canonical_root, specs_dirs, name, cfg, raw_entry)?;
    }
    Ok(())
}

fn merge_external_spec_ref(
    canonical_root: &Path,
    specs_dirs: &[String],
    name: &str,
    cfg: &mut SpecConfig,
    raw_entry: Option<&serde_yaml::Mapping>,
) -> std::result::Result<(), AcddError> {
    if cfg.base.is_some() && cfg.spec_ref.is_some() {
        return Err(AcddError::new(
            ErrorCode::SpecSchemaInvalid,
            format!(
                "specs.{name} cannot declare both 'base' and 'ref' (single-hop inheritance only)"
            ),
        ));
    }
    let Some(ref raw_ref) = cfg.spec_ref else {
        return Ok(());
    };
    let explicit_prefixes =
        raw_entry.is_some_and(|m| m.contains_key(serde_yaml::Value::String("prefixes".to_owned())));
    let explicit_digits =
        raw_entry.is_some_and(|m| m.contains_key(serde_yaml::Value::String("digits".to_owned())));
    let resolved = resolve_and_read_confined_ref(
        canonical_root,
        raw_ref,
        specs_dirs,
        ErrorCode::SpecSchemaInvalid,
        "spec",
    )?;
    let yaml = std::str::from_utf8(&resolved.bytes).map_err(|err| {
        AcddError::new(
            ErrorCode::SpecSchemaInvalid,
            format!(
                "external spec file '{}' is not valid UTF-8: {err}",
                resolved.rel_path
            ),
        )
    })?;
    let ext = parse_external_spec_yaml(&resolved.rel_path, yaml)?;
    cfg.absorb_external(name, ext, explicit_prefixes, explicit_digits)?;
    Ok(())
}

/// Whether an adapter load validates the state-engine `specs:` workflow schema.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum AdapterLoadMode {
    /// Pure index/query/lint loads: `specs.<name>.workflow` (and the legacy `profile`) keys are ignored.
    IndexOnly,
    /// State commands: the full strict schema, with `profile -> workflow` rename hints.
    FullState,
}

fn load_adapter_logged(
    root: &Path,
    adapter_path: Option<&Path>,
    mode: AdapterLoadMode,
) -> std::result::Result<Adapter, AcddError> {
    let report = load_adapter_inner(root, adapter_path, false, mode)?;
    for msg in &report.linked_workspace_errors {
        eprintln!("[acdd] {msg}; skipping");
    }
    Ok(report.adapter)
}

/// Loads and normalizes workspace adapter configuration (logging linked-workspace warnings to stderr).
pub fn load_adapter(
    root: &Path,
    adapter_path: Option<&Path>,
) -> std::result::Result<Adapter, AcddError> {
    load_adapter_logged(root, adapter_path, AdapterLoadMode::FullState)
}

/// Index/lint adapter load that ignores unrelated state-engine `specs:` workflow schema drift.
pub fn load_adapter_index_only(
    root: &Path,
    adapter_path: Option<&Path>,
) -> std::result::Result<Adapter, AcddError> {
    load_adapter_logged(root, adapter_path, AdapterLoadMode::IndexOnly)
}

/// Loads a checkout's adapter for spec, state-routing, and linked-workspace reads (roadmap and spec/state
/// dependency resolution across checkouts and linked workspaces).
///
/// Strips the removed top-level `architecture:` and `profiles_dirs:` keys before strict `deny_unknown_fields`
/// validation, and never loads `.acdd/lint`: another checkout's lint configuration may predate this
/// binary's lint schema. Strict lint loading stays on [`load_adapter`] (runtime load and `acdd validate`).
pub fn load_checkout_adapter(root: &Path) -> std::result::Result<Adapter, AcddError> {
    let report = load_adapter_inner(root, None, true, AdapterLoadMode::FullState)?;
    for msg in &report.linked_workspace_errors {
        eprintln!("[acdd] {msg}; skipping");
    }
    Ok(report.adapter)
}

/// Loads and normalizes workspace adapter configuration, returning all linked-workspace validation errors.
pub fn load_adapter_report(
    root: &Path,
    adapter_path: Option<&Path>,
) -> std::result::Result<StrictAdapterReport, AcddError> {
    load_adapter_inner(root, adapter_path, false, AdapterLoadMode::FullState)
}

fn insert_if_some<T: serde::Serialize>(
    map: &mut Map<String, Value>,
    key: &str,
    value: Option<&T>,
) -> std::result::Result<(), AcddError> {
    if let Some(val) = value {
        let json_val = serde_json::to_value(val)
            .map_err(|e| AcddError::new(ErrorCode::WorkflowSchemaInvalid, e.to_string()))?;
        map.insert(key.to_owned(), json_val);
    }
    Ok(())
}

fn adapter_index_identity(
    raw: Option<&AdapterFile>,
) -> std::result::Result<Option<Value>, AcddError> {
    let mut map = Map::new();
    if let Some(raw) = raw {
        if !raw.sensitive.is_empty() {
            insert_if_some(&mut map, "sensitive", Some(&raw.sensitive))?;
        }
        insert_if_some(&mut map, "limits", raw.limits.as_ref())?;
        insert_if_some(&mut map, "adapter_version", raw.adapter_version.as_ref())?;
        insert_if_some(&mut map, "roots", raw.roots.as_ref())?;
        insert_if_some(&mut map, "ignore", raw.ignore.as_ref())?;
        insert_if_some(&mut map, "docs", raw.docs.as_ref())?;
        insert_if_some(
            &mut map,
            "linked_workspaces",
            raw.linked_workspaces.as_ref(),
        )?;
        insert_if_some(&mut map, "owners", raw.owners.as_ref())?;
        insert_if_some(&mut map, "aliases", raw.aliases.as_ref())?;
        if raw.file_roles != Default::default() {
            insert_if_some(&mut map, "file_roles", Some(&raw.file_roles))?;
        }
    }
    Ok((!map.is_empty()).then_some(Value::Object(map)))
}

fn parse_adapter_config_file(
    canonical_root: &Path,
    adapter_path: Option<&Path>,
    selected: Option<&Path>,
    checkout_only: bool,
    mode: AdapterLoadMode,
) -> std::result::Result<(AdapterFile, Option<PathBuf>, Option<String>), AcddError> {
    let Some(path) = selected else {
        return Ok((AdapterFile::default(), None, None));
    };
    let metadata = fs::symlink_metadata(path)
        .map_err(|e| AcddError::new(ErrorCode::WorkflowSchemaInvalid, e.to_string()))?;
    if metadata.file_type().is_symlink() {
        return Err(AcddError::new(
            ErrorCode::WorkflowSchemaInvalid,
            "adapter must not be a symlink",
        ));
    }
    let canonical = crate::fs::canonicalize_path(path)
        .map_err(|e| AcddError::new(ErrorCode::WorkflowSchemaInvalid, e.to_string()))?;
    if !canonical.starts_with(canonical_root) {
        return Err(AcddError::new(
            ErrorCode::WorkflowSchemaInvalid,
            "adapter must be inside workspace root",
        ));
    }
    let explicit_adapter_path = adapter_path.is_some().then(|| canonical.clone());
    let content = fs::read_to_string(&canonical)
        .map_err(|e| AcddError::new(ErrorCode::WorkflowSchemaInvalid, e.to_string()))?;
    let schema_error = |e: serde_yaml::Error| {
        let hint = if e.to_string().contains("unknown field `profile`") {
            " (hint: rename specs.<name>.profile -> workflow)"
        } else {
            ""
        };
        AcddError::new(
            ErrorCode::WorkflowSchemaInvalid,
            format!("invalid acdd.yaml schema: {e}{hint}"),
        )
    };
    let parsed: AdapterFile = if checkout_only || mode == AdapterLoadMode::IndexOnly {
        let mut yaml_val: serde_yaml::Value =
            serde_yaml::from_str(&content).map_err(schema_error)?;
        if let Some(map) = yaml_val.as_mapping_mut() {
            if checkout_only {
                for legacy_key in ["architecture", "profiles_dirs"] {
                    map.remove(serde_yaml::Value::String(legacy_key.to_owned()));
                }
            }
            if mode == AdapterLoadMode::IndexOnly {
                strip_state_engine_spec_keys(map);
            }
        }
        serde_yaml::from_value(yaml_val).map_err(schema_error)?
    } else {
        serde_yaml::from_str(&content).map_err(schema_error)?
    };
    Ok((parsed, explicit_adapter_path, Some(content)))
}

/// Drops the state-engine-only `workflow`/`profile` keys from every `specs:` entry so index-only loads
/// ignore workflow schema drift while every index/lint key stays strictly validated.
fn strip_state_engine_spec_keys(root: &mut serde_yaml::Mapping) {
    let Some(specs) = root
        .get_mut(serde_yaml::Value::String("specs".to_owned()))
        .and_then(serde_yaml::Value::as_mapping_mut)
    else {
        return;
    };
    for entry in specs
        .values_mut()
        .filter_map(serde_yaml::Value::as_mapping_mut)
    {
        for key in ["workflow", "profile"] {
            entry.remove(serde_yaml::Value::String(key.to_owned()));
        }
    }
}

fn load_adapter_inner(
    root: &Path,
    adapter_path: Option<&Path>,
    checkout_only: bool,
    mode: AdapterLoadMode,
) -> std::result::Result<StrictAdapterReport, AcddError> {
    // allow-discard: fall back to uncanonicalized root when path does not yet exist
    let canonical_root = crate::fs::canonicalize_path(root).unwrap_or_else(|_| root.to_path_buf());
    let default_path = canonical_root.join(ACDD_CONFIG_FILE);
    let default_path = default_path.exists().then_some(default_path);
    let selected = adapter_path.or(default_path.as_deref());
    let (raw, explicit_adapter_path, raw_yaml) =
        parse_adapter_config_file(&canonical_root, adapter_path, selected, checkout_only, mode)?;
    let env = AcddEnv::from_process();
    let adapter_version = raw.adapter_version.clone();
    super::versions::SchemaVersionRegistry::validate_adapter_version(adapter_version.as_deref())
        .map_err(super::versions::SchemaVersionSkew::into_acdd_error)?;
    raw.response
        .validate()
        .map_err(|e| AcddError::new(ErrorCode::WorkflowSchemaInvalid, e.to_string()))?;
    if let Some(limits) = &raw.limits {
        limits
            .validate()
            .map_err(|e| AcddError::new(ErrorCode::WorkflowSchemaInvalid, e.to_string()))?;
    }
    let roadmap = raw.roadmap.clone().unwrap_or_default();
    roadmap.validate()?;
    let mut modules = raw.modules.clone();
    if let Some(preset) = raw.preset {
        modules.preset = preset;
    }
    modules.validate()?;
    let specs_dirs = raw.specs_dirs.clone().unwrap_or_else(default_specs_dirs);
    validate_confined_search_dirs(&specs_dirs, "specs_dirs", ErrorCode::SpecSchemaInvalid)?;
    let workflows_dirs = raw
        .workflows_dirs
        .clone()
        .unwrap_or_else(default_workflows_dirs);
    validate_confined_search_dirs(
        &workflows_dirs,
        "workflows_dirs",
        ErrorCode::WorkflowSchemaInvalid,
    )?;
    let lint_dirs = raw.lint_dirs.clone().unwrap_or_else(default_lint_dirs);
    validate_confined_search_dirs(&lint_dirs, "lint_dirs", ErrorCode::WorkflowSchemaInvalid)?;
    let frameworks_dirs = raw
        .frameworks_dirs
        .clone()
        .unwrap_or_else(default_frameworks_dirs);
    validate_confined_search_dirs(
        &frameworks_dirs,
        "frameworks_dirs",
        ErrorCode::WorkflowSchemaInvalid,
    )?;

    let mut specs = raw.specs.clone().unwrap_or_else(default_specs);
    resolve_specs_refs(
        &canonical_root,
        &specs_dirs,
        &mut specs,
        raw_yaml.as_deref(),
    )?;
    validate_and_normalize_specs(&mut specs)?;
    let (state_store, state_db) = resolve_state_store_and_db(
        raw.state_store.as_deref(),
        raw.state_db.as_deref(),
        env.state_store_url.as_deref(),
    )?;
    let retain_traces = raw.retain_traces.unwrap_or(DEFAULT_RETAIN_TRACES);
    if retain_traces == 0 {
        return Err(AcddError::new(
            ErrorCode::WorkflowSchemaInvalid,
            "retain_traces must be at least 1",
        ));
    }

    let identity = adapter_index_identity(selected.is_some().then_some(&raw))?;
    let code_enabled = modules.is_subsystem_enabled(SubsystemId::Code);
    let docs_enabled = modules.is_subsystem_enabled(SubsystemId::Docs);
    let specs_paths: BTreeMap<&str, Vec<&str>> = specs
        .iter()
        .map(|(k, v)| (k.as_str(), v.patterns()))
        .collect();
    let default_specs_map = default_specs();
    let default_specs_paths: BTreeMap<&str, Vec<&str>> = default_specs_map
        .iter()
        .map(|(k, v)| (k.as_str(), v.patterns()))
        .collect();
    let digest =
        if identity.is_none() && code_enabled && docs_enabled && specs_paths == default_specs_paths
        {
            String::new()
        } else {
            let payload = json!({
                "identity": identity.unwrap_or(Value::Null),
                "modules_code": code_enabled,
                "modules_docs": docs_enabled,
                "specs_paths": specs_paths,
            });
            crate::format::json::canonical_json_sha256(&payload)
        };
    let raw_roots = raw.roots.unwrap_or_else(|| vec![".".into()]);
    let raw_docs = raw.docs.unwrap_or_default();
    let roots = resolve_adapter_roots(root, raw_roots, &raw_docs)?;

    let configs = raw.linked_workspaces.unwrap_or_default();
    let (linked_workspaces, linked_workspace_errors) =
        resolve_linked_workspaces(&canonical_root, configs);

    Ok(StrictAdapterReport {
        adapter: Adapter {
            sensitive: raw.sensitive,
            adapter_path: explicit_adapter_path,
            response: raw.response,
            modules,
            limits: raw.limits.unwrap_or_default(),
            roots,
            file_roles: raw.file_roles,
            docs: raw_docs,
            ignored_names: raw
                .ignore
                .unwrap_or_default()
                .into_iter()
                .chain(DEFAULT_IGNORED_NAMES.iter().copied().map(str::to_owned))
                .collect(),
            adapter_version,
            digest,
            linked_workspaces,
            owners: raw.owners.unwrap_or_default(),
            aliases: raw.aliases.unwrap_or_default(),
            specs,
            specs_dirs,
            workflows_dirs,
            lint_dirs,
            frameworks_dirs,
            roadmap,
            hooks: raw.hooks,
            state_store,
            state_db,
            retain_traces,
            index_zones: BTreeMap::new(),
            debug: raw.debug || env.debug,
        },
        linked_workspace_errors,
    })
}

fn resolve_adapter_roots(
    root: &Path,
    raw_roots: Vec<String>,
    raw_docs: &[String],
) -> std::result::Result<Vec<PathBuf>, AcddError> {
    let mut roots = Vec::new();
    for item in raw_roots {
        if item == "." {
            roots.push(root.to_path_buf());
            continue;
        }
        let relative = Path::new(&item);
        if !safe_relative(relative) {
            return Err(AcddError::new(
                ErrorCode::WorkflowSchemaInvalid,
                "adapter roots must be relative plain paths",
            ));
        }
        let candidate = checked_child(root, relative)
            .map_err(|e| AcddError::new(ErrorCode::WorkflowSchemaInvalid, e.to_string()))?;
        if candidate.exists() {
            let metadata = fs::symlink_metadata(&candidate)
                .map_err(|e| AcddError::new(ErrorCode::WorkflowSchemaInvalid, e.to_string()))?;
            if metadata.file_type().is_symlink() {
                return Err(AcddError::new(
                    ErrorCode::WorkflowSchemaInvalid,
                    "adapter root must not be a symlink",
                ));
            }
            roots.push(candidate);
        }
    }
    for item in raw_docs {
        if item.contains('*') || item.contains('?') {
            continue;
        }
        let relative = Path::new(item);
        if !safe_relative(relative) {
            return Err(AcddError::new(
                ErrorCode::WorkflowSchemaInvalid,
                "adapter document roots must be relative plain paths",
            ));
        }
        let candidate = checked_child(root, relative)
            .map_err(|e| AcddError::new(ErrorCode::WorkflowSchemaInvalid, e.to_string()))?;
        if candidate.exists() {
            roots.push(candidate);
        }
    }
    roots.sort();
    roots.dedup();
    Ok(roots)
}

/// Typed persisted adapter configuration stored in SQLite database metadata.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct PersistedAdapterSnapshot {
    /// Optional workspace-relative adapter file path.
    #[serde(default)]
    pub adapter_path: Option<String>,
    /// Normalized workspace-relative source roots.
    pub roots: Vec<String>,
    /// Configured documentation root patterns/files.
    #[serde(default)]
    pub docs: Vec<String>,
    /// Declared file-role overrides.
    #[serde(default)]
    pub file_roles: crate::file_roles::FileRolePatterns,
    /// Sensitive path patterns excluded from previews/exports.
    #[serde(default)]
    pub sensitive: Vec<String>,
    /// File count and byte-size limits.
    pub limits: ScannerLimits,
    /// Exact directory/file names excluded from scans.
    pub ignored_names: BTreeSet<String>,
    /// Optional `adapter_version` pin declared in `acdd.yaml`.
    #[serde(default)]
    pub adapter_version: Option<String>,
    /// Content hash of the normalized adapter configuration.
    #[serde(default)]
    pub digest: String,
    /// Resolved linked secondary workspaces.
    #[serde(default)]
    pub linked_workspaces: Vec<LinkedWorkspace>,
    /// Path-pattern to owner-name mappings.
    #[serde(default)]
    pub owners: BTreeMap<String, String>,
    /// Path/symbol alias mappings.
    #[serde(default)]
    pub aliases: BTreeMap<String, String>,
    /// Configured spec collections.
    #[serde(default = "default_specs")]
    pub specs: BTreeMap<String, SpecConfig>,
    /// Directories searched for external spec schema files.
    #[serde(default = "default_specs_dirs")]
    pub specs_dirs: Vec<String>,
    /// Directories searched for custom workflows.
    #[serde(default = "default_workflows_dirs")]
    pub workflows_dirs: Vec<String>,
    /// Directories searched for externalized lint/architecture rules.
    #[serde(default = "default_lint_dirs")]
    pub lint_dirs: Vec<String>,
    /// Directories searched for framework definitions.
    #[serde(default = "default_frameworks_dirs")]
    pub frameworks_dirs: Vec<String>,
    /// Resolved CLI roadmap display settings.
    #[serde(default)]
    pub roadmap: RoadmapDisplayConfig,
    /// Optional persisted state store URI.
    #[serde(default)]
    pub state_store: Option<String>,
    /// State SQLite database path.
    #[serde(default = "default_state_db")]
    pub state_db: String,
    /// Number of retained run trace files.
    #[serde(default = "default_retain_traces")]
    pub retain_traces: usize,
    /// Lint zone definitions that shape indexed facts.
    #[serde(default)]
    pub index_zones: BTreeMap<String, Vec<String>>,
}

fn default_state_db() -> String {
    DEFAULT_STATE_DB.to_owned()
}

fn default_retain_traces() -> usize {
    DEFAULT_RETAIN_TRACES
}

/// Formats the adapter configuration as a typed [`PersistedAdapterSnapshot`] for SQLite metadata.
pub fn policy(root: &Path, adapter: &Adapter) -> PersistedAdapterSnapshot {
    // allow-discard: optional canonical root for prefix stripping when available
    let canonical_root = crate::fs::canonicalize_path(root).ok();
    let strip = |path: &Path| {
        path.strip_prefix(root)
            .ok()
            .or_else(|| {
                canonical_root
                    .as_deref()
                    .and_then(|can| path.strip_prefix(can).ok())
            })
            .unwrap_or(path)
            .to_string_lossy()
            .into_owned()
    };
    PersistedAdapterSnapshot {
        adapter_path: adapter.adapter_path.as_ref().map(|path| strip(path)),
        roots: adapter.roots.iter().map(|p| strip(p)).collect(),
        docs: adapter.docs.clone(),
        file_roles: adapter.file_roles.clone(),
        sensitive: adapter.sensitive.clone(),
        limits: adapter.limits.clone(),
        ignored_names: adapter.ignored_names.clone(),
        adapter_version: adapter.adapter_version.clone(),
        digest: adapter.digest.clone(),
        linked_workspaces: adapter.linked_workspaces.clone(),
        owners: adapter.owners.clone(),
        aliases: adapter.aliases.clone(),
        specs: adapter.specs.clone(),
        specs_dirs: adapter.specs_dirs.clone(),
        workflows_dirs: adapter.workflows_dirs.clone(),
        lint_dirs: adapter.lint_dirs.clone(),
        frameworks_dirs: adapter.frameworks_dirs.clone(),
        roadmap: adapter.roadmap.clone(),
        state_store: None,
        state_db: adapter.state_db.clone(),
        retain_traces: adapter.retain_traces,
        index_zones: adapter.index_zones.clone(),
    }
}

/// Reconstructs and validates an [`Adapter`] from a typed [`PersistedAdapterSnapshot`].
fn read_policy_from_snapshot(
    root: &Path,
    snapshot: &PersistedAdapterSnapshot,
) -> std::result::Result<Adapter, AcddError> {
    let invalid = |msg: String| AcddError::new(ErrorCode::WorkflowSchemaInvalid, msg);
    super::versions::SchemaVersionRegistry::validate_adapter_version(
        snapshot.adapter_version.as_deref(),
    )
    .map_err(super::versions::SchemaVersionSkew::into_acdd_error)?;
    let adapter_path = match snapshot.adapter_path.as_deref() {
        None => None,
        Some(raw) => persisted_adapter_path(
            root,
            &Value::Object(Map::from_iter([(
                "adapter_path".to_owned(),
                Value::String(raw.to_owned()),
            )])),
        )?,
    };
    let roots = snapshot
        .roots
        .iter()
        .map(|p| {
            if p.is_empty() {
                Ok(root.to_path_buf())
            } else {
                checked_child(root, Path::new(p)).map_err(|e| invalid(e.to_string()))
            }
        })
        .collect::<std::result::Result<Vec<_>, AcddError>>()?;
    snapshot.limits.validate()?;
    let mut specs = snapshot.specs.clone();
    validate_and_normalize_specs(&mut specs)?;
    validate_confined_search_dirs(
        &snapshot.specs_dirs,
        "specs_dirs",
        ErrorCode::SpecSchemaInvalid,
    )?;
    validate_confined_search_dirs(
        &snapshot.workflows_dirs,
        "workflows_dirs",
        ErrorCode::WorkflowSchemaInvalid,
    )?;
    validate_confined_search_dirs(
        &snapshot.lint_dirs,
        "lint_dirs",
        ErrorCode::WorkflowSchemaInvalid,
    )?;
    validate_confined_search_dirs(
        &snapshot.frameworks_dirs,
        "frameworks_dirs",
        ErrorCode::WorkflowSchemaInvalid,
    )?;
    snapshot.roadmap.validate()?;
    let (state_store, state_db) = resolve_state_store_and_db(
        snapshot.state_store.as_deref(),
        Some(&snapshot.state_db),
        None,
    )?;
    if snapshot.retain_traces == 0 {
        return Err(invalid("invalid persisted retain_traces".into()));
    }
    Ok(Adapter {
        adapter_path,
        response: ResponsePolicy::default(),
        modules: SubsystemRegistry::default(),
        sensitive: snapshot.sensitive.clone(),
        limits: snapshot.limits.clone(),
        roots,
        docs: snapshot.docs.clone(),
        file_roles: snapshot.file_roles.clone(),
        ignored_names: snapshot.ignored_names.clone(),
        adapter_version: snapshot.adapter_version.clone(),
        digest: snapshot.digest.clone(),
        linked_workspaces: snapshot.linked_workspaces.clone(),
        owners: snapshot.owners.clone(),
        aliases: snapshot.aliases.clone(),
        specs,
        specs_dirs: snapshot.specs_dirs.clone(),
        workflows_dirs: snapshot.workflows_dirs.clone(),
        lint_dirs: snapshot.lint_dirs.clone(),
        frameworks_dirs: snapshot.frameworks_dirs.clone(),
        roadmap: snapshot.roadmap.clone(),
        hooks: Default::default(),
        state_store,
        state_db,
        retain_traces: snapshot.retain_traces,
        index_zones: snapshot.index_zones.clone(),
        debug: false,
    })
}

/// Resolves the persisted adapter path recorded in SQLite database metadata.
pub fn persisted_adapter_path(
    root: &Path,
    value: &Value,
) -> std::result::Result<Option<PathBuf>, AcddError> {
    let invalid = |msg: String| AcddError::new(ErrorCode::WorkflowSchemaInvalid, msg);
    match value.get("adapter_path") {
        None | Some(Value::Null) => Ok(None),
        Some(path) => {
            let raw = path
                .as_str()
                .filter(|s| !s.is_empty())
                .ok_or_else(|| invalid("invalid persisted adapter path".into()))?;
            let candidate = Path::new(raw);
            // allow-discard: fall back to uncanonicalized root when path does not yet exist
            let base = crate::fs::canonicalize_path(root).unwrap_or_else(|_| root.to_path_buf());
            if candidate.is_absolute() {
                if let Ok(rel) = candidate
                    .strip_prefix(&base)
                    .or_else(|_| candidate.strip_prefix(root))
                {
                    return Ok(Some(
                        checked_child(&base, rel).map_err(|e| invalid(e.to_string()))?,
                    ));
                }
                if candidate
                    .components()
                    .any(|c| matches!(c, std::path::Component::ParentDir))
                {
                    return Err(invalid(
                        "persisted adapter path must not contain parent traversal".into(),
                    ));
                }
                crate::fs::confined_dirs::check_ancestors_no_symlinks_abs(candidate)
                    .map_err(|e| invalid(e.to_string()))?;
                if let Ok(meta) = fs::symlink_metadata(candidate) {
                    if meta.file_type().is_symlink() {
                        return Err(invalid(
                            "persisted adapter path must not be a symlink".into(),
                        ));
                    }
                }
                Ok(Some(crate::fs::normalize_path(candidate)))
            } else {
                Ok(Some(
                    checked_child(&base, candidate).map_err(|e| invalid(e.to_string()))?,
                ))
            }
        }
    }
}

/// Reads and reconstructs an Adapter from a deserialized JSON Value via [`PersistedAdapterSnapshot`].
pub fn read_policy_from_value(
    root: &Path,
    value: &Value,
) -> std::result::Result<Adapter, AcddError> {
    let snapshot: PersistedAdapterSnapshot =
        serde_json::from_value(value.clone()).map_err(|e| {
            AcddError::new(
                ErrorCode::WorkflowSchemaInvalid,
                format!("invalid persisted adapter snapshot: {e}"),
            )
        })?;
    read_policy_from_snapshot(root, &snapshot)
}

/// Validate a configured search-directory list (`specs_dirs`, `workflows_dirs`, `lint_dirs`).
fn validate_confined_search_dirs(
    dirs: &[String],
    key_name: &str,
    error_code: ErrorCode,
) -> Result<(), AcddError> {
    for dir in dirs {
        let trimmed = dir.trim();
        if trimmed.is_empty() || trimmed.contains('\\') || !safe_relative(Path::new(trimmed)) {
            return Err(AcddError::new(
                error_code,
                format!("{key_name} entry '{dir}' must be a relative plain path"),
            ));
        }
    }
    Ok(())
}
