//! Zero-create read-only resolution of active runs, claims, and path policy straight from `state.sqlite`.

use crate::store::traits::StateReader;
use crate::store::{StateStoreFactory, StateStoreUrl};
use crate::types::{ActiveWorkerClaim, RunGraphSnapshot, RunRecord, RunStatus};
use crate::usecases::config::StateEngineConfig;
use crate::usecases::lifecycle::{build_path_policy, list_all_runs, resolve_active_run};
use acdd_core::contracts::ids::WorkerId;
use acdd_core::errors::AcddError;
use acdd_core::path_policy::WorkspacePathPolicy;
use std::collections::BTreeMap;
use std::path::Path;

fn readonly_reader_if_file(state_db: &Path) -> Option<Box<dyn StateReader>> {
    if !std::fs::symlink_metadata(state_db).is_ok_and(|m| m.file_type().is_file()) {
        return None;
    }
    // allow-discard: optional zero-create read-only lookup falls back when reader cannot open
    StateStoreFactory::open_reader(StateStoreUrl::Sqlite(state_db.to_path_buf())).ok()
}

fn resolve_active_run_with_reader(
    reader: &dyn StateReader,
    worktree: &Path,
) -> Result<Option<RunRecord>, AcddError> {
    let wt_canon = acdd_core::fs::path_identity::canonicalize_macos_var(worktree);
    let wt_canon_str = wt_canon.to_string_lossy();
    let wt_raw_str = worktree.to_string_lossy();
    match reader.resolve_active_run_by_worktree(&wt_canon_str)? {
        Some(r) => Ok(Some(r)),
        None if wt_raw_str != wt_canon_str => reader.resolve_active_run_by_worktree(&wt_raw_str),
        None => Ok(None),
    }
}

/// Resolve the active run bound to `worktree` using a zero-create read-only `state.sqlite` reader.
pub fn resolve_active_run_for_worktree_readonly(
    state_db: &Path,
    worktree: &Path,
) -> Result<Option<RunRecord>, AcddError> {
    let Some(reader) = readonly_reader_if_file(state_db) else {
        return Ok(None);
    };
    resolve_active_run_with_reader(reader.as_ref(), worktree)
}

/// Resolve the active run and its graph snapshot bound to `worktree` in read-only mode.
pub fn resolve_active_run_graph_for_worktree_readonly(
    state_db: &Path,
    worktree: &Path,
) -> Result<Option<(RunRecord, RunGraphSnapshot)>, AcddError> {
    let Some(reader) = readonly_reader_if_file(state_db) else {
        return Ok(None);
    };
    let Some(run) = resolve_active_run_with_reader(reader.as_ref(), worktree)? else {
        return Ok(None);
    };
    Ok(reader
        .load_run_graph(&run.run_id)?
        .map(|graph| (run, graph)))
}

/// Query active in-progress gate claims for `worker_id` in zero-create read-only mode.
pub fn active_worker_claims_readonly(
    state_db: &Path,
    worker_id: &WorkerId,
) -> Result<Vec<ActiveWorkerClaim>, AcddError> {
    let reader = StateStoreFactory::open_reader(StateStoreUrl::Sqlite(state_db.to_path_buf()))?;
    reader.active_worker_claims(worker_id)
}

/// Resolve an active run matching `run_selector` in zero-create read-only mode.
pub fn resolve_active_run_readonly(
    config: &StateEngineConfig,
    run_selector: &str,
) -> Result<RunRecord, AcddError> {
    let (state_db, _) = config.resolved_state_db_path();
    let reader = StateStoreFactory::open_reader(StateStoreUrl::Sqlite(state_db))?;
    resolve_active_run(config, reader.as_ref(), Some(run_selector), None)
}

/// List all active runs from `state_db` in zero-create read-only mode.
pub fn list_active_runs_readonly(state_db: &Path) -> Result<Vec<RunRecord>, AcddError> {
    let reader = StateStoreFactory::open_reader(StateStoreUrl::Sqlite(state_db.to_path_buf()))?;
    list_all_runs(reader.as_ref(), Some(RunStatus::Active))
}

/// Build the canonical [`WorkspacePathPolicy`] in zero-create read-only mode.
pub fn build_path_policy_readonly(
    config: &StateEngineConfig,
    extra_protected: &[String],
    run: Option<&RunRecord>,
    worktree: Option<&Path>,
) -> Result<WorkspacePathPolicy, AcddError> {
    let (state_db, _) = config.resolved_state_db_path();
    let reader = StateStoreFactory::open_reader(StateStoreUrl::Sqlite(state_db))?;
    build_path_policy(config, reader.as_ref(), extra_protected, run, worktree)
}

/// Query maximum recorded spec numbers for `(collection, prefix)` pairs from `state_db` read-only.
pub fn max_spec_numbers_readonly(
    state_db: &Path,
    keys: &[(String, String)],
) -> BTreeMap<(String, String), u32> {
    let Some(reader) = readonly_reader_if_file(state_db) else {
        return BTreeMap::new();
    };
    // allow-discard: fall back to file-only spec numbering
    reader.max_spec_numbers(keys).unwrap_or_default()
}
