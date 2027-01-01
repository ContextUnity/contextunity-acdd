use super::cold::validate_code_map_target;
use super::delta_frontiers::{compute_delta_frontiers, DeltaAdmission};
use super::delta_hydration::hydrate_and_link_delta;
use super::delta_persist::persist_and_report_delta;
use super::hooks::PipelineTestHooks;
use crate::languages::{self, dependency_registry::DependencyRegistry};
use crate::models::FileEntry;
use crate::models::SourceSnapshotMismatch;
use crate::scanner::{self, load_adapter_with_lint};
use crate::store::{
    cache,
    writer::pipeline_session::{self, PipelineDbSession},
};
use acdd_core::ports::code_client::DeltaReport;
use acdd_core::subsystems::SubsystemId;
use acdd_core::{
    config::{self, checked_child, ENGINE_SCHEMA_VERSION},
    errors::{AcddError, ErrorCode},
    fs::workspace_paths::canonical_root,
};
use anyhow::{bail, Context, Result};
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
) -> Result<DeltaReport> {
    delta_inner(root, db, modified, adapter, None, None)
}

/// Applies a delta with an explicit adapter selection and pre-publish daemon guard.
#[cfg(any(test, feature = "test-support"))]
pub fn delta_with_selection_and_guard(
    root: &Path,
    db: &Path,
    modified: &[PathBuf],
    adapter: Option<&Path>,
    before_publish: Option<&(dyn Fn() -> Result<()> + Sync)>,
) -> Result<DeltaReport> {
    delta_inner(root, db, modified, adapter, None, before_publish)
}

/// Applies a delta with test synchronization around a persistence failure.
#[cfg(any(test, feature = "test-support"))]
pub fn delta_with_test_hooks(
    root: &Path,
    db: &Path,
    modified: &[PathBuf],
    hooks: &PipelineTestHooks,
) -> Result<DeltaReport> {
    crate::linker::ensure_profile_linker_dispatch();
    delta_inner(root, db, modified, None, Some(hooks), None)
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

fn ensure_no_unlisted_changes(
    inventory: &BTreeMap<&str, &FileEntry>,
    previous: &BTreeMap<&str, &FileEntry>,
    curr_skipped: &BTreeMap<&str, &scanner::SkippedFile>,
    previous_skipped: &BTreeMap<&str, &scanner::SkippedFile>,
    modified: &BTreeSet<String>,
) -> Result<()> {
    for (path, old) in previous {
        if !modified.contains(*path) && inventory.get(path).is_none_or(|f| f.digest != old.digest) {
            return Err(SourceSnapshotMismatch(format!("unlisted source change: {path}")).into());
        }
    }
    for (path, old) in previous_skipped {
        if !modified.contains(*path)
            && curr_skipped
                .get(path)
                .is_none_or(|s| !s.same_observation(old))
        {
            return Err(SourceSnapshotMismatch(format!("unlisted skipped change: {path}")).into());
        }
    }
    for path in inventory.keys() {
        if !previous.contains_key(path) && !modified.contains(*path) {
            return Err(SourceSnapshotMismatch(format!("unlisted source addition: {path}")).into());
        }
    }
    for path in curr_skipped.keys() {
        if !previous_skipped.contains_key(path) && !modified.contains(*path) {
            return Err(
                SourceSnapshotMismatch(format!("unlisted skipped addition: {path}")).into(),
            );
        }
    }
    Ok(())
}

fn validate_delta_inventory(
    root: &Path,
    adapter: &config::Adapter,
    scan: &scanner::ScanReport,
    inventory: &BTreeMap<&str, &FileEntry>,
    previous: &BTreeMap<&str, &FileEntry>,
    previous_skipped: &BTreeMap<&str, &scanner::SkippedFile>,
    modified: &BTreeSet<String>,
) -> Result<()> {
    let curr_skipped: BTreeMap<&str, &scanner::SkippedFile> =
        scan.skipped.iter().map(|s| (s.path.as_str(), s)).collect();
    ensure_no_unlisted_changes(
        inventory,
        previous,
        &curr_skipped,
        previous_skipped,
        modified,
    )?;
    let existing = scanner::exact_paths_exist(
        root,
        adapter,
        modified
            .iter()
            .filter(|path| {
                !inventory.contains_key(path.as_str())
                    && !curr_skipped.contains_key(path.as_str())
                    && !scan.matched_excluded.contains(*path)
            })
            .map(String::as_str),
    )?;
    for path in modified {
        if inventory.contains_key(path.as_str()) || curr_skipped.contains_key(path.as_str()) {
            continue;
        }
        if scan.matched_excluded.contains(path) || existing.contains(path) {
            bail!("modified path outside admitted inventory: {path}");
        }
        if !previous.contains_key(path.as_str()) && !previous_skipped.contains_key(path.as_str()) {
            bail!("deletion was not in previous inventory: {path}");
        }
    }
    Ok(())
}

fn scan_and_classify_delta(
    root: &Path,
    adapter: &config::Adapter,
    previous: &[FileEntry],
    watched: &BTreeSet<String>,
) -> Result<(scanner::ScanReport, DependencyRegistry, f64)> {
    let scanning = Instant::now();
    let mut scan = scanner::scan_reusing_watching(root, adapter, previous, watched)?;
    let scan_ms = scanning.elapsed().as_secs_f64() * 1000.;
    let dependencies = DependencyRegistry::try_collect_with_paths(
        root,
        Some(adapter),
        &scan.dependency_manifests,
    )?;
    let classifier = super::shared::file_role_classifier(adapter, &dependencies);
    for entry in &mut scan.entries {
        entry.set_role(classifier.classify(&entry.path));
    }
    for skip in &mut scan.skipped {
        skip.role = classifier.classify(&skip.path);
    }
    Ok((scan, dependencies, scan_ms))
}

fn admit_delta_generation(
    root: &Path,
    db: &Path,
    modified: &[PathBuf],
    selected_adapter: Option<&Path>,
    test_hooks: Option<&PipelineTestHooks>,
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
    if let Some(hook) = test_hooks.and_then(|hooks| hooks.before_generation_lock.as_ref()) {
        hook(db);
    }
    let generation_lock = cache::exclusive_lock(db)?;
    let _idle_readers_guard = crate::store::reader::idle::release_idle_readers(db)?;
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
    let previous_skipped_owned = admitted.skipped_files()?;
    let watched = scanner::watched_paths(
        &previous,
        &previous_skipped_owned,
        modified
            .iter()
            .map(|path| path.to_string_lossy().replace('\\', "/")),
    );
    let (scan, dependencies, scan_ms) =
        scan_and_classify_delta(&root, &adapter, &previous, &watched)?;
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
    let previous_skipped: BTreeMap<&str, &scanner::SkippedFile> = previous_skipped_owned
        .iter()
        .map(|s| (s.path.as_str(), s))
        .collect();
    validate_delta_inventory(
        &root,
        &adapter,
        &scan,
        &inventory,
        &previous,
        &previous_skipped,
        &modified,
    )?;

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

/// Outcome of delegating a conservative `1..=5`-file build fast-path to incremental delta.
pub(super) enum FastpathDelta {
    Declined,
    Cold(Box<acdd_core::ports::code_client::BuildReportView>),
    Incremental(super::delta_persist::DeltaExecution),
}

fn delta_primary(
    root: &Path,
    db: &Path,
    modified: &[PathBuf],
    selected_adapter: Option<&Path>,
    test_hooks: Option<&PipelineTestHooks>,
    before_publish: Option<&(dyn Fn() -> Result<()> + Sync)>,
) -> Result<FastpathDelta> {
    validate_code_map_target(root, db, selected_adapter)?;
    let started = Instant::now();
    let admission = match admit_delta_generation(root, db, modified, selected_adapter, test_hooks)?
    {
        AdmissionResult::RebuildCold(adapter_path) => {
            if let Some(guard) = before_publish {
                guard()?;
            }
            let report = super::cold::build_with_selection_and_guard(
                root,
                db,
                adapter_path.as_deref(),
                None,
                before_publish,
            )?;
            return Ok(FastpathDelta::Cold(Box::new(report)));
        }
        AdmissionResult::Admitted(admission) => *admission,
    };
    let hydration = if is_pure_skip_only_delta(&admission) {
        empty_skip_only_hydration(&admission.modified)
    } else {
        let frontiers = compute_delta_frontiers(&admission)?;
        hydrate_and_link_delta(&admission, frontiers)?
    };
    if let Some(guard) = before_publish {
        guard()?;
    }
    Ok(FastpathDelta::Incremental(persist_and_report_delta(
        admission, hydration, db, started, test_hooks,
    )?))
}

pub(super) fn delta_for_build_fastpath(
    root: &Path,
    db: &Path,
    modified: &[PathBuf],
    selected_adapter: Option<&Path>,
    test_hooks: Option<&PipelineTestHooks>,
) -> Result<FastpathDelta> {
    crate::linker::ensure_profile_linker_dispatch();
    if crate::store::facade::overlay::boundary_entry(root, Some(db))?.is_some() {
        return Ok(FastpathDelta::Declined);
    }
    delta_primary(root, db, modified, selected_adapter, test_hooks, None)
}

pub(super) fn delta_inner(
    root: &Path,
    db: &Path,
    modified: &[PathBuf],
    selected_adapter: Option<&Path>,
    test_hooks: Option<&PipelineTestHooks>,
    before_publish: Option<&(dyn Fn() -> Result<()> + Sync)>,
) -> Result<DeltaReport> {
    crate::linker::ensure_profile_linker_dispatch();
    if let Some(primary_root) = crate::store::facade::overlay::boundary_entry(root, Some(db))? {
        return delta_linked_worktree_overlay(
            root,
            &primary_root,
            modified,
            selected_adapter,
            before_publish,
        );
    }
    match delta_primary(
        root,
        db,
        modified,
        selected_adapter,
        test_hooks,
        before_publish,
    )? {
        FastpathDelta::Cold(report) => Ok(DeltaReport::Cold {
            output_root: report.output_root,
            files: report.files,
        }),
        FastpathDelta::Incremental(exec) => Ok(exec.report),
        FastpathDelta::Declined => unreachable!("boundary checked above"),
    }
}

fn delta_linked_worktree_overlay(
    root: &Path,
    primary_root: &Path,
    modified: &[PathBuf],
    selected_adapter: Option<&Path>,
    before_publish: Option<&(dyn Fn() -> Result<()> + Sync)>,
) -> Result<DeltaReport> {
    use crate::store::facade::overlay;

    let started = Instant::now();
    let wt_root = canonical_root(root)?;
    let primary_db = config::resolve_code_db_path(primary_root, None);
    if !primary_db.is_file() {
        bail!(
            "PRIMARY_INDEX_MISSING: primary code-map not found at '{}'; run 'acdd build' in the primary worktree first",
            primary_db.display()
        );
    }
    let overlay_path = overlay::overlay_path_for_worktree(primary_root, &wt_root)?;
    let generation_lock = cache::exclusive_lock(&primary_db)?;
    let _idle_readers_guard = crate::store::reader::idle::release_idle_readers(&primary_db)?;
    if let Err(err) = overlay::prune_stale_overlays_locked(primary_root, &primary_db) {
        eprintln!("stale overlay pruning skipped: {err:#}");
    }
    let (schema_compatible, _) = pipeline_session::probe_schema_and_adapter(
        &primary_db,
        primary_root,
        ENGINE_SCHEMA_VERSION,
    )?;
    if !schema_compatible {
        bail!(
            "PRIMARY_INDEX_STALE: primary code-map at '{}' requires rebuild before updating worktree overlay",
            primary_db.display()
        );
    }
    let (admitted, adapter) = PipelineDbSession::open_admitted(&primary_db, primary_root)?;
    let admitted_identity = cache::identity(&primary_db)?;
    let base_tree_oid = admitted.query_metadata("output_root")?;
    let wt_adapter_path = selected_adapter.map(Path::to_path_buf).or_else(|| {
        adapter.adapter_path.as_deref().and_then(|abs| {
            let rel = abs.strip_prefix(primary_root).ok()?;
            // allow-discard: fall back to default worktree adapter when remapped path escapes worktree
            checked_child(&wt_root, rel).ok().filter(|p| p.is_file())
        })
    });
    let current_adapter = load_adapter_with_lint(&wt_root, wt_adapter_path.as_deref())?;
    ensure_any_module_enabled(&current_adapter)?;
    config::check_root_scope(&wt_root, current_adapter.limits.allow_broad_root)?;

    let previous = admitted.inventory_snapshot()?;
    let prev_skipped_owned = admitted.skipped_files()?;
    let mut watched = scanner::watched_paths(&previous, &prev_skipped_owned, []);
    for path in modified {
        checked_child(&wt_root, path).with_context(|| format!("inspect {}", path.display()))?;
        watched.insert(path.to_string_lossy().replace('\\', "/"));
    }
    let (scan, dependencies, scan_ms) =
        scan_and_classify_delta(&wt_root, &current_adapter, &previous, &watched)?;
    let primary_manifest_digest = admitted.query_metadata_opt("manifest_digest")?;
    let manifests_changed = primary_manifest_digest.as_deref() != Some(dependencies.digest());
    let adapter_changed = current_adapter.digest != adapter.digest
        || current_adapter.linked_workspaces != adapter.linked_workspaces;
    let inventory_owned: BTreeMap<String, FileEntry> = scan
        .entries
        .iter()
        .map(|f| (f.path.clone(), f.clone()))
        .collect();
    let inventory: BTreeMap<&str, &FileEntry> = inventory_owned
        .iter()
        .map(|(k, v)| (k.as_str(), v))
        .collect();
    let prev_map: BTreeMap<&str, &FileEntry> =
        previous.iter().map(|f| (f.path.as_str(), f)).collect();
    let prev_skipped: BTreeMap<&str, &scanner::SkippedFile> = prev_skipped_owned
        .iter()
        .map(|s| (s.path.as_str(), s))
        .collect();
    if !modified.is_empty() {
        validate_overlay_modified_hints(
            &primary_db,
            &overlay_path,
            &previous,
            &prev_skipped_owned,
            &inventory,
            &scan,
            modified,
        )?;
    }
    let all_modified: BTreeSet<String> = scanner::diff_inventory_paths(
        &previous,
        &prev_skipped_owned,
        &scan.entries,
        &scan.skipped,
        true,
    )
    .into_iter()
    .map(str::to_owned)
    .collect();
    if all_modified.is_empty() && !manifests_changed && !adapter_changed {
        if let Some(guard) = before_publish {
            guard()?;
        }
        let _ = overlay::remove_overlay_bundle(&overlay_path);
        return Ok(DeltaReport::Overlay {
            base_tree_anchor: base_tree_oid,
            modified_files: 0,
            affected_files: 0,
            rewritten_files: 0,
        });
    }
    if manifests_changed || adapter_changed {
        if let Some(guard) = before_publish {
            guard()?;
        }
        overlay::remove_overlay_bundle_checked(&overlay_path)?;
        drop(admitted);
        drop(_idle_readers_guard);
        drop(generation_lock);
        let local_db = config::resolve_code_db_path(&wt_root, None);
        let report = super::cold::build_with_selection_and_guard(
            &wt_root,
            &local_db,
            wt_adapter_path.as_deref(),
            None,
            before_publish,
        )?;
        return Ok(DeltaReport::Cold {
            output_root: report.output_root,
            files: report.files,
        });
    }
    validate_delta_inventory(
        &wt_root,
        &current_adapter,
        &scan,
        &inventory,
        &prev_map,
        &prev_skipped,
        &all_modified,
    )?;

    let admission = DeltaAdmission {
        root: wt_root.clone(),
        adapter: current_adapter,
        dependencies,
        scan,
        inventory: inventory_owned,
        previous,
        modified: all_modified,
        scan_ms,
        generation_lock,
        idle_readers_guard: _idle_readers_guard,
        admitted,
        admitted_identity,
        expected: base_tree_oid.clone(),
    };
    let hydration = if is_pure_skip_only_delta(&admission) {
        empty_skip_only_hydration(&admission.modified)
    } else {
        let frontiers = compute_delta_frontiers(&admission)?;
        hydrate_and_link_delta(&admission, frontiers)?
    };
    let base_anchor = overlay::OverlayAnchor(base_tree_oid.clone());
    overlay::persist_worktree_overlay(overlay::OverlayWriteInputs {
        primary_root,
        primary_db: &primary_db,
        worktree_root: &wt_root,
        overlay_path: &overlay_path,
        base_tree_oid: &base_anchor,
        entries: &admission.scan.entries,
        skipped: &admission.scan.skipped,
        previous: &admission.previous,
        modified: &admission.modified,
        affected: &hydration.affected,
        replace_files: &hydration.replace_files,
        facts: &hydration.facts,
        graph: &hydration.graph,
        manifest_digest: admission.dependencies.digest(),
        before_publish,
    })?;
    let _ = started;
    Ok(DeltaReport::Overlay {
        base_tree_anchor: base_tree_oid,
        modified_files: admission.modified.len() as u64,
        affected_files: hydration.affected.len() as u64,
        rewritten_files: hydration.replace_files.len() as u64,
    })
}

fn is_pure_skip_only_delta(admission: &DeltaAdmission) -> bool {
    let prev_paths: BTreeSet<&str> = admission.previous.iter().map(|f| f.path.as_str()).collect();
    admission
        .modified
        .iter()
        .all(|p| !prev_paths.contains(p.as_str()) && !admission.inventory.contains_key(p.as_str()))
}

fn empty_skip_only_hydration(
    modified: &BTreeSet<String>,
) -> super::delta_hydration::DeltaHydrationAndLink {
    super::delta_hydration::DeltaHydrationAndLink {
        facts: BTreeMap::new(),
        graph: crate::models::compact_graph::CompactGraph::default(),
        affected: BTreeSet::new(),
        replace_files: modified.clone(),
        loaded_fact_files: 0,
        extract_ms: 0.0,
        hydrate_ms: 0.0,
        link_ms: 0.0,
    }
}

fn validate_overlay_modified_hints(
    primary_db: &Path,
    overlay_path: &Path,
    previous: &[FileEntry],
    previous_skipped: &[scanner::SkippedFile],
    inventory: &BTreeMap<&str, &FileEntry>,
    scan: &scanner::ScanReport,
    modified: &[PathBuf],
) -> Result<()> {
    let overlay_prev = crate::store::facade::overlay::overlay_inventory_if_anchored_locked(
        primary_db,
        overlay_path,
    )?;
    let (prev_entries, prev_skipped): (&[FileEntry], &[scanner::SkippedFile]) = match &overlay_prev
    {
        Some((entries, skipped, _)) => (entries.as_slice(), skipped.as_slice()),
        None => (previous, previous_skipped),
    };
    let validation_prev: BTreeSet<&str> = prev_entries
        .iter()
        .map(|f| f.path.as_str())
        .chain(prev_skipped.iter().map(|s| s.path.as_str()))
        .collect();
    let curr_skipped: BTreeSet<&str> = scan.skipped.iter().map(|s| s.path.as_str()).collect();
    for path in modified {
        let rel = path.to_string_lossy().replace('\\', "/");
        if !inventory.contains_key(rel.as_str())
            && !curr_skipped.contains(rel.as_str())
            && !validation_prev.contains(rel.as_str())
        {
            if scan.matched_excluded.contains(&rel) {
                bail!("modified path outside admitted inventory: {rel}");
            }
            bail!("deletion was not in previous inventory: {rel}");
        }
    }
    Ok(())
}
