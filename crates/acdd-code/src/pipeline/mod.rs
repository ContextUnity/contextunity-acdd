//! Indexing pipeline orchestration for cold builds and incremental delta runs.

mod budget;
mod cold;
mod cold_extraction;
/// Workspace component ownership graph assigned by full and delta builds.
pub mod component_graph;
mod delta;
mod delta_frontiers;
mod delta_hydration;
mod delta_persist;
/// Test fault-injection hooks.
pub mod hooks;
mod hydration;
mod invalidation;
mod runtime;
/// Shared pipeline build utilities.
pub mod shared;
mod staging;

#[cfg(any(test, feature = "test-support"))]
pub use crate::models::SourceSnapshotMismatch;
pub use cold::build;
#[cfg(any(test, feature = "test-support"))]
pub use cold::{build_with_selection_and_guard, validate_code_map_target};
pub use delta::delta_with_selection;
#[cfg(any(test, feature = "test-support"))]
pub use delta::{delta_with_selection_and_guard, delta_with_test_hooks};

const SMALL_DELTA_MAX_FILES: usize = 5;

fn is_delta_ineligible_path(path: &str) -> bool {
    path.starts_with('[')
        || path == acdd_core::config::ACDD_CONFIG_FILE
        || path.starts_with(".acdd/")
        || std::path::Path::new(path)
            .file_name()
            .and_then(|n| n.to_str())
            .is_some_and(crate::languages::dependency_registry::is_dependency_manifest_filename)
}

fn reconcile_extraction_skip(
    prepared: &cold::PreparedColdScan,
    candidate: &crate::scanner::BuildCandidate,
    prev_skip: &crate::scanner::SkippedFile,
) -> bool {
    use crate::scanner::admission::{read_classified_source, ClassifiedSource};
    use acdd_core::contracts::facts::AdmissionSkipReason;
    if prev_skip.reason == AdmissionSkipReason::Oversized
        || prev_skip.bytes != candidate.bytes
        || prev_skip.language != candidate.language
        || prev_skip.is_doc != candidate.is_doc
    {
        return false;
    }
    let Ok(full_path) =
        acdd_core::config::resolve_file_path(&prepared.root, &prepared.adapter, &candidate.path)
    else {
        return false;
    };
    match read_classified_source(&full_path, prepared.adapter.limits.max_file_bytes) {
        Ok(Some(ClassifiedSource::Skip(reason))) if reason == prev_skip.reason => {
            std::fs::symlink_metadata(&full_path)
                .is_ok_and(|meta| candidate.matches_metadata(&meta))
        }
        _ => false,
    }
}

fn classify_fastpath_changes(
    prepared: &cold::PreparedColdScan,
    snapshot: &crate::store::facade::pipeline_facade::ExistingIndexSnapshot,
) -> Option<Vec<std::path::PathBuf>> {
    use std::collections::{BTreeSet, HashMap};
    let scan = &prepared.scan;
    let prev: HashMap<_, _> = snapshot.previous.iter().map(|e| (&e.path, e)).collect();
    let skips: HashMap<_, _> = snapshot
        .previous_skipped
        .iter()
        .map(|s| (&s.path, s))
        .collect();
    let mut matched_skips = 0usize;
    for s in &scan.skipped {
        if !skips.get(&s.path).is_some_and(|p| p.same_observation(s)) {
            return None;
        }
        matched_skips += 1;
    }
    let (mut changed, mut seen) = (BTreeSet::new(), BTreeSet::new());
    for c in &scan.candidates {
        if let Some(prev_skip) = skips.get(&c.path) {
            if !reconcile_extraction_skip(prepared, c, prev_skip) {
                return None;
            }
            matched_skips += 1;
            continue;
        }
        seen.insert(&c.path);
        let ckey = (
            c.bytes,
            c.mtime_ns,
            c.identity,
            c.language.as_str(),
            c.is_doc,
        );
        if let Some(p) = prev.get(&c.path) {
            if ckey
                != (
                    p.bytes,
                    p.mtime_ns,
                    p.identity,
                    p.language.as_str(),
                    p.is_doc,
                )
            {
                changed.insert(&c.path);
            }
        } else {
            changed.insert(&c.path);
        }
    }
    if matched_skips != skips.len() {
        return None;
    }
    changed.extend(prev.keys().copied().filter(|p| !seen.contains(p)));
    if changed.len() > SMALL_DELTA_MAX_FILES || changed.iter().any(|p| is_delta_ineligible_path(p))
    {
        return None;
    }
    Some(changed.into_iter().map(std::path::PathBuf::from).collect())
}

fn try_fastpath_build(
    prepared: &cold::PreparedColdScan,
    test_hooks: Option<&hooks::PipelineTestHooks>,
) -> anyhow::Result<Option<acdd_core::ports::code_client::BuildReportView>> {
    use crate::store::{facade::pipeline_facade, reader::ExpectedIdentity};
    use acdd_core::ports::code_client::BuildReportView;
    let id = ExpectedIdentity {
        canonical_root: &prepared.root,
        adapter_digest: &prepared.adapter.digest,
        manifest_digest: prepared.dependencies.digest(),
    };
    let Ok(snap) = pipeline_facade::probe_verified_index(&prepared.output, id) else {
        return Ok(None);
    };
    if snap.stored_adapter.adapter_path != prepared.adapter.adapter_path
        || snap.stored_adapter.linked_workspaces != prepared.adapter.linked_workspaces
    {
        return Ok(None);
    }
    let Some(modified) = classify_fastpath_changes(prepared, &snap) else {
        return Ok(None);
    };
    let (mode, output_root, files, (nodes, edges, doc_sections), verification_cache) =
        if modified.is_empty() {
            (
                shared::BuildMode::UpToDate,
                snap.output_root,
                snap.previous.len() as u64,
                snap.counts,
                true,
            )
        } else {
            match delta::delta_for_build_fastpath(
                &prepared.root,
                &prepared.output,
                &modified,
                prepared.adapter.adapter_path.as_deref(),
                test_hooks,
            )? {
                delta::FastpathDelta::Declined => return Ok(None),
                delta::FastpathDelta::Cold(report) => return Ok(Some(*report)),
                delta::FastpathDelta::Incremental(exec) => (
                    shared::BuildMode::IncrementalDelta,
                    exec.output_root,
                    exec.files,
                    exec.counts,
                    exec.verification_cache,
                ),
            }
        };
    Ok(Some(BuildReportView {
        output_root,
        files,
        output: prepared.output.display().to_string(),
        build_mode: Some(mode.into()),
        nodes: Some(nodes),
        edges: Some(edges),
        doc_sections: Some(doc_sections),
        node_row_count: None,
        node_row_insert_ms: None,
        rows_ms: None,
        link_ms: None,
        link_wait_ms: None,
        scan_ms: Some(prepared.scan_ms),
        extract_ms: None,
        extract_wall_ms: None,
        extract_cpu_ms: None,
        components_ms: None,
        sqlite_ingest_ms: None,
        persist_ms: None,
        verify_ms: None,
        publish_ms: None,
        elapsed_ms: Some(prepared.started.elapsed().as_secs_f64() * 1000.0),
        staged_disk_bytes: None,
        linking_facts_mode: None,
        preencoded_facts_ms: None,
        memory_budget_bytes: None,
        scanned_files: Some(prepared.scan.report.files as u64),
        scanned_bytes: Some(prepared.scan.report.bytes),
        verification_cache: Some(verification_cache),
        pipeline: None,
        persistence: None,
        linker: None,
        framework_rule_diagnostics: Vec::new(),
        cleanup_error: None,
    }))
}

fn build_with_options_inner(
    root: &std::path::Path,
    output: &std::path::Path,
    adapter_path: Option<&std::path::Path>,
    full: bool,
    test_hooks: Option<&hooks::PipelineTestHooks>,
) -> anyhow::Result<acdd_core::ports::code_client::BuildReportView> {
    let prepared = cold::prepare_cold_scan(root, output, adapter_path)?;
    if !full && prepared.output.is_file() {
        if let Some(report) = try_fastpath_build(&prepared, test_hooks)? {
            return Ok(report);
        }
    }
    cold::atomic_build(prepared, None, None)
}

/// Builds and publishes a sealed index; when `full` is `false`, unchanged workspaces return
/// `BuildMode::UpToDate` and conservative `1..=5`-file regular edits delegate to incremental delta.
pub fn build_with_options(
    root: &std::path::Path,
    output: &std::path::Path,
    adapter_path: Option<&std::path::Path>,
    full: bool,
) -> anyhow::Result<acdd_core::ports::code_client::BuildReportView> {
    build_with_options_inner(root, output, adapter_path, full, None)
}

/// Builds and publishes a sealed index with test synchronization hooks on the fast-path seam.
#[cfg(any(test, feature = "test-support"))]
pub fn build_with_options_and_hooks(
    root: &std::path::Path,
    output: &std::path::Path,
    adapter_path: Option<&std::path::Path>,
    full: bool,
    test_hooks: &hooks::PipelineTestHooks,
) -> anyhow::Result<acdd_core::ports::code_client::BuildReportView> {
    build_with_options_inner(root, output, adapter_path, full, Some(test_hooks))
}

/// File-role classifier of the workspace at `root`, configured exactly as an index build configures it.
pub fn workspace_file_role_classifier(
    root: &std::path::Path,
    adapter: &acdd_core::config::Adapter,
) -> anyhow::Result<acdd_core::file_roles::FileRoleClassifier> {
    let dependencies =
        crate::languages::dependency_registry::DependencyRegistry::try_collect_with_scan_config(
            root,
            Some(adapter),
        )?;
    Ok(shared::file_role_classifier(adapter, &dependencies))
}

/// Workspace file-role classifier for live (unindexed) paths: the index-build classifier, or the declared
/// `file_roles:`/documentation inputs alone when the dependency scan fails.
pub fn effective_file_role_classifier(
    root: &std::path::Path,
    adapter: &acdd_core::config::Adapter,
) -> acdd_core::file_roles::FileRoleClassifier {
    // allow-discard: fall back to adapter file_roles config
    workspace_file_role_classifier(root, adapter).unwrap_or_else(|_| {
        acdd_core::file_roles::FileRoleClassifier::new(
            acdd_core::file_roles::FileRoleConfig::from_adapter(adapter),
        )
    })
}

/// Typed facts of one in-memory source, extracted exactly as an index build extracts a file (in-memory rule evals).
pub(crate) fn extract_source_facts(
    file: &crate::models::FileEntry,
    source: &str,
    known_zones: Option<&std::collections::BTreeSet<String>>,
) -> anyhow::Result<crate::semantic::typed_facts::TypedFacts> {
    let registry =
        crate::languages::dependency_registry::DependencyRegistry::bundled_framework_rules();
    shared::extract_typed_source_with_digest(file, source, &file.digest, registry, &[], known_zones)
}

/// Typed indexing store facade over the cold and incremental delta pipelines.
pub struct CodeMapStore<'a> {
    worktree: &'a std::path::Path,
    db: &'a std::path::Path,
}

impl<'a> CodeMapStore<'a> {
    /// Bind a `CodeMapStore` to `worktree` and target `db` path.
    pub fn new(worktree: &'a std::path::Path, db: &'a std::path::Path) -> Self {
        Self { worktree, db }
    }

    /// Run a full cold build into `db`, optionally using `adapter_path`.
    pub fn build(
        &self,
        adapter_path: Option<&std::path::Path>,
    ) -> Result<(), crate::store::IndexError> {
        build(self.worktree, self.db, adapter_path)
            .map(|_| ())
            .map_err(crate::store::IndexError::from_anyhow)
    }

    /// Run an incremental delta update for `modified` paths, classifying `SourceSnapshotMismatch`.
    pub fn delta(
        &self,
        modified: &[std::path::PathBuf],
        adapter_path: Option<&std::path::Path>,
    ) -> Result<(), crate::store::IndexError> {
        delta_with_selection(self.worktree, self.db, modified, adapter_path)
            .map(|_| ())
            .map_err(crate::store::IndexError::from_anyhow)
    }
}

// ---------------------------------------------------------------------------
// Incremental Delta Indexing
// ---------------------------------------------------------------------------

#[cfg(all(test, feature = "lang-rust"))]
mod tests;
