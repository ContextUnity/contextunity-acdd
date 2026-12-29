//! Repository lock acquisition, repo-layout resolution, and worktree layout snapshots.

use super::profile_gate::ensure_state_enabled;
use super::workspace::primary_workspace_root;
use crate::git_ops::worktree::{resolve_repo_layout, RepoWorktreeLayout};
use crate::store::traits::StateBackend;
use crate::usecases::config::StateEngineConfig;
use acdd_core::contracts::limits::sqlite::STATE_BUSY_TIMEOUT_MS;
use acdd_core::errors::{AcddError, ErrorCode};
use acdd_core::git::git_common_dir;
use acdd_core::platform::lock::{acquire_ranked, FileLockGuard, LockRank};
use std::path::Path;
use std::time::Duration;

/// Execute `f` while holding `repo.lock` (if inside a Git repository) after verifying
/// `modules.state` is enabled, then drop `repo.lock` BEFORE invoking
/// `StateBackend::after_commit_maintenance()`.
pub(crate) fn with_repo_lock_and_maintenance<T>(
    config: &StateEngineConfig,
    backend: &dyn StateBackend,
    f: impl FnOnce(&Path, Option<&RepoWorktreeLayout>) -> Result<T, AcddError>,
) -> Result<T, AcddError> {
    ensure_state_enabled(config)?;
    with_repo_lock_and_maintenance_unchecked(config, backend, f)
}

/// Variant of [`with_repo_lock_and_maintenance`] for callers that already ran feature/input checks.
pub(crate) fn with_repo_lock_and_maintenance_unchecked<T>(
    config: &StateEngineConfig,
    backend: &dyn StateBackend,
    f: impl FnOnce(&Path, Option<&RepoWorktreeLayout>) -> Result<T, AcddError>,
) -> Result<T, AcddError> {
    let primary = primary_workspace_root(config);
    let layout = resolve_repo_layout_optional(&primary)?;
    let lock_guard = acquire_repo_lock(layout.as_ref())?;

    let result = f(&primary, layout.as_ref());
    // Release repo.lock BEFORE after_commit_maintenance acquires backup.lock!
    drop(lock_guard);

    backend.after_commit_maintenance()?;
    result
}

/// Resolve Git common-dir/worktree layout when `path` resides in a Git repository.
pub fn resolve_repo_layout_optional(path: &Path) -> Result<Option<RepoWorktreeLayout>, AcddError> {
    if !path.exists() {
        return Ok(None);
    }
    if path.join(".git").exists() || git_common_dir(path).is_ok() {
        resolve_repo_layout(path).map(Some)
    } else {
        Ok(None)
    }
}

/// Acquire `<git_common_dir>/acdd/repo.lock` before any mutating Git or SQLite operation.
///
/// Callers MUST drop the returned guard BEFORE invoking `StateBackend::after_commit_maintenance()`
/// so `repo.lock` -> `backup.lock` lock nesting never occurs.
pub fn acquire_repo_lock(
    layout: Option<&RepoWorktreeLayout>,
) -> Result<Option<FileLockGuard>, AcddError> {
    let Some(l) = layout else {
        return Ok(None);
    };
    acquire_ranked(
        LockRank::Repo,
        &l.repo_lock_path,
        Duration::from_millis(STATE_BUSY_TIMEOUT_MS),
        Duration::from_millis(25),
    )
    .map(Some)
    .map_err(|err| {
        AcddError::new(
            ErrorCode::BackendConflict,
            format!(
                "failed to acquire repo.lock '{}': {err}",
                l.repo_lock_path.display()
            ),
        )
    })
}

pub(in crate::usecases) fn snapshot_worktree_layout(
    config: &StateEngineConfig,
    locked: Option<&RepoWorktreeLayout>,
    worktree: &Path,
) -> Result<RepoWorktreeLayout, AcddError> {
    let layout = resolve_repo_layout(worktree)?;
    if layout.target_worktree == worktree
        && (locked.is_some_and(|primary| primary.git_common_dir == layout.git_common_dir)
            || config
                .linked_workspaces
                .values()
                .any(|root| git_common_dir(root).is_ok_and(|dir| dir == layout.git_common_dir)))
    {
        return Ok(layout);
    }
    Err(AcddError::new(
        ErrorCode::ExternalGitDrift,
        format!(
            "snapshot worktree '{}' is outside the owning repositories",
            worktree.display()
        ),
    ))
}
