use super::cold::validate_code_map_target;
use super::delta_frontiers::{compute_delta_frontiers, DeltaAdmission};
use super::delta_hydration::hydrate_and_link_delta;
use super::delta_persist::persist_and_report_delta;
use super::hooks::PipelineTestHooks;
use crate::db::{
    cache,
    writer::pipeline_session::{self, PipelineDbSession},
};
use crate::languages::{self, dependency_registry::DependencyRegistry};
use crate::models::FileEntry;
use crate::models::SourceSnapshotMismatch;
use crate::scanner::{self, load_adapter_with_lint};
use acdd_core::subsystems::SubsystemId;
use acdd_core::{
    config::{self, checked_child, ENGINE_SCHEMA_VERSION},
    errors::{AcddError, ErrorCode},
    fs::workspace_paths::canonical_root,
};
use anyhow::{bail, Context, Result};
use serde_json::Value;
use std::{
    collections::{BTreeMap, BTreeSet},
    path::{Path, PathBuf},
    time::Instant,
};

/// Applies a delta with an explicit adapter selection, retaining legacy persisted-policy defaults.
pub fn delta_with_selection(
    root: &Path,
    db: &Path,
    modified: &[PathBuf],
    adapter: Option<&Path>,
    cache_dir: Option<&Path>,
) -> Result<Value> {
    delta_inner(root, db, modified, adapter, cache_dir, None, None)
}

/// Applies a delta with an explicit adapter selection and pre-publish daemon guard.
pub fn delta_with_selection_and_guard(
    root: &Path,
    db: &Path,
    modified: &[PathBuf],
    adapter: Option<&Path>,
    cache_dir: Option<&Path>,
    before_publish: Option<&(dyn Fn() -> Result<()> + Sync)>,
) -> Result<Value> {
    delta_inner(root, db, modified, adapter, cache_dir, None, before_publish)
}

/// Applies a delta with test synchronization around a persistence failure.
#[cfg(any(test, feature = "test-support"))]
pub fn delta_with_test_hooks(
    root: &Path,
    db: &Path,
    modified: &[PathBuf],
    cache_dir: &Path,
    hooks: &PipelineTestHooks,
) -> Result<Value> {
    delta_inner(root, db, modified, None, Some(cache_dir), Some(hooks), None)
}

fn rebuild_with_cache_dir(
    root: &Path,
    db: &Path,
    adapter: Option<&Path>,
    cache_dir: Option<&Path>,
    before_publish: Option<&(dyn Fn() -> Result<()> + Sync)>,
) -> Result<Value> {
    super::cold::build_with_selection_and_guard(root, db, adapter, cache_dir, None, before_publish)
}

enum AdmissionResult {
    RebuildCold(Option<PathBuf>),
    Admitted(Box<DeltaAdmission>),
}

fn ensure_any_module_enabled(adapter: &config::Adapter) -> Result<()> {
    let resolved = adapter.modules.resolve();
    if !resolved.contains(SubsystemId::Code) && !resolved.contains(SubsystemId::Docs) {
        return Err(AcddError::new(
            ErrorCode::FeatureDisabled,
            "FEATURE_DISABLED: both 'code' and 'docs' modules are disabled",
        )
        .into());
    }
    Ok(())
}

fn validate_delta_inventory(
    root: &Path,
    adapter: &config::Adapter,
    scan: &scanner::ScanReport,
    inventory: &BTreeMap<&str, &FileEntry>,
    previous: &BTreeMap<&str, &FileEntry>,
    modified: &BTreeSet<String>,
) -> Result<()> {
    for (path, old) in previous {
        if !modified.contains(*path) && inventory.get(path).is_none_or(|f| f.digest != old.digest) {
            return Err(SourceSnapshotMismatch(format!("unlisted source change: {path}")).into());
        }
    }
    for path in inventory.keys() {
        if !previous.contains_key(path) && !modified.contains(*path) {
            return Err(SourceSnapshotMismatch(format!("unlisted source addition: {path}")).into());
        }
    }
    let existing = scanner::exact_paths_exist(
        root,
        adapter,
        modified
            .iter()
            .filter(|path| {
                !inventory.contains_key(path.as_str()) && !scan.matched_excluded.contains(*path)
            })
            .map(String::as_str),
    )?;
    for path in modified {
        if inventory.contains_key(path.as_str()) {
            continue;
        }
        if scan.matched_excluded.contains(path) || existing.contains(path) {
            bail!("modified path outside admitted inventory: {path}");
        }
        if !previous.contains_key(path.as_str()) {
            bail!("deletion was not in previous inventory: {path}");
        }
    }
    Ok(())
}

fn admit_delta_generation(
    root: &Path,
    db: &Path,
    modified: &[PathBuf],
    selected_adapter: Option<&Path>,
) -> Result<AdmissionResult> {
    if modified.is_empty() {
        bail!("delta requires at least one modified path");
    }
    let root = canonical_root(root)?;
    // Reject invalid explicit policy before opening or publishing an index generation.
    let selected_adapter = selected_adapter
        .map(|path| load_adapter_with_lint(&root, Some(path)))
        .transpose()?;
    if let Some(adapter) = selected_adapter.as_ref() {
        ensure_any_module_enabled(adapter)?;
    }
    let generation_lock = cache::exclusive_lock(db)?;
    let _idle_readers_guard = crate::db::reader::idle::release_idle_readers(db)?;
    let (schema_compatible, previous_adapter_path) =
        pipeline_session::probe_schema_and_adapter(db, &root, ENGINE_SCHEMA_VERSION)?;
    if !schema_compatible {
        drop(_idle_readers_guard);
        drop(generation_lock);
        let adapter_path = selected_adapter
            .as_ref()
            .and_then(|adapter| adapter.adapter_path.as_deref())
            .or(previous_adapter_path.as_deref())
            .map(Path::to_path_buf);
        return Ok(AdmissionResult::RebuildCold(adapter_path));
    }
    let (admitted, adapter) = PipelineDbSession::open_admitted(db, &root)?;
    let admitted_identity = cache::identity(db)?;
    let expected = admitted.query_metadata("output_root")?;
    let current_adapter = match selected_adapter {
        Some(adapter) => adapter,
        None => load_adapter_with_lint(&root, adapter.adapter_path.as_deref())?,
    };
    ensure_any_module_enabled(&current_adapter)?;
    config::check_root_scope(&root, current_adapter.limits.allow_broad_root)?;
    for path in modified {
        checked_child(&root, path).with_context(|| format!("inspect {}", path.display()))?;
    }
    let manifests_changed = current_adapter
        .modules
        .is_subsystem_enabled(SubsystemId::Code)
        && modified.iter().any(|path| {
            path.file_name()
                .and_then(|name| name.to_str())
                .is_some_and(languages::dependency_registry::is_dependency_manifest_filename)
        });
    if current_adapter.digest != adapter.digest
        || current_adapter.adapter_path != adapter.adapter_path
        || current_adapter.linked_workspaces != adapter.linked_workspaces
        || manifests_changed
    {
        drop(admitted);
        drop(_idle_readers_guard);
        drop(generation_lock);
        return Ok(AdmissionResult::RebuildCold(current_adapter.adapter_path));
    }
    let previous = admitted.inventory_snapshot()?;
    let watched: BTreeSet<String> = previous
        .iter()
        .map(|entry| entry.path.clone())
        .chain(
            modified
                .iter()
                .map(|path| path.to_string_lossy().replace('\\', "/")),
        )
        .collect();
    let scanning = Instant::now();
    let mut scan = scanner::scan_reusing_watching(&root, &adapter, &previous, &watched)?;
    let scan_ms = scanning.elapsed().as_secs_f64() * 1000.;
    let dependencies = DependencyRegistry::try_collect_with_paths(
        &root,
        Some(&adapter),
        &scan.dependency_manifests,
    )?;
    let classifier = super::shared::file_role_classifier(&adapter, &dependencies);
    for entry in &mut scan.entries {
        entry.set_role(classifier.classify(&entry.path));
    }
    let previous_manifest_digest = admitted.query_metadata_opt("manifest_digest")?;
    if previous_manifest_digest.as_deref() != Some(dependencies.digest()) {
        drop(admitted);
        drop(_idle_readers_guard);
        drop(generation_lock);
        return Ok(AdmissionResult::RebuildCold(adapter.adapter_path));
    }
    let modified: BTreeSet<String> = modified
        .iter()
        .map(|p| {
            checked_child(&root, p).with_context(|| format!("inspect {}", p.display()))?;
            Ok(p.to_string_lossy().replace('\\', "/"))
        })
        .collect::<Result<_>>()?;
    let inventory_owned: BTreeMap<String, FileEntry> = scan
        .entries
        .iter()
        .map(|f| (f.path.clone(), f.clone()))
        .collect();
    let previous_owned = previous;
    let inventory: BTreeMap<&str, &FileEntry> = inventory_owned
        .iter()
        .map(|(k, v)| (k.as_str(), v))
        .collect();
    let previous: BTreeMap<&str, &FileEntry> = previous_owned
        .iter()
        .map(|f| (f.path.as_str(), f))
        .collect();
    validate_delta_inventory(&root, &adapter, &scan, &inventory, &previous, &modified)?;

    Ok(AdmissionResult::Admitted(Box::new(DeltaAdmission {
        root,
        adapter,
        dependencies,
        scan,
        inventory: inventory_owned,
        previous: previous_owned,
        modified,
        scan_ms,
        generation_lock,
        idle_readers_guard: _idle_readers_guard,
        admitted,
        admitted_identity,
        expected,
    })))
}

pub(super) fn delta_inner(
    root: &Path,
    db: &Path,
    modified: &[PathBuf],
    selected_adapter: Option<&Path>,
    cache_dir: Option<&Path>,
    test_hooks: Option<&PipelineTestHooks>,
    before_publish: Option<&(dyn Fn() -> Result<()> + Sync)>,
) -> Result<Value> {
    validate_code_map_target(root, db)?;
    let started = Instant::now();

    let admission = match admit_delta_generation(root, db, modified, selected_adapter)? {
        AdmissionResult::RebuildCold(adapter_path) => {
            if let Some(guard) = before_publish {
                guard()?;
            }
            return rebuild_with_cache_dir(
                root,
                db,
                adapter_path.as_deref(),
                cache_dir,
                before_publish,
            );
        }
        AdmissionResult::Admitted(admission) => *admission,
    };

    let frontiers = compute_delta_frontiers(&admission, cache_dir)?;
    let hydration = hydrate_and_link_delta(&admission, frontiers)?;
    if let Some(guard) = before_publish {
        guard()?;
    }
    persist_and_report_delta(admission, hydration, db, started, test_hooks)
}
