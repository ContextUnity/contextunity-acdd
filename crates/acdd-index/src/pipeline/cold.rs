use super::cold_extraction::run_cold_pipeline;
use super::component_graph::components;
use super::hooks::PipelineTestHooks;
use super::runtime::ColdPipelineInputs;
use super::shared::{BuildMode, NONCE};
use crate::scanner::load_adapter_with_lint;
use crate::{
    ast,
    db::{
        cache,
        facade::pipeline_facade,
        reader as db_reader,
        writer::{
            self as db_writer,
            cache::{self as extraction_cache, ExtractionCache},
            pipeline_session,
        },
    },
    languages::dependency_registry::DependencyRegistry,
    linker, scanner,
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
use serde_json::{json, Value};
use std::{
    fs::{self, OpenOptions},
    path::{Path, PathBuf},
    sync::{atomic::Ordering, Arc},
    time::Instant,
};

/// Scans build candidates: code-enabled builds also collect dependency manifests, while
/// docs-only builds stream candidates without them.
fn scan_cold_candidates(root: &Path, adapter: &Adapter) -> Result<scanner::ColdScanResult> {
    if adapter.modules.is_subsystem_enabled(SubsystemId::Code) {
        return Ok(scanner::collect_for_build(root, adapter)?);
    }
    let mut candidates = Vec::new();
    let scan = scanner::stream_for_build(root, adapter, |candidate| {
        candidates.push(candidate);
        Ok(())
    })?;
    Ok(scanner::ColdScanResult {
        candidates,
        dependency_manifests: Vec::new(),
        report: scan,
    })
}

fn prepare_stage_dir(root: &Path, output: &Path) -> Result<(PathBuf, PathBuf)> {
    validate_code_map_target(root, output)?;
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
    let parent = parent.canonicalize()?;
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
    report: &mut Value,
) -> Result<()> {
    let _generation_lock = cache::exclusive_lock(output)?;
    let _idle_readers_guard = crate::db::reader::idle::release_idle_readers(output)?;
    validate_code_map_target(root, output)?;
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
    fs::rename(temporary, output)?;
    if let Err(err) = crate::db::facade::overlay::prune_stale_overlays_locked(root) {
        eprintln!("stale overlay pruning skipped after primary build: {err:#}");
    }
    let receipt = cache::publish_verified(
        output,
        root,
        report["output_root"]
            .as_str()
            .context("missing output root")?,
    );
    report["verification_cache"] = json!(match receipt {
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
fn atomic_build(
    root: &Path,
    output: &Path,
    adapter: &Adapter,
    extraction_cache: Arc<ExtractionCache>,
    test_hooks: Option<Arc<PipelineTestHooks>>,
    before_publish: Option<&(dyn Fn() -> Result<()> + Sync)>,
) -> Result<Value> {
    let scanning = Instant::now();
    let scanner::ColdScanResult {
        candidates,
        dependency_manifests,
        report: scan,
    } = scan_cold_candidates(root, adapter)?;
    let scan_ms = scanning.elapsed().as_secs_f64() * 1000.;
    let dependencies = Arc::new(DependencyRegistry::try_collect_with_paths(
        root,
        Some(adapter),
        &dependency_manifests,
    )?);
    let memory_budget = test_hooks
        .as_ref()
        .and_then(|hooks| hooks.memory_budget_override)
        .map_or_else(|| resolve_memory_budget_bytes(&adapter.limits), Ok)?;
    let (output, stage) = prepare_stage_dir(root, output)?;
    let temporary = stage.join("generation.sqlite");
    let payload_spool_path = stage.join("payloads.bin");
    let result: Result<Value> = (|| {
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
        let linked_facts = Arc::new(db_reader::LinkedLocalFactsIndex::load(
            &adapter.linked_workspaces,
            candidates.iter().map(|c| c.path.as_str()),
            &dependency_manifests,
            memory_budget / 4,
        ));
        let (mut streamed, pipeline_metrics) = run_cold_pipeline(ColdPipelineInputs {
            root,
            payload_spool_path: &payload_spool_path,
            adapter,
            dependencies: Arc::clone(&dependencies),
            extraction_cache: Arc::clone(&extraction_cache),
            linked_facts,
            effective_ruleset_hash: Arc::<str>::from(extraction_cache::effective_ruleset_hash(
                &adapter.digest,
                dependencies.digest(),
            )),
            session,
            budget_bytes: memory_budget,
            candidates,
            scan,
            scan_ms,
            test_hooks: test_hooks.clone(),
        })?;
        let extract_wall_ms = extract_wall_start.elapsed().as_secs_f64() * 1000.;
        let extract_cpu_ms = extract_cpu_start
            .zip(acdd_core::platform::sys::process_cpu_time_ms())
            .map(|(start, end)| (end - start).max(0.0));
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

        let linking = Instant::now();
        let graph = linker::link_compact_catalog_with_registry(
            &streamed.catalog,
            Some(root),
            &dependencies,
        );
        let link_ms = linking.elapsed().as_secs_f64() * 1000.;
        // Linker worker caches have been dropped; reclaim glibc arenas before SQLite persistence.
        acdd_core::platform::sys::trim_allocator();

        let facts = streamed.catalog.into_files();
        let staged_disk_bytes = fs::metadata(&payload_spool_path)?.len();

        let mut report = pipeline_facade::populate_owned_session(
            &mut streamed.session,
            db_writer::PopulateOwnedParams {
                root,
                adapter,
                entries: &streamed.entries,
                facts,
                graph: &graph,
                build_inputs: db_writer::BuildInputs {
                    manifest_digest: dependencies.digest(),
                    memory_budget,
                    schema_ready: true,
                },
                staged_payloads: &mut streamed.staged_payloads,
                payload_spool_path: Some(&payload_spool_path),
            },
        )?;
        report["link_ms"] = json!(link_ms);
        report["staged_disk_bytes"] = json!(staged_disk_bytes);
        report["linking_facts_mode"] = json!("symbol-catalog");
        report["preencoded_facts_ms"] = json!(0.0);
        report["memory_budget_bytes"] = json!(memory_budget);
        report["scanned_files"] = json!(pipeline_metrics.scanned_files);
        report["scanned_bytes"] = json!(pipeline_metrics.scanned_bytes);
        report["scan_ms"] = json!(pipeline_metrics.scan_ms);
        report["extract_ms"] = json!(pipeline_metrics.extraction_ms);
        report["extract_wall_ms"] = json!(extract_wall_ms);
        if let Some(cpu_ms) = extract_cpu_ms {
            report["extract_cpu_ms"] = json!(cpu_ms);
        }
        report["components_ms"] = json!(components_ms);
        report["pipeline"] = json!({
            "budget_bytes": pipeline_metrics.budget_bytes,
            "peak_in_flight_bytes": pipeline_metrics.peak_in_flight_bytes,
            "max_item_bytes": pipeline_metrics.max_item_bytes,
            "oversized_admissions": pipeline_metrics.oversized_admissions,
            "extracted_files": pipeline_metrics.extracted_files,
            "ingested_files": pipeline_metrics.ingested_files,
            "extraction_cache_hits": pipeline_metrics.extraction_cache_hits,
            "linked_facts_hits": pipeline_metrics.linked_facts_hits,
        });
        report["sqlite_ingest_ms"] = json!(pipeline_metrics.sqlite_ingest_ms);
        report["framework_rule_diagnostics"] = json!(dependencies.framework_rule_diagnostics(
            streamed
                .entries
                .iter()
                .map(|file| (file.path.as_str(), file.language.as_str()))
        ));
        streamed.session.finalize_and_close()?;
        if let Some(action) = test_hooks
            .as_ref()
            .and_then(|hooks| hooks.before_candidate_verify.as_ref())
        {
            action(&temporary);
        }
        let verifying = Instant::now();
        pipeline_session::verify_candidate_database(&temporary)?;
        report["verify_ms"] = json!(verifying.elapsed().as_secs_f64() * 1000.);
        if let Some(action) = test_hooks
            .as_ref()
            .and_then(|hooks| hooks.before_generation_lock.as_ref())
        {
            action(&output);
        }
        publish_staged_generation(root, &output, &temporary, before_publish, &mut report)?;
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
            report["cleanup_error"] = json!(format!("{err:#}"));
            report["build_mode"] = json!(BuildMode::Cold.as_str());
            Ok(report)
        }
        (Ok(mut report), Ok(())) => {
            report["build_mode"] = json!(BuildMode::Cold.as_str());
            Ok(report)
        }
    }
}

/// Builds and publishes a sealed index for the workspace.
pub fn build(root: &Path, output: &Path, adapter_path: Option<&Path>) -> Result<Value> {
    build_inner(root, output, adapter_path, None, None, None)
}

/// Builds index with optional adapter selection, cache dir, test hooks, and pre-publication guard.
pub fn build_with_selection_and_guard(
    root: &Path,
    output: &Path,
    adapter_path: Option<&Path>,
    cache_dir: Option<&Path>,
    test_hooks: Option<Arc<PipelineTestHooks>>,
    before_publish: Option<&(dyn Fn() -> Result<()> + Sync)>,
) -> Result<Value> {
    build_inner(
        root,
        output,
        adapter_path,
        cache_dir,
        test_hooks,
        before_publish,
    )
}

pub(super) fn build_inner(
    root: &Path,
    output: &Path,
    adapter_path: Option<&Path>,
    cache_dir: Option<&Path>,
    test_hooks: Option<Arc<PipelineTestHooks>>,
    before_publish: Option<&(dyn Fn() -> Result<()> + Sync)>,
) -> Result<Value> {
    let cache_dir_opt = cache_dir.map(Path::to_path_buf).or_else(|| {
        test_hooks
            .as_ref()
            .and_then(|hooks| hooks.cache_dir_override.clone())
            .or_else(|| {
                extraction_cache::default_cache_root()
                    .map(|path| acdd_core::fs::workspace_paths::resolve_workspace_path(root, &path))
            })
    });
    build_inner_with_cache(
        root,
        output,
        adapter_path,
        Arc::new(ExtractionCache::new(cache_dir_opt)),
        test_hooks,
        before_publish,
    )
}

/// Builds index overriding default extraction cache directory.
pub fn build_with_cache_dir(
    root: &Path,
    output: &Path,
    adapter_path: Option<&Path>,
    cache_dir: &Path,
) -> Result<Value> {
    build_inner(root, output, adapter_path, Some(cache_dir), None, None)
}

fn build_inner_with_cache(
    root: &Path,
    output: &Path,
    adapter_path: Option<&Path>,
    extraction_cache: Arc<ExtractionCache>,
    test_hooks: Option<Arc<PipelineTestHooks>>,
    before_publish: Option<&(dyn Fn() -> Result<()> + Sync)>,
) -> Result<Value> {
    let resolved_output = if output.as_os_str().is_empty() {
        resolve_code_db_path(root, None)
    } else {
        output.to_path_buf()
    };
    let output = resolved_output.as_path();
    manage_publication_sidecars(output, SidecarDisposition::Allow)?;
    validate_code_map_target(root, output)?;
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
    let mut report = atomic_build(
        &root,
        output,
        &adapter,
        extraction_cache,
        test_hooks,
        before_publish,
    )?;
    report["elapsed_ms"] = json!(started.elapsed().as_secs_f64() * 1000.0);
    report["output"] = json!(output);
    Ok(report)
}

fn check_legacy_tasks_db_collision(
    candidate_root: &Path,
    base: &Path,
    output: &Path,
    output_abs: &Path,
) -> Result<()> {
    let cfg_path = candidate_root.join(acdd_core::config::ACDD_CONFIG_FILE);
    if !cfg_path.is_file() {
        return Ok(());
    }
    let Ok(raw) = acdd_core::fs::confined_io::read_confined_utf8(
        candidate_root,
        Path::new(acdd_core::config::ACDD_CONFIG_FILE),
    ) else {
        return Ok(());
    };
    let Ok(yaml) = serde_yaml::from_str::<serde_yaml::Value>(&raw) else {
        return Ok(());
    };
    let Some(legacy_tasks_db) = yaml.get("tasks_db").and_then(|v| v.as_str()) else {
        return Ok(());
    };
    let task_db_path = if Path::new(legacy_tasks_db).is_absolute() {
        PathBuf::from(legacy_tasks_db)
    } else {
        base.join(legacy_tasks_db)
    };
    if acdd_core::fs::path_identity::same_filesystem_path(output_abs, &task_db_path) {
        bail!(
            "TASK_DATABASE_COLLISION: Refusing to use configured tasks database '{}' as code map output. The code map database must be separate (default: '.acdd/code-map.sqlite').",
            output.display()
        );
    }
    Ok(())
}

fn check_configured_state_db_collision(
    root: &Path,
    base: &Path,
    output: &Path,
    output_abs: &Path,
) -> Result<()> {
    let state_adapter = if root.join(acdd_core::config::ACDD_CONFIG_FILE).exists() {
        Some(load_adapter_with_lint(root, None))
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

/// Validates that a code map database output target does not point to or overwrite
/// a task tracking database.
pub fn validate_code_map_target(root: &Path, output: &Path) -> Result<()> {
    let output_abs = if output.is_absolute() {
        output.to_path_buf()
    } else {
        std::env::current_dir()
            .unwrap_or_else(|_| root.to_path_buf())
            .join(output)
    };
    let norm_output = acdd_core::fs::normalize_path(&output_abs);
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

    let base = acdd_core::git::primary_worktree_root(root).unwrap_or_else(|| root.to_path_buf());
    for candidate_root in [root, base.as_path()] {
        check_legacy_tasks_db_collision(candidate_root, &base, output, &output_abs)?;
    }
    check_configured_state_db_collision(root, &base, output, &output_abs)?;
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
