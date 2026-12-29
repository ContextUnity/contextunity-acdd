//! Workspace root resolution, path policies, checkout config, and node worktree resolution.

use super::specs::compute_archive_relpath;
use crate::git_ops::worktree::{canonicalize_macos_var, resolve_repo_layout, RepoWorktreeLayout};
use crate::store::traits::StateReader;
use crate::types::{
    ClaimOutcome, GateNodeRecord, IsolationMode, ListRunsReq, RunGraphSnapshot, RunRecord,
    RunStatus,
};
use crate::usecases::config::StateEngineConfig;
use acdd_core::config::{
    load_adapter, Adapter, ACDD_CONFIG_FILE, DEFAULT_CODE_DB, DEFAULT_STATE_DB,
};
use acdd_core::errors::{AcddError, ErrorCode};
use acdd_core::path_policy::WorkspacePathPolicy;
use std::path::{Path, PathBuf};

/// Determine the canonical primary workspace root for `config`.
pub fn primary_workspace_root(config: &StateEngineConfig) -> PathBuf {
    if let Some(primary) = acdd_core::git::primary_worktree_root(&config.workspace_root) {
        return canonicalize_macos_var(&primary);
    }
    canonicalize_macos_var(&config.workspace_root)
}

fn relativize_db_path(
    raw: &Path,
    primary: &Path,
    workspace_root: &Path,
    default_rel: &str,
) -> String {
    if raw.is_relative() {
        return acdd_core::path_policy::normalize_rel_path(&raw.to_string_lossy())
            .unwrap_or_else(|| default_rel.to_owned());
    }
    let canon = canonicalize_macos_var(raw);
    let canon_ws = canonicalize_macos_var(workspace_root);
    canon
        .strip_prefix(primary)
        .or_else(|_| canon.strip_prefix(&canon_ws))
        .or_else(|_| raw.strip_prefix(primary))
        .or_else(|_| raw.strip_prefix(workspace_root))
        .ok()
        .and_then(|rel| acdd_core::path_policy::normalize_rel_path(&rel.to_string_lossy()))
        .unwrap_or_else(|| default_rel.to_owned())
}

fn push_run_managed_paths(config: &StateEngineConfig, run: &RunRecord, managed: &mut Vec<String>) {
    if let Some(ref sp) = run.spec_path {
        managed.push(sp.clone());
        // allow-discard: skip archive path when collection invalid
        if let Ok(archive_rel) = compute_archive_relpath(config, run.collection.as_deref(), sp) {
            managed.push(archive_rel);
        }
    }
}

/// Build [`WorkspacePathPolicy`] scoped to `current_run` and `target_worktree`.
///
fn collect_shared_checkout_managed_paths(
    config: &StateEngineConfig,
    reader: &dyn StateReader,
    current_run: Option<&RunRecord>,
    target_canon: Option<&Path>,
    managed: &mut Vec<String>,
) -> Result<(), AcddError> {
    let mut offset = 0usize;
    loop {
        let page = reader.list_runs(&ListRunsReq {
            workspace: None,
            status: Some(RunStatus::Active),
            include_tombstones: false,
            limit: 100,
            offset,
            generation: None,
        })?;
        for run in &page.runs {
            let same_run = current_run.is_some_and(|cur| cur.run_id == run.run_id);
            let same_checkout = target_canon.is_none_or(|target| {
                let run_checkout = run.worktree.as_deref().unwrap_or(&run.workspace);
                canonicalize_macos_var(Path::new(run_checkout)) == target
            });
            if same_run || same_checkout {
                push_run_managed_paths(config, run, managed);
            }
        }
        offset += page.runs.len();
        if offset >= page.total_runs || page.runs.is_empty() {
            break;
        }
    }
    Ok(())
}

/// Build a `WorkspacePathPolicy` from config and active-run managed paths.
///
/// When `current_run` has [`IsolationMode::Worktree`] and `target_worktree` is not the primary
/// checkout, `managed` is computed directly from `current_run` with zero SQLite `list_runs`
/// queries. Shared checkouts (`in_place`, `target_worktree == primary`, or `current_run == None`)
/// scan active runs so sibling specs on the same checkout stay excluded from `candidate_tree`.
pub fn build_path_policy(
    config: &StateEngineConfig,
    reader: &dyn StateReader,
    extra_managed: &[String],
    current_run: Option<&RunRecord>,
    target_worktree: Option<&Path>,
) -> Result<WorkspacePathPolicy, AcddError> {
    let primary = primary_workspace_root(config);
    let target_canon = target_worktree.map(canonicalize_macos_var);
    let mut managed: Vec<String> = extra_managed.to_vec();
    let fast_isolated = current_run.filter(|run| {
        run.isolation == IsolationMode::Worktree
            && target_canon
                .as_ref()
                .is_some_and(|target| *target != primary)
    });
    if let Some(run) = fast_isolated {
        push_run_managed_paths(config, run, &mut managed);
    } else {
        collect_shared_checkout_managed_paths(
            config,
            reader,
            current_run,
            target_canon.as_deref(),
            &mut managed,
        )?;
    }

    let (state_db_abs, _) = config.resolved_state_db_path();
    let state_db_rel = relativize_db_path(
        &state_db_abs,
        &primary,
        &config.workspace_root,
        DEFAULT_STATE_DB,
    );

    let code_db_rel = config
        .code_db_path
        .as_ref()
        .map(|p| relativize_db_path(p, &primary, &config.workspace_root, DEFAULT_CODE_DB))
        .unwrap_or_else(|| DEFAULT_CODE_DB.to_owned());

    Ok(
        WorkspacePathPolicy::new(managed, state_db_rel, code_db_rel).with_snapshot_limits(
            config.max_snapshot_file_bytes,
            config.allowed_binary_extensions.clone(),
        ),
    )
}

/// Resolve an owned source checkout root for spec/profile IO while keeping state DB anchored on `primary`.
/// When `explicit` is true, non-existent destinations are returned normalized for managed worktree creation
/// once symlink/confinement checks succeed; existing paths must be owned Git worktree roots.
pub fn resolve_source_checkout(
    primary: &Path,
    layout: Option<&RepoWorktreeLayout>,
    candidate: &Path,
    explicit: bool,
) -> Result<PathBuf, AcddError> {
    let abs_raw = if candidate.is_absolute() {
        candidate.to_path_buf()
    } else {
        primary.join(candidate)
    };
    let drift = |msg: String| AcddError::new(ErrorCode::ExternalGitDrift, msg);
    acdd_core::fs::confined_dirs::check_git_entry_no_symlinks(&abs_raw)
        .map_err(|err| drift(err.to_string()))?;
    let canon = canonicalize_macos_var(&abs_raw);
    if !canon.exists() && explicit && layout.is_some() {
        return Ok(canon);
    }
    if !canon.is_dir() {
        return Err(drift(format!(
            "checkout path '{}' is not a directory",
            canon.display()
        )));
    }
    let Some(layout) = layout else {
        return Ok(canon);
    };
    let resolved = resolve_repo_layout(&canon)?;
    if resolved.primary_worktree != layout.primary_worktree {
        return Err(drift(format!(
            "worktree path '{}' is not owned by this repository",
            canon.display()
        )));
    }
    if resolved.target_worktree != canon {
        return Err(drift(format!(
            "checkout path '{}' is not a git worktree root",
            canon.display()
        )));
    }
    Ok(canon)
}

/// Overlay checkout-local `acdd.yaml` bindings onto `config` while preserving primary DB routing.
pub fn checkout_config(
    config: &StateEngineConfig,
    primary: &Path,
    source: &Path,
    source_override: Option<&Adapter>,
) -> Result<StateEngineConfig, AcddError> {
    let source = canonicalize_macos_var(source);
    let primary_canon = canonicalize_macos_var(primary);
    let mut checkout = config.clone();
    checkout.worktree = source.clone();
    let apply_adapter = |target: &mut StateEngineConfig,
                         adapter: &Adapter|
     -> Result<(), AcddError> {
        target.spec_collections = adapter.specs.clone();
        target.workflows_dirs = adapter.workflows_dirs.clone();
        for lw in &adapter.linked_workspaces {
            target
                .linked_workspaces
                .insert(lw.name.clone(), lw.path.clone());
        }
        target.modules = adapter.modules.clone();
        target.response_policy = adapter.response.clone();
        target.retain_traces = adapter.retain_traces;
        target.max_snapshot_file_bytes = adapter.limits.max_snapshot_file_bytes;
        target.allowed_binary_extensions = adapter.limits.normalized_allowed_binary_extensions()?;
        Ok(())
    };
    if let Some(ad) = source_override {
        apply_adapter(&mut checkout, ad)?;
        return Ok(checkout);
    }
    if source == primary_canon {
        return Ok(checkout);
    }
    if source.join(ACDD_CONFIG_FILE).is_file() || primary_canon.join(ACDD_CONFIG_FILE).is_file() {
        let adapter = load_adapter(&source, None).map_err(|err| {
            AcddError::new(
                ErrorCode::ConfigMigrationRequired,
                format!(
                    "failed to load {ACDD_CONFIG_FILE} from '{}': {err}",
                    source.display()
                ),
            )
        })?;
        apply_adapter(&mut checkout, &adapter)?;
    }
    Ok(checkout)
}

/// Resolve the effective worktree directory for a node, canonicalizing macOS `/var` aliases.
pub fn resolve_node_worktree(
    config: &StateEngineConfig,
    run: &RunRecord,
    node: &GateNodeRecord,
    override_wt: Option<&Path>,
) -> PathBuf {
    if let Some(wt) = override_wt {
        return canonicalize_macos_var(wt);
    }
    if let Some(ref wt) = node.worktree {
        return canonicalize_macos_var(Path::new(wt));
    }
    if let Some(ref wt) = run.worktree {
        return canonicalize_macos_var(Path::new(wt));
    }
    canonicalize_macos_var(&config.worktree)
}

/// Resolve the canonical bound worktree for an actively claimed node, rejecting any explicit
/// `override_wt` that conflicts with the active claim or task-bound checkout before any scope
/// admission, trace publication, or freshness observation.
pub fn resolve_bound_node_worktree(
    config: &StateEngineConfig,
    snapshot: &RunGraphSnapshot,
    node: &GateNodeRecord,
    override_wt: Option<&Path>,
) -> Result<PathBuf, AcddError> {
    let bound_str = snapshot
        .claims
        .iter()
        .rev()
        .find(|c| {
            c.node_id == node.node_id
                && c.outcome == ClaimOutcome::Active
                && !c.worktree.trim().is_empty()
        })
        .map(|c| c.worktree.as_str())
        .or_else(|| {
            crate::machine::graph::find_shard_root(snapshot, node)
                .and_then(|t| crate::machine::gate::membrane::task_bound_worktree(snapshot, t))
        })
        .or_else(|| {
            node.worktree
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
        })
        .or_else(|| {
            snapshot
                .run
                .worktree
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
        });

    let bound = bound_str.map(|wt| canonicalize_macos_var(Path::new(wt)));
    if let Some(wt) = override_wt {
        let override_canon = canonicalize_macos_var(wt);
        if let Some(ref expected) = bound {
            if &override_canon != expected {
                return Err(AcddError::new(
                    ErrorCode::ExternalGitDrift,
                    format!(
                        "worktree override '{}' conflicts with bound worktree '{}' for node '{}'",
                        override_canon.display(),
                        expected.display(),
                        node.node_id
                    ),
                ));
            }
        }
        return Ok(override_canon);
    }
    Ok(bound.unwrap_or_else(|| resolve_node_worktree(config, &snapshot.run, node, None)))
}
