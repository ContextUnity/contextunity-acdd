use super::cold_extraction::run_cold_pipeline;
use super::component_graph::components;
use super::hooks::PipelineTestHooks;
use super::runtime::ColdPipelineInputs;
use super::shared::{BuildMode, NONCE};
use crate::scanner::load_adapter_with_lint;
use crate::{
    ast,
    languages::dependency_registry::DependencyRegistry,
    linker, scanner,
    store::{
        cache,
        facade::pipeline_facade,
        reader as db_reader,
        writer::{self as db_writer, pipeline_session},
    },
};
use acdd_core::ports::code_client::{
    BuildLinkerBreakdownView, BuildPersistenceBreakdownView, BuildPipelineMetricsView,
    BuildReportView,
};
use acdd_core::subsystems::SubsystemId;
use acdd_core::{
    config::{
        self, resolve_code_db_path, resolve_memory_budget_bytes, resolve_state_db_path, Adapter,
    },
    errors::{AcddError, ErrorCode},
    fs::workspace_paths::canonical_root,
};
use anyhow::{bail, Context, Result};
use std::{
    fs::{self, OpenOptions},
    path::{Path, PathBuf},
    sync::{atomic::Ordering, Arc},
    time::Instant,
};

/// Scans build candidates while preserving skipped rows on both code-enabled and docs-only builds.
fn scan_cold_candidates(root: &Path, adapter: &Adapter) -> Result<scanner::ColdScanResult> {
    let mut scan = scanner::collect_for_build(root, adapter)?;
    if !adapter.modules.is_subsystem_enabled(SubsystemId::Code) {
        scan.dependency_manifests.clear();
    }
    Ok(scan)
}

fn prepare_stage_dir(output: &Path) -> Result<(PathBuf, PathBuf)> {
    let output = if output.is_absolute() {
        output.to_owned()
    } else {
        std::env::current_dir()?.join(output)
    };
    let parent = output.parent().context("output needs a parent")?;
    let mut ancestor = PathBuf::new();
    for part in parent.components() {
        ancestor.push(part);
        if !acdd_core::fs::path_identity::is_system_root_symlink(&ancestor)
            && fs::symlink_metadata(&ancestor).is_ok_and(|m| m.file_type().is_symlink())
        {
            bail!("output parent must not traverse a symlink");
        }
    }
    fs::create_dir_all(parent)?;
    let parent = acdd_core::fs::canonicalize_path(parent)?;
    if fs::symlink_metadata(&output).is_ok_and(|m| m.file_type().is_symlink()) {
        bail!("output must not be a symlink");
    }
    let stage = parent.join(format!(
        ".acdd-stage-{}-{}",
        std::process::id(),
        NONCE.fetch_add(1, Ordering::Relaxed)
    ));
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        fs::DirBuilder::new().mode(0o700).create(&stage)?;
    }
    #[cfg(not(unix))]
    {
        fs::create_dir(&stage)?;
    }
    Ok((output, stage))
}

fn publish_staged_generation(
    root: &Path,
    output: &Path,
    temporary: &Path,
    before_publish: Option<&(dyn Fn() -> Result<()> + Sync)>,
    started: Instant,
    report: &mut BuildReportView,
) -> Result<()> {
    let _generation_lock = cache::exclusive_lock(output)?;
    let _idle_readers_guard = crate::store::reader::idle::release_idle_readers(output)?;
    check_reserved_target_filename(output, output)?;
    check_existing_code_map_target(output, output)?;
    if let Some(guard) = before_publish {
        guard()?;
    }
    if manage_publication_sidecars(output, SidecarDisposition::Reject).is_err() {
        manage_publication_sidecars(output, SidecarDisposition::Allow)?;
        if output.exists() {
            pipeline_session::checkpoint_existing_delete_mode(output)?;
        }
        manage_publication_sidecars(output, SidecarDisposition::Remove)?;
    }
    manage_publication_sidecars(output, SidecarDisposition::Reject)?;
    acdd_core::fs::atomic::durable_rename(temporary, output)?;
    if let Err(err) = crate::store::facade::overlay::prune_stale_overlays_locked(root, output) {
        eprintln!("stale overlay pruning skipped after primary build: {err:#}");
    }
    let receipt = cache::publish_verified(output, root, &report.output_root);
    report.verification_cache = Some(match receipt {
        Ok(true) => true,
        Ok(false) => {
            eprintln!(
                "database published; verified receipt publication refused for {}",
                output.display()
            );
            false
        }
        Err(err) => {
            eprintln!(
                "database published; verified receipt publication failed for {}: {err:#}",
                output.display()
            );
            false
        }
    });
    let elapsed_ms = started.elapsed().as_secs_f64() * 1000.0;
    report.elapsed_ms = Some(elapsed_ms);
    if let Err(err) = crate::store::metrics::CodemapMetrics::new(
        root,
        BuildMode::Cold.as_str(),
        report.output_root.clone(),
        report.files,
        elapsed_ms,
    )
    .and_then(|metrics| crate::store::metrics::publish_codemap_metrics(root, &metrics))
    {
        eprintln!(
            "codemap metrics publication failed for {}: {err:#}",
            root.display()
        );
    }
    Ok(())
}

fn cleanup_stage_dir(stage: &Path, test_hooks: Option<&PipelineTestHooks>) -> Result<()> {
    if let Some(action) = test_hooks.and_then(|hooks| hooks.before_stage_cleanup.as_ref()) {
        action(stage);
    }
    let mut cleanup_errors = Vec::new();
    for suffix in ["-wal", "-shm", "-journal"] {
        let sidecar = stage.join(format!("generation.sqlite{suffix}"));
        match fs::symlink_metadata(&sidecar) {
            Ok(_) => {
                if let Err(err) = fs::remove_file(&sidecar) {
                    cleanup_errors.push(format!("remove sidecar {}: {err}", sidecar.display()));
                }
            }
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
            Err(err) => {
                cleanup_errors.push(format!("inspect sidecar {}: {err}", sidecar.display()))
            }
        }
    }
    if let Err(err) = fs::remove_dir_all(stage) {
        cleanup_errors.push(format!("remove stage {}: {err}", stage.display()));
    }
    if cleanup_errors.is_empty() {
        Ok(())
    } else {
        Err(anyhow::anyhow!(cleanup_errors.join("; ")))
    }
}

/// Scans admitted candidates, then stages and publishes one cold generation.
pub(super) fn atomic_build(
    prepared: PreparedColdScan,
    test_hooks: Option<Arc<PipelineTestHooks>>,
    before_publish: Option<&(dyn Fn() -> Result<()> + Sync)>,
) -> Result<BuildReportView> {
    let PreparedColdScan {
        root,
        output: resolved_output,
        adapter,
        scan: scan_res,
        dependencies,
        scan_ms,
        started,
    } = prepared;
    let (root, adapter) = (root.as_path(), &adapter);
    let memory_budget = test_hooks
        .as_ref()
        .and_then(|hooks| hooks.memory_budget_override)
        .map_or_else(|| resolve_memory_budget_bytes(&adapter.limits), Ok)?;
    let (output, stage) = prepare_stage_dir(&resolved_output)?;
    let temporary = stage.join("generation.sqlite");
    let payload_spool_path = stage.join("payloads.bin");
    let result: Result<BuildReportView> = (|| {
        let mut options = OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        options.open(&temporary)?;
        let mut payload_options = OpenOptions::new();
        payload_options.read(true).write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            payload_options.mode(0o600);
        }
        payload_options.open(&payload_spool_path)?;
        let session = pipeline_facade::open_temporary_session(
            &temporary,
            memory_budget,
            test_hooks.as_deref().is_some_and(|h| h.fail_consumer),
        )?;
        let extract_wall_start = Instant::now();
        let extract_cpu_start = acdd_core::platform::sys::process_cpu_time_ms();
        let mut linked_facts = db_reader::LinkedLocalFactsIndex::load(
            &adapter.linked_workspaces,
            scan_res.candidates.iter().map(|c| c.path.as_str()),
            &scan_res.dependency_manifests,
            memory_budget / 4,
        );
        linked_facts.load_same_workspace(
            &output,
            db_reader::ExpectedIdentity {
                canonical_root: root,
                adapter_digest: &adapter.digest,
                manifest_digest: dependencies.digest(),
            },
            scan_res.candidates.iter().map(|c| c.path.as_str()),
            memory_budget / 4,
        );
        let linked_facts = Arc::new(linked_facts);
        let (mut streamed, pipeline_metrics) = run_cold_pipeline(ColdPipelineInputs {
            root,
            payload_spool_path: &payload_spool_path,
            adapter,
            dependencies: Arc::clone(&dependencies),
            linked_facts: Arc::clone(&linked_facts),
            session,
            budget_bytes: memory_budget,
            candidates: scan_res.candidates,
            scan: scan_res.report,
            scan_ms,
            test_hooks: test_hooks.clone(),
        })?;
        // Release hydrated `local_facts` blobs before linking and graph persistence.
        let local_facts_hits = linked_facts.reused_count();
        drop(linked_facts);
        let extract_wall_ms = extract_wall_start.elapsed().as_secs_f64() * 1000.;
        let extract_cpu_ms = extract_cpu_start
            .zip(acdd_core::platform::sys::process_cpu_time_ms())
            .map(|(start, end)| (end - start).max(0.0));
        let framework_rule_diagnostics =
            crate::languages::dependency_registry::DependencyRegistry::framework_rule_diagnostics(
                &dependencies,
                streamed
                    .entries
                    .iter()
                    .map(|file| (file.path.as_str(), file.language.as_str())),
            )
            .into_iter()
            .map(map_framework_rule_diagnostic)
            .collect();
        let classifier = super::shared::file_role_classifier(adapter, &dependencies);
        let mut merged_skipped = scan_res.skipped;
        for skip in &mut merged_skipped {
            skip.role = classifier.classify(&skip.path);
        }
        merged_skipped.extend(streamed.skipped);
        merged_skipped.sort_by(|left, right| left.path.cmp(&right.path));
        streamed
            .entries
            .sort_by(|left, right| left.path.cmp(&right.path));
        let preparing_components = Instant::now();
        let mut changed_paths =
            ast::route_includes::compose_route_includes(&mut streamed.catalog.files);
        #[cfg(feature = "lang-rust")]
        changed_paths.extend(
            crate::languages::programming::rust::macros::project_cross_module_macros(
                &mut streamed.catalog.files,
                &|_| true,
            ),
        );
        changed_paths.extend(components(&mut streamed.catalog.files));
        for path in changed_paths {
            if let Some(payload) = streamed.staged_payloads.get_mut(&path) {
                payload.storage_rows.take();
            }
        }
        let components_ms = preparing_components.elapsed().as_secs_f64() * 1000.;

        let staged_disk_bytes = fs::metadata(&payload_spool_path)?.len();
        let mut link_ms = 0.0;
        let mut linker_timings = crate::models::compact_graph::LinkerTimings::default();
        let populate = pipeline_facade::populate_owned_session(
            &mut streamed.session,
            db_writer::PopulateOwnedParams {
                root,
                adapter,
                entries: &streamed.entries,
                skipped: &merged_skipped,
                catalog: streamed.catalog,
                build_inputs: db_writer::BuildInputs {
                    manifest_digest: dependencies.digest(),
                    memory_budget,
                    schema_ready: true,
                },
                staged_payloads: &mut streamed.staged_payloads,
                payload_spool_path: Some(&payload_spool_path),
            },
            |catalog| {
                let linking = Instant::now();
                let (graph, timings) = linker::link_compact_catalog_within_budget_with_timings(
                    catalog,
                    Some(root),
                    &dependencies,
                    memory_budget,
                );
                link_ms = linking.elapsed().as_secs_f64() * 1000.;
                linker_timings = timings;
                // Linker worker caches have been dropped; reclaim glibc arenas for persistence.
                acdd_core::platform::sys::trim_allocator_over_budget(memory_budget);
                graph
            },
        )?;
        let mut report = BuildReportView {
            output_root: populate.output_root,
            files: populate.files as u64,
            output: output.display().to_string(),
            build_mode: Some(BuildMode::Cold.into()),
            nodes: Some(u64::try_from(populate.nodes).unwrap_or(0)),
            edges: Some(populate.edges as u64),
            doc_sections: Some(populate.doc_sections as u64),
            node_row_count: Some(populate.node_row_count as u64),
            node_row_insert_ms: Some(populate.node_row_insert_ms),
            rows_ms: Some(populate.rows_ms),
            link_ms: Some(link_ms),
            link_wait_ms: Some(populate.link_wait_ms),
            scan_ms: Some(pipeline_metrics.scan_ms),
            extract_ms: Some(pipeline_metrics.extraction_ms),
            extract_wall_ms: Some(extract_wall_ms),
            extract_cpu_ms,
            components_ms: Some(components_ms),
            sqlite_ingest_ms: Some(pipeline_metrics.sqlite_ingest_ms),
            persist_ms: Some(populate.persist_ms),
            verify_ms: None,
            publish_ms: None,
            elapsed_ms: None,
            staged_disk_bytes: Some(staged_disk_bytes),
            linking_facts_mode: Some("symbol-catalog".to_owned()),
            preencoded_facts_ms: Some(0.0),
            memory_budget_bytes: Some(memory_budget),
            scanned_files: Some(pipeline_metrics.scanned_files as u64),
            scanned_bytes: Some(pipeline_metrics.scanned_bytes),
            verification_cache: None,
            pipeline: Some(BuildPipelineMetricsView {
                budget_bytes: pipeline_metrics.budget_bytes,
                peak_in_flight_bytes: pipeline_metrics.peak_in_flight_bytes,
                max_item_bytes: pipeline_metrics.max_item_bytes,
                oversized_admissions: pipeline_metrics.oversized_admissions,
                extracted_files: pipeline_metrics.extracted_files as u64,
                ingested_files: pipeline_metrics.ingested_files as u64,
                linked_facts_hits: pipeline_metrics.linked_facts_hits as u64,
                local_facts_hits: local_facts_hits as u64,
            }),
            persistence: Some(BuildPersistenceBreakdownView {
                bulk_paths_ms: populate.bulk_paths_ms,
                persist_files_ms: populate.persist_files_ms,
                fts_insert_ms: populate.fts_insert_ms,
                doc_fts_insert_ms: populate.doc_fts_insert_ms,
                persist_graph_ms: populate.persist_graph_ms,
                indexes_ms: populate.indexes_ms,
                seal_ms: populate.seal_ms,
                seal_projection_ms: populate.seal_projection_ms,
                seal_fts_ms: populate.seal_fts_ms,
                seal_snapshot_ms: populate.seal_snapshot_ms,
                seal_snapshot_logical_domains_ms: populate.seal_snapshot_logical_domains_ms,
                seal_snapshot_install_ms: populate.seal_snapshot_install_ms,
                encode_facts_ms: populate.encode_facts_ms,
                restore_payload_ms: populate.restore_payload_ms,
            }),
            linker: Some(BuildLinkerBreakdownView {
                index_ms: linker_timings.interner_ms
                    + linker_timings.namespace_ms
                    + linker_timings.inheritance_ms
                    + linker_timings.semantic_context_ms,
                value_flow_ms: linker_timings.value_flow_ms,
                resolve_ms: linker_timings.resolve_ms + linker_timings.framework_ms,
                merge_ms: linker_timings.merge_ms,
                total_ms: link_ms,
            }),
            framework_rule_diagnostics,
            cleanup_error: None,
        };
        streamed.session.finalize_and_close()?;
        if let Some(action) = test_hooks
            .as_ref()
            .and_then(|hooks| hooks.before_candidate_verify.as_ref())
        {
            action(&temporary);
        }
        let verifying = Instant::now();
        pipeline_session::verify_candidate_database(&temporary)?;
        report.verify_ms = Some(verifying.elapsed().as_secs_f64() * 1000.);
        if let Some(action) = test_hooks
            .as_ref()
            .and_then(|hooks| hooks.before_generation_lock.as_ref())
        {
            action(&output);
        }
        let publishing = Instant::now();
        publish_staged_generation(
            root,
            &output,
            &temporary,
            before_publish,
            started,
            &mut report,
        )?;
        report.publish_ms = Some(publishing.elapsed().as_secs_f64() * 1000.);
        report.elapsed_ms = Some(started.elapsed().as_secs_f64() * 1000.);
        Ok(report)
    })();
    let cleanup = cleanup_stage_dir(&stage, test_hooks.as_deref());
    match (result, cleanup) {
        (Err(err), Err(cleanup)) => {
            Err(err.context(format!("stage cleanup also failed: {cleanup:#}")))
        }
        (Err(err), Ok(())) => Err(err),
        (Ok(mut report), Err(err)) => {
            eprintln!("database published; stage cleanup failed: {err:#}");
            report.cleanup_error = Some(format!("{err:#}"));
            report.output = resolved_output.display().to_string();
            report.elapsed_ms = Some(started.elapsed().as_secs_f64() * 1000.0);
            Ok(report)
        }
        (Ok(mut report), Ok(())) => {
            report.output = resolved_output.display().to_string();
            report.elapsed_ms = Some(started.elapsed().as_secs_f64() * 1000.0);
            Ok(report)
        }
    }
}

/// Validated cold-build inputs and initial metadata scan shared with fast-path admission.
pub(super) struct PreparedColdScan {
    pub(super) root: PathBuf,
    pub(super) output: PathBuf,
    pub(super) adapter: Adapter,
    pub(super) scan: scanner::ColdScanResult,
    pub(super) dependencies: Arc<DependencyRegistry>,
    pub(super) scan_ms: f64,
    pub(super) started: Instant,
}

/// Validates target and adapter, then collects the initial cold-build candidate scan once.
pub(super) fn prepare_cold_scan(
    root: &Path,
    output: &Path,
    adapter_path: Option<&Path>,
) -> Result<PreparedColdScan> {
    let resolved_output = if output.as_os_str().is_empty() {
        resolve_code_db_path(root, None)
    } else {
        output.to_path_buf()
    };
    manage_publication_sidecars(&resolved_output, SidecarDisposition::Allow)?;
    validate_code_map_target(root, &resolved_output, adapter_path)?;
    let started = Instant::now();
    let root = canonical_root(root)?;
    let adapter = load_adapter_with_lint(&root, adapter_path)?;
    let resolved = adapter.modules.resolve();
    if !resolved.contains(SubsystemId::Code) && !resolved.contains(SubsystemId::Docs) {
        return Err(AcddError::new(
            ErrorCode::FeatureDisabled,
            "FEATURE_DISABLED: both 'code' and 'docs' modules are disabled",
        )
        .into());
    }
    config::check_root_scope(&root, adapter.limits.allow_broad_root)?;
    let scanning = Instant::now();
    let scan = scan_cold_candidates(&root, &adapter)?;
    let scan_ms = scanning.elapsed().as_secs_f64() * 1000.;
    let dependencies = Arc::new(DependencyRegistry::try_collect_with_paths(
        &root,
        Some(&adapter),
        &scan.dependency_manifests,
    )?);
    Ok(PreparedColdScan {
        root,
        output: resolved_output,
        adapter,
        scan,
        dependencies,
        scan_ms,
        started,
    })
}

/// Builds and publishes a sealed cold index for the workspace.
pub fn build(root: &Path, output: &Path, adapter_path: Option<&Path>) -> Result<BuildReportView> {
    atomic_build(prepare_cold_scan(root, output, adapter_path)?, None, None)
}

/// Builds a cold index with optional adapter selection, test hooks, and pre-publication guard.
pub fn build_with_selection_and_guard(
    root: &Path,
    output: &Path,
    adapter_path: Option<&Path>,
    test_hooks: Option<Arc<PipelineTestHooks>>,
    before_publish: Option<&(dyn Fn() -> Result<()> + Sync)>,
) -> Result<BuildReportView> {
    atomic_build(
        prepare_cold_scan(root, output, adapter_path)?,
        test_hooks,
        before_publish,
    )
}

fn map_framework_rule_diagnostic(
    diag: crate::languages::manifests::RuleCoverageDiagnostic,
) -> acdd_core::ports::code_client::FrameworkRuleDiagnosticView {
    use crate::languages::manifests::{RuleCoverageCode, RuleDomain, RuleIdentity};
    use acdd_core::ports::code_client::{FrameworkRuleDiagnosticView, FrameworkRuleIdentityView};
    let rule_domain = match diag.rule_domain {
        RuleDomain::ClassHierarchyReceivers => "class_hierarchy_receivers",
        RuleDomain::DiCalls => "di_calls",
        RuleDomain::RouteCalls => "route_calls",
        RuleDomain::RouteDecorators => "route_decorators",
        RuleDomain::SemanticRules => "semantic_rules",
    };
    let code = match diag.code {
        RuleCoverageCode::EligibleRuleIdentityRemoved => "eligible_rule_identity_removed",
    };
    FrameworkRuleDiagnosticView {
        framework: diag.framework,
        workspace: diag.workspace,
        language: diag.language,
        rule_domain: rule_domain.to_owned(),
        code: code.to_owned(),
        removed_eligible_rule_identities: diag
            .removed_eligible_rule_identities
            .into_iter()
            .map(|id| match id {
                RuleIdentity::ClassHierarchy { bases } => {
                    FrameworkRuleIdentityView::ClassHierarchy { bases }
                }
                RuleIdentity::Route { callee, method } => {
                    FrameworkRuleIdentityView::Route { callee, method }
                }
                RuleIdentity::DependencyInjection { callee } => {
                    FrameworkRuleIdentityView::DependencyInjection { callee }
                }
                RuleIdentity::Semantic { id } => FrameworkRuleIdentityView::Semantic { id },
                RuleIdentity::ExportedEntrypoint { name } => {
                    FrameworkRuleIdentityView::ExportedEntrypoint { name }
                }
                RuleIdentity::TestDriver { pattern } => {
                    FrameworkRuleIdentityView::TestDriver { pattern }
                }
            })
            .collect(),
    }
}

fn check_configured_state_db_collision(
    root: &Path,
    base: &Path,
    output: &Path,
    output_abs: &Path,
    adapter_path: Option<&Path>,
) -> Result<()> {
    let state_adapter =
        if adapter_path.is_some() || root.join(acdd_core::config::ACDD_CONFIG_FILE).exists() {
            Some(load_adapter_with_lint(root, adapter_path))
        } else if base != root && base.join(acdd_core::config::ACDD_CONFIG_FILE).exists() {
            Some(load_adapter_with_lint(base, None))
        } else {
            None
        };
    let state_db_path = match state_adapter {
        Some(Ok(adapter)) => resolve_state_db_path(base, &adapter),
        Some(Err(error)) => {
            bail!(
                "TASK_DATABASE_COLLISION: Cannot validate configured state_db because acdd.yaml is invalid ({error}). Refusing code map output '{}'.",
                output.display()
            );
        }
        None => resolve_state_db_path(base, &Adapter::default()),
    };
    if acdd_core::fs::path_identity::same_filesystem_path(output_abs, &state_db_path)
        || (base != root
            && !Path::new(&state_db_path).is_absolute()
            && acdd_core::fs::path_identity::same_filesystem_path(
                output_abs,
                &root.join(&state_db_path),
            ))
    {
        bail!(
            "TASK_DATABASE_COLLISION: Refusing to use configured state database '{}' as code map output. The code map database must be separate (default: '.acdd/code-map.sqlite').",
            output.display()
        );
    }
    Ok(())
}

fn check_existing_code_map_target(output: &Path, output_abs: &Path) -> Result<()> {
    let meta = match fs::symlink_metadata(output_abs) {
        Ok(meta) => meta,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(err) => bail!(
            "cannot access code map target '{}': {err}",
            output.display()
        ),
    };
    if !meta.is_file() {
        bail!(
            "code map target must be a regular file: '{}'",
            output.display()
        );
    }
    if meta.len() == 0 {
        return Ok(());
    }
    let header = db_reader::validate_database_header(output_abs);
    if let Err(error) = &header {
        if error
            .downcast_ref::<std::io::Error>()
            .is_some_and(|error| error.kind() != std::io::ErrorKind::UnexpectedEof)
        {
            bail!(
                "TASK_DATABASE_COLLISION: Cannot read database at '{}' ({error}). Refusing to overwrite potentially active task database.",
                output.display()
            );
        }
        return Ok(());
    }
    let is_task_db = pipeline_session::is_task_database(output_abs).map_err(|err| {
        anyhow::anyhow!(
            "TASK_DATABASE_COLLISION: Cannot inspect SQLite database schema at '{}' ({}). Refusing to overwrite potentially active task database.",
            output.display(),
            err
        )
    })?;
    if is_task_db {
        bail!(
            "TASK_DATABASE_COLLISION: Refusing to overwrite task database at '{}' with code map index. The target database contains active task tracking tables. The code map database must be separate (default: '.acdd/code-map.sqlite').",
            output.display()
        );
    }
    Ok(())
}

fn check_reserved_target_filename(output: &Path, output_abs: &Path) -> Result<()> {
    let norm_output = acdd_core::fs::normalize_path(output_abs);
    let file_name_lower = norm_output
        .file_name()
        .and_then(|f| f.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase();
    if is_reserved_state_or_task_filename(&file_name_lower) {
        bail!(
            "TASK_DATABASE_COLLISION: Refusing to use task/state database path '{}' as code map output. The code map database must be separate (default: '.acdd/code-map.sqlite').",
            output.display()
        );
    }
    Ok(())
}

/// Validates that a code map database output target does not point to or overwrite
/// a task tracking database.
pub fn validate_code_map_target(
    root: &Path,
    output: &Path,
    adapter_path: Option<&Path>,
) -> Result<()> {
    let output_abs = if output.is_absolute() {
        output.to_path_buf()
    } else {
        std::env::current_dir()
            .unwrap_or_else(|_| root.to_path_buf())
            .join(output)
    };
    check_reserved_target_filename(output, &output_abs)?;

    let base = acdd_core::git::primary_worktree_root(root).unwrap_or_else(|| root.to_path_buf());
    check_configured_state_db_collision(root, &base, output, &output_abs, adapter_path)?;
    check_existing_code_map_target(output, &output_abs)?;
    Ok(())
}

fn is_reserved_state_or_task_filename(file_name_lower: &str) -> bool {
    matches!(
        file_name_lower,
        "tasks.sqlite"
            | "tasks.db"
            | "tasks.sqlite3"
            | "state.sqlite"
            | "state.db"
            | "state.sqlite3"
    ) || file_name_lower.starts_with("tasks.sqlite")
        || file_name_lower.ends_with(".tasks.sqlite")
        || file_name_lower.starts_with("state.sqlite")
        || file_name_lower.ends_with(".state.sqlite")
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum SidecarDisposition {
    Reject,
    Allow,
    Remove,
}

fn manage_publication_sidecars(output: &Path, disposition: SidecarDisposition) -> Result<()> {
    for suffix in ["-wal", "-shm", "-journal"] {
        let mut name = output.as_os_str().to_owned();
        name.push(suffix);
        let sidecar = PathBuf::from(name);
        match fs::symlink_metadata(&sidecar) {
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
            Err(err) => {
                return Err(err).with_context(|| format!("inspect sidecar {}", sidecar.display()))
            }
            Ok(metadata) if metadata.is_file() && disposition == SidecarDisposition::Allow => {}
            Ok(metadata) if metadata.is_file() && disposition == SidecarDisposition::Remove => {
                fs::remove_file(&sidecar)
                    .with_context(|| format!("remove sidecar {}", sidecar.display()))?;
            }
            Ok(_) => bail!(
                "cannot replace database with existing sidecar {}",
                sidecar.display()
            ),
        }
    }
    Ok(())
}
