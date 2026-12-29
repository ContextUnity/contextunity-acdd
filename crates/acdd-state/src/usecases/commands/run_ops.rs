//! Run-level mutation handlers (`draft`, `sync`, `clear`).

use crate::context::slices::read_spec_readonly;
use crate::git_ops::commit::commit_paths_onto_head;
use crate::git_ops::worktree::{remove_worktree_and_branch, RepoWorktreeLayout};
use crate::machine::{
    evaluate_transition, MachineProfileInput, SyncInput, TransitionInput, TransitionOutcome,
};
use crate::observability::build_completed_run_digest;
use crate::store::traits::{exec_tx_with, StateBackend};
use crate::types::{
    ArchiveCleanupEntry, RunGraphSnapshot, RunRecord, RunTombstoneRecord, StoragePreconditions,
    TerminalStatus, ValidatedObservations, WorktreeLifecycle,
};
use crate::usecases::config::StateEngineConfig;
use crate::usecases::deps::collect_external_satisfied_deps;
use crate::usecases::dto::{ClearReq, ClearResp, DraftReq, DraftResp, SyncReq, SyncResp};
use crate::usecases::lifecycle::{
    apply_effective_isolation, build_tombstone_cleanup_manifest_from_snapshot, checkout_config,
    cleanup_tombstone, ensure_state_enabled, list_all_runs, list_all_tombstones,
    load_active_run_graph, parse_profile_from_run, primary_workspace_root, read_confined_utf8,
    resolve_active_run, resolve_source_checkout, to_machine_profile, validate_profile_fail_closed,
    with_repo_lock_and_maintenance,
};
use crate::workflow::inherit::resolve_workflow_for_rebind;
use crate::workflow::ResolvedWorkflow;
use acdd_core::config::{Adapter, SpecConfig, ACDD_DIR};
use acdd_core::contracts::ids::RunId;
use acdd_core::errors::{AcddError, ErrorCode};
use acdd_core::fs::confined_dir::ConfinedDir;
use acdd_core::ports::CompositeDomainProvider;
use acdd_core::spec::discovery::collections::parse_spec_at_relpath;
use std::path::Path;

use super::common::build_machine_spec_input;

pub(crate) fn handle_draft_dyn(
    config: &StateEngineConfig,
    backend: &dyn StateBackend,
    req: DraftReq,
) -> Result<DraftResp, AcddError> {
    ensure_state_enabled(config)?;
    let collections = acdd_core::spec::effective_spec_collections(&config.spec_collections);
    let primary = primary_workspace_root(config);
    let overlay = crate::usecases::overlay::BackendDraftOverlay(backend);
    acdd_core::spec::draft_spec(&primary, &collections, &req, &overlay)
}

pub(crate) fn handle_sync_dyn(
    config: &StateEngineConfig,
    backend: &dyn StateBackend,
    provider: &CompositeDomainProvider,
    req: SyncReq,
    source_override: Option<&Adapter>,
    clock: &dyn acdd_core::platform::clock::Clock,
) -> Result<SyncResp, AcddError> {
    with_repo_lock_and_maintenance(config, backend, |primary, layout| {
        sync_holding_repo_lock(
            config,
            backend,
            provider,
            (primary, layout),
            req,
            source_override,
            clock,
        )
    })
}

fn sync_holding_repo_lock(
    config: &StateEngineConfig,
    backend: &dyn StateBackend,
    provider: &CompositeDomainProvider,
    (primary, layout): (&Path, Option<&RepoWorktreeLayout>),
    req: SyncReq,
    source_override: Option<&Adapter>,
    clock: &dyn acdd_core::platform::clock::Clock,
) -> Result<SyncResp, AcddError> {
    let caller = resolve_source_checkout(primary, layout, &config.worktree, false)?;
    let loaded = load_active_run_graph(config, backend, req.run.as_deref(), None)?;
    let snapshot = loaded.snapshot;
    let current_resolved = loaded.profile;
    let current_machine = loaded.machine_profile;

    let spec_rel = snapshot
        .run
        .spec_path
        .clone()
        .unwrap_or_else(|| format!("{ACDD_DIR}/run/{}/spec.md", snapshot.run.run_id));
    let source = if snapshot.run.is_ephemeral {
        primary.to_path_buf()
    } else if let Some(path) = snapshot.run.worktree.as_deref() {
        resolve_source_checkout(primary, layout, Path::new(path), false)?
    } else {
        caller
    };
    let raw_spec = read_confined_utf8(&source, &spec_rel)?;
    let checkout = checkout_config(config, primary, &source, source_override)?;
    let collections = acdd_core::spec::effective_spec_collections(&checkout.spec_collections);
    let (_, doc) = parse_spec_at_relpath(&raw_spec, &spec_rel, &collections)?;

    let (new_machine_profile, new_profile_pair_owned, rebound_resolved) = if req.rebind_workflow {
        rebind_sync_workflow(
            config,
            provider,
            &snapshot.run,
            &current_resolved,
            &source,
            &checkout,
            &collections,
        )?
    } else {
        (None, None, None)
    };

    let effective_profile = rebound_resolved.as_ref().unwrap_or(&current_resolved);
    crate::validate::validate_spec_for_run(&checkout, backend, provider, &doc, effective_profile)?;

    let primary_str = primary.to_string_lossy().into_owned();
    let machine_spec =
        build_machine_spec_input(&doc, &primary_str, &snapshot.run.run_id, &checkout)?;
    let ext_deps = collect_external_satisfied_deps(&checkout, &snapshot)?;
    let obs = ValidatedObservations {
        external_satisfied_deps: ext_deps,
        external_deps_authoritative: true,
        now_utc: clock.now_utc_iso_ms(),
        ..ValidatedObservations::default()
    };

    let outcome = evaluate_transition(
        &snapshot,
        &current_machine,
        &obs,
        &TransitionInput::Sync(SyncInput {
            spec: machine_spec,
            new_profile: new_machine_profile,
            rebind_workflow: req.rebind_workflow,
        }),
    )?;
    let TransitionOutcome::Sync(sync_plan) = outcome else {
        unreachable!();
    };

    let rebound_base_commit = resolve_sync_rebind_base(&snapshot.run, &source, req.rebind_base)?;

    let added_nodes = sync_plan.added_nodes.len();
    let updated_nodes = sync_plan.transition.node_patches.len();
    let spec_digest = sync_plan.spec_digest.clone();
    let doc_id = doc.id.clone();

    exec_tx_with(backend, |tx| {
        let pair = new_profile_pair_owned
            .as_ref()
            .map(|(id, json)| (id.as_str(), json.as_str()));
        tx.apply_sync_plan(&snapshot.run.run_id, &sync_plan, pair)?;
        tx.update_run_spec_id(&snapshot.run.run_id, Some(doc_id.as_str()))?;
        if let Some(ref commit) = rebound_base_commit {
            tx.update_run_target_base_commit(&snapshot.run.run_id, commit)?;
        }
        Ok(())
    })?;

    if layout.is_some()
        && !snapshot.run.is_ephemeral
        && source.as_path() != primary
        && snapshot
            .run
            .branch
            .as_deref()
            .is_some_and(|br| is_managed_run_branch(&snapshot.run, br))
    {
        commit_paths_onto_head(
            &source,
            std::slice::from_ref(&spec_rel),
            &format!("chore(acdd): sync run spec {spec_rel}"),
        )?;
    }

    if let Some(ref rebound) = rebound_resolved {
        write_rebound_profile_mirror(primary, &snapshot.run.run_id, rebound);
    }

    Ok(SyncResp {
        run_id: snapshot.run.run_id,
        spec_digest,
        rebound_workflow: req.rebind_workflow,
        rebound_base: rebound_base_commit.is_some(),
        target_base_commit: rebound_base_commit,
        added_nodes,
        updated_nodes,
    })
}

fn resolve_sync_rebind_base(
    run: &RunRecord,
    source: &Path,
    rebind_base: bool,
) -> Result<Option<acdd_core::contracts::ids::CommitOid>, AcddError> {
    if !rebind_base {
        return Ok(None);
    }
    let target_base = run.target_base.as_deref().ok_or_else(|| {
        AcddError::new(
            ErrorCode::WorkflowSchemaInvalid,
            "cannot rebind target base: run has no target_base branch",
        )
    })?;
    Ok(Some(
        crate::git_ops::integrate::resolve_rebound_target_base(source, target_base)?,
    ))
}

type RebindWorkflowResult = (
    Option<MachineProfileInput>,
    Option<(String, String)>,
    Option<ResolvedWorkflow>,
);

fn rebind_sync_workflow(
    config: &StateEngineConfig,
    provider: &CompositeDomainProvider,
    run: &RunRecord,
    current_resolved: &ResolvedWorkflow,
    source: &Path,
    checkout: &StateEngineConfig,
    collections: &std::collections::BTreeMap<String, SpecConfig>,
) -> Result<RebindWorkflowResult, AcddError> {
    let mut refreshed = resolve_workflow_for_rebind(
        run.profile_id.as_str(),
        Some(source),
        Some(&config.modules),
        Some(&checkout.workflows_dirs),
    )?;
    apply_effective_isolation(
        &mut refreshed,
        run.isolation,
        current_resolved.git.worktrees,
    );
    validate_profile_fail_closed(config, &refreshed, provider, true)?;
    let m = to_machine_profile(&refreshed, Some(collections))?;
    let pair = (m.profile_id.as_str().to_owned(), m.profile_json.clone());
    Ok((Some(m), Some(pair), Some(refreshed)))
}

fn write_rebound_profile_mirror(primary: &Path, run_id: &RunId, rebound: &ResolvedWorkflow) {
    let Ok(resolved_yaml) = serde_yaml::to_string(rebound) else {
        return;
    };
    let rel = format!("{ACDD_DIR}/run/{run_id}/profile.resolved.yaml");
    // allow-discard: audit mirror is optional
    if let Ok(dir) = ConfinedDir::open(primary) {
        #[expect(clippy::let_underscore_must_use, reason = "write-only audit mirror")]
        let _ = dir.atomic_write(Path::new(&rel), resolved_yaml.as_bytes(), 0o600);
        // allow-discard: write-only audit mirror
    }
}

pub(crate) fn handle_clear_dyn(
    config: &StateEngineConfig,
    backend: &dyn StateBackend,
    req: ClearReq,
    clock: &dyn acdd_core::platform::clock::Clock,
) -> Result<ClearResp, AcddError> {
    with_repo_lock_and_maintenance(config, backend, |primary, layout| {
        clear_holding_repo_lock(config, backend, primary, layout, req, clock)
    })
}

fn clear_holding_repo_lock(
    config: &StateEngineConfig,
    backend: &dyn StateBackend,
    primary: &Path,
    layout: Option<&RepoWorktreeLayout>,
    req: ClearReq,
    clock: &dyn acdd_core::platform::clock::Clock,
) -> Result<ClearResp, AcddError> {
    if req.purge {
        return handle_clear_purge(backend, req.run.as_deref());
    }
    let run = resolve_active_run(config, backend, req.run.as_deref(), None)?;
    let snapshot = backend
        .load_run_graph(&run.run_id)?
        .ok_or_else(|| AcddError::new(ErrorCode::RunSelectorAmbiguous, "run missing"))?;

    let cleanup_manifest = build_clear_cleanup_manifest(&snapshot, primary, req.force);
    let mut cleaned_items = Vec::new();
    for entry in cleanup_manifest.iter().filter(|e| e.kind == "worktree") {
        remove_worktree_and_branch(
            primary,
            Some(Path::new(&entry.path_or_ref)),
            None,
            req.force,
        )?;
        cleaned_items.push(entry.path_or_ref.clone());
    }
    for entry in cleanup_manifest.iter().filter(|e| e.kind == "branch") {
        remove_worktree_and_branch(primary, None, Some(&entry.path_or_ref), req.force)?;
        cleaned_items.push(entry.path_or_ref.clone());
    }

    let remaining_manifest: Vec<ArchiveCleanupEntry> = cleanup_manifest
        .into_iter()
        .filter(|e| !matches!(e.kind.as_str(), "worktree" | "branch"))
        .collect();

    let spec_doc = read_spec_readonly(config, &snapshot.run);
    let closed_at = clock.now_utc_iso_ms();
    let tombstone_seed = RunTombstoneRecord {
        run_id: snapshot.run.run_id.clone(),
        run_name: snapshot.run.run_name.clone(),
        collection: snapshot.run.collection.clone(),
        workspace: snapshot.run.workspace.clone(),
        spec_id: spec_doc
            .as_ref()
            .map(|d| acdd_core::contracts::ids::SpecId::new(&d.id))
            .transpose()?,
        title: spec_doc
            .as_ref()
            .map(|d| d.title.clone())
            .unwrap_or_else(|| snapshot.run.run_name.as_str().to_owned()),
        profile_id: snapshot.run.profile_id.clone(),
        is_ephemeral: snapshot.run.is_ephemeral,
        generation: snapshot.run.generation,
        terminal_status: TerminalStatus::Cleared,
        target_base: snapshot.run.target_base.clone(),
        target_base_commit: snapshot.run.target_base_commit.clone(),
        archive_path: None,
        closed_commit: None,
        cleanup_pending: true,
        cleanup_manifest: remaining_manifest,
        summary_json: "{}".to_owned(),
        metrics_json: "{}".to_owned(),
        closed_at,
    };

    let (_, summary_json, metrics_json) =
        build_completed_run_digest(&snapshot, &tombstone_seed, None)?;
    let summary_json = attach_cancellation_reason(summary_json, req.reason.as_deref());
    let tombstone = RunTombstoneRecord {
        summary_json,
        metrics_json,
        ..tombstone_seed
    };

    let preconditions = StoragePreconditions {
        expected_run_generation: snapshot.run.generation,
        expected_node_versions: Vec::new(),
        expected_claim_revision: None,
        expected_contract_revision: None,
        expected_worker_id: None,
        required_predecessor_trees: Vec::new(),
    };

    exec_tx_with(backend, |tx| {
        tx.archive_and_prune_run(&preconditions, &tombstone)
    })?;

    cleaned_items.extend(cleanup_tombstone(config, backend, &tombstone, layout)?);
    let final_tombstone = backend
        .load_tombstone(&tombstone.run_id)?
        .unwrap_or(tombstone);
    Ok(ClearResp {
        tombstone: final_tombstone,
        cleaned_items,
    })
}

fn build_clear_cleanup_manifest(
    snapshot: &RunGraphSnapshot,
    primary: &Path,
    force: bool,
) -> Vec<ArchiveCleanupEntry> {
    let mut manifest = build_tombstone_cleanup_manifest_from_snapshot(snapshot, primary);
    manifest.retain(|entry| entry.kind != "spec_file");
    if let Some(run_br) = snapshot.run.branch.as_deref() {
        if is_managed_run_branch(&snapshot.run, run_br)
            && snapshot.run.target_base.as_deref() != Some(run_br)
            && !manifest
                .iter()
                .any(|e| e.kind == "branch" && e.path_or_ref == run_br)
        {
            manifest.push(ArchiveCleanupEntry {
                kind: "branch".to_owned(),
                path_or_ref: run_br.to_owned(),
                workspace: None,
                force,
            });
        }
    }
    if snapshot.run.is_ephemeral {
        manifest.push(ArchiveCleanupEntry {
            kind: "spec_file".to_owned(),
            path_or_ref: format!("{ACDD_DIR}/run/{}/spec.md", snapshot.run.run_id),
            workspace: None,
            force: false,
        });
    }
    manifest
}

#[derive(serde::Serialize)]
struct ClearSummaryWithReason<'a> {
    #[serde(flatten)]
    summary: crate::observability::digest::RunTombstoneSummary,
    cancellation_reason: &'a str,
}

fn attach_cancellation_reason(summary_json: String, reason: Option<&str>) -> String {
    let Some(reason) = reason else {
        return summary_json;
    };
    let Ok(summary) =
        serde_json::from_str::<crate::observability::digest::RunTombstoneSummary>(&summary_json)
    else {
        return summary_json;
    };
    serde_json::to_string(&ClearSummaryWithReason {
        summary,
        cancellation_reason: reason,
    })
    .unwrap_or(summary_json)
}

fn handle_clear_purge(
    backend: &dyn StateBackend,
    selector: Option<&str>,
) -> Result<ClearResp, AcddError> {
    let sel = selector
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| {
            AcddError::new(
                ErrorCode::RunSelectorAmbiguous,
                "acdd clear --purge requires an explicit run ID, run name, or spec ID selector",
            )
        })?;
    if let Some(active) = list_all_runs(backend, None)?.into_iter().find(|r| {
        r.run_id.as_str() == sel
            || r.run_name.as_str() == sel
            || r.spec_id.as_ref().map(|s| s.as_str()) == Some(sel)
    }) {
        return Err(AcddError::new(
            ErrorCode::BackendConflict,
            format!(
                "cannot purge active run '{}'; clear it first without --purge",
                active.run_id
            ),
        ));
    }
    let matches: Vec<_> = list_all_tombstones(backend)?
        .into_iter()
        .filter(|t| {
            t.run_id.as_str() == sel
                || t.run_name.as_str() == sel
                || t.spec_id.as_ref().map(|s| s.as_str()) == Some(sel)
        })
        .collect();
    if matches.is_empty() {
        return Err(AcddError::new(
            ErrorCode::RunSelectorAmbiguous,
            format!("no tombstone matches selector '{sel}'"),
        ));
    }
    let cleared: Vec<_> = matches
        .iter()
        .filter(|t| t.terminal_status == TerminalStatus::Cleared)
        .cloned()
        .collect();
    if cleared.is_empty() {
        let first = &matches[0];
        return Err(AcddError::new(
            ErrorCode::BackendConflict,
            format!(
                "cannot purge tombstone '{}' with terminal_status '{:?}'; only cleared tombstones can be purged",
                first.run_id, first.terminal_status
            ),
        ));
    }
    if cleared.len() > 1 {
        let ids: Vec<_> = cleared.iter().map(|t| t.run_id.as_str()).collect();
        return Err(AcddError::new(
            ErrorCode::RunSelectorAmbiguous,
            format!(
                "selector '{sel}' matches {} cleared tombstones ({}); pass exact run_id",
                cleared.len(),
                ids.join(", ")
            ),
        ));
    }
    let tombstone = cleared.into_iter().next().expect("checked len == 1");
    exec_tx_with(backend, |tx| tx.purge_cleared_tombstone(&tombstone.run_id))?;
    Ok(ClearResp {
        cleaned_items: vec![format!("tombstone:{}", tombstone.run_id)],
        tombstone,
    })
}

/// Return `true` only when `branch` is an ACDD-managed `run/<run_name>` branch for a `worktrees: managed` run.
fn is_managed_run_branch(run: &RunRecord, branch: &str) -> bool {
    parse_profile_from_run(run).is_ok_and(|p| p.git.worktrees == WorktreeLifecycle::Managed)
        && branch == format!("run/{}", run.run_name)
}
