use super::delta_frontiers::DeltaAdmission;
use super::delta_hydration::DeltaHydrationAndLink;
use super::hooks::PipelineTestHooks;
use super::shared::BuildMode;
use crate::models::SourceSnapshotMismatch;
use crate::scanner;
use crate::store::{
    cache,
    writer::{delta_persist, pipeline_session},
};
use anyhow::Result;
use serde_json::json;
use std::{path::Path, time::Instant};

fn try_recover_delta_receipt(
    db: &Path,
    root: &Path,
    expected: &str,
    admitted_identity: &cache::Identity,
    test_hooks: Option<&PipelineTestHooks>,
) -> Result<()> {
    let after = cache::identity(db)?;
    if after == *admitted_identity {
        return cache::matches_with_reason(db, root, expected, &after);
    }
    cache::matches_with_reason(db, root, expected, admitted_identity)?;
    pipeline_session::verify_rollback_receipt(db, expected)?;
    if let Some(hook) = test_hooks.and_then(|hooks| hooks.during_delta_verification.as_ref()) {
        hook(db);
    }
    let stable = cache::identity(db)?;
    anyhow::ensure!(
        after == stable,
        "database changed during rollback verification ({})",
        after.describe_diff(&stable)
    );
    if let Some(hook) = test_hooks.and_then(|hooks| hooks.before_delta_receipt_publish.as_ref()) {
        hook(db);
    }
    anyhow::ensure!(
        stable.publish(db, root, expected)?,
        "rollback receipt publication refused"
    );
    Ok(())
}

fn recover_delta_receipt_on_failure(
    db: &Path,
    root: &Path,
    expected: &str,
    admitted_identity: &cache::Identity,
    test_hooks: Option<&PipelineTestHooks>,
) {
    let Err(recovery_error) =
        try_recover_delta_receipt(db, root, expected, admitted_identity, test_hooks)
    else {
        return;
    };
    if let Err(invalidation_error) = cache::invalidate_checked(db) {
        eprintln!(
            "delta receipt invalidation failed for {}: {invalidation_error:#}",
            db.display()
        );
    }
    eprintln!(
        "delta receipt recovery failed for {}: {recovery_error:#}",
        db.display()
    );
}

/// Committed delta report paired with generation-bound counts and receipt publication status.
pub(super) struct DeltaExecution {
    pub(super) report: acdd_core::ports::code_client::DeltaReport,
    pub(super) output_root: String,
    pub(super) files: u64,
    pub(super) counts: (u64, u64, u64),
    pub(super) verification_cache: bool,
}

pub(super) fn persist_and_report_delta(
    admission: DeltaAdmission,
    hydration: DeltaHydrationAndLink,
    db: &Path,
    started: Instant,
    test_hooks: Option<&PipelineTestHooks>,
) -> Result<DeltaExecution> {
    let DeltaAdmission {
        root,
        adapter,
        dependencies,
        scan,
        inventory,
        previous: _,
        modified,
        scan_ms,
        generation_lock,
        idle_readers_guard: _idle_readers_guard,
        admitted,
        admitted_identity,
        expected,
    } = admission;

    let DeltaHydrationAndLink {
        facts,
        graph,
        affected,
        replace_files,
        loaded_fact_files,
        extract_ms,
        hydrate_ms,
        link_ms,
    } = hydration;

    drop(admitted);

    if let Some(hook) = test_hooks.and_then(|hooks| hooks.before_delta_persist.as_ref()) {
        hook(db);
    }

    // Only a receipt matching the admitted generation may be recovered after
    // SQLite has rolled back and closed its writer.
    let trusted_receipt = match cache::matches_with_reason(db, &root, &expected, &admitted_identity)
    {
        Ok(()) => true,
        Err(reason) => {
            eprintln!(
                "delta receipt is not trusted for {}: {reason:#}",
                db.display()
            );
            false
        }
    };

    let persist_result = delta_persist::persist_delta(
        delta_persist::DeltaPersistenceInputs {
            db,
            root: &root,
            expected: &expected,
            admitted_identity: admitted_identity.clone(),
            entries: &scan.entries,
            skipped: &scan.skipped,
            affected: &affected,
            replace_files: &replace_files,
            facts: &facts,
            graph: &graph,
            manifest_digest: dependencies.digest(),
        },
        |persist_ms, seal_ms, verify_ms, _| {
            let mut latest = scanner::scan_reusing(&root, &adapter, &scan.entries)?;
            let classifier = super::shared::file_role_classifier(&adapter, &dependencies);
            for skip in &mut latest.skipped {
                skip.role = classifier.classify(&skip.path);
            }
            if latest.entries != scan.entries || latest.skipped != scan.skipped {
                return Err(SourceSnapshotMismatch(format!(
                    "workspace changed during delta; transaction rolled back (scan={scan_ms:.0}ms extract={extract_ms:.0}ms hydrate={hydrate_ms:.0}ms link={link_ms:.0}ms persist={persist_ms:.0}ms seal={seal_ms:.0}ms verify={verify_ms:.0}ms)"
                ))
                .into());
            }
            Ok(())
        },
    );
    let persist_result = match persist_result {
        Ok(result) => result,
        Err(error) => {
            if let Some(hook) = test_hooks.and_then(|hooks| hooks.after_delta_failure.as_ref()) {
                hook(db);
            }
            if trusted_receipt {
                recover_delta_receipt_on_failure(
                    db,
                    &root,
                    &expected,
                    &admitted_identity,
                    test_hooks,
                );
            }
            return Err(error);
        }
    };

    if let Err(err) = crate::store::facade::overlay::prune_stale_overlays_locked(&root, db) {
        eprintln!("stale overlay pruning skipped after primary delta: {err:#}");
    }
    let elapsed_ms = started.elapsed().as_secs_f64() * 1000.;
    let reparsed_files = modified
        .iter()
        .filter(|p| inventory.contains_key(p.as_str()))
        .count() as u64;
    let report = json!({
        "files": scan.files,
        "changed_files": modified.len(),
        "affected_owners": affected.len(),
        "reparsed_files": reparsed_files,
        "loaded_fact_files": loaded_fact_files,
        "rewritten_files": persist_result.rewritten_files,
        "verification_cache": persist_result.verification_cache,
        "output_root": persist_result.output_root,
        "build_mode": BuildMode::IncrementalDelta.as_str(),
        "scan_ms": scan_ms,
        "extract_ms": extract_ms,
        "hydrate_ms": hydrate_ms,
        "link_ms": link_ms,
        "persist_ms": persist_result.persist_ms,
        "delete_ms": persist_result.delete_ms,
        "files_ms": persist_result.files_ms,
        "graph_ms": persist_result.graph_ms,
        "aggregate_ms": persist_result.aggregate_ms,
        "seal_ms": persist_result.seal_ms,
        "verify_ms": persist_result.verify_ms,
        "commit_ms": persist_result.commit_ms,
        "elapsed_ms": elapsed_ms,
    });
    if let Err(err) = crate::store::metrics::emit_metrics_from_report(
        &root,
        BuildMode::IncrementalDelta.as_str(),
        &report,
    ) {
        eprintln!(
            "codemap metrics publication failed for {}: {err:#}",
            root.display()
        );
    }
    drop(_idle_readers_guard);
    drop(generation_lock);
    if let Some(hook) = test_hooks.and_then(|hooks| hooks.after_delta_lock_release.as_ref()) {
        hook(db);
    }
    let _ = dependencies;
    let output_root = persist_result.output_root;
    let files = scan.files as u64;
    Ok(DeltaExecution {
        report: acdd_core::ports::code_client::DeltaReport::IncrementalDelta {
            output_root: output_root.clone(),
            files: Some(files),
            changed_files: modified.len() as u64,
            affected_owners: affected.len() as u64,
            reparsed_files: Some(reparsed_files),
            loaded_fact_files: Some(loaded_fact_files as u64),
            rewritten_files: Some(persist_result.rewritten_files as u64),
        },
        output_root,
        files,
        counts: (
            persist_result.nodes,
            persist_result.edges,
            persist_result.doc_sections,
        ),
        verification_cache: persist_result.verification_cache,
    })
}
