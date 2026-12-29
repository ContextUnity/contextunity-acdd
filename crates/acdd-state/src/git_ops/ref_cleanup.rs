//! Cross-repository locking and `refs/acdd/*` ref cleanup.

use super::exec::{run_git_checked, run_git_stdout};
use super::task_snapshot::{parse_canonical_revision, validate_snapshot_label};
use super::worktree::{resolve_repo_layout, RepoWorktreeLayout};
use acdd_core::contracts::ids::RunId;
use acdd_core::errors::{AcddError, ErrorCode};
use acdd_core::platform::lock::{acquire_exclusive_bounded, FileLockGuard};
use std::collections::BTreeSet;
use std::path::PathBuf;

/// Delete `refs/acdd/{runs,snapshots,keep}/<run_id>/*` across primary and linked workspaces.
pub fn cleanup_run_refs<'a>(
    locked: Option<&'a RepoWorktreeLayout>,
    workspaces: impl IntoIterator<Item = &'a PathBuf>,
    run_id: &RunId,
) -> Result<Vec<String>, AcddError> {
    cleanup_refs(locked, workspaces, run_id, None)
}

pub(crate) fn try_lock_secondary_repo(
    locked: Option<&RepoWorktreeLayout>,
    target: &RepoWorktreeLayout,
) -> Result<Option<FileLockGuard>, AcddError> {
    if locked.is_some_and(|primary| primary.git_common_dir == target.git_common_dir) {
        return Ok(None);
    }
    acquire_exclusive_bounded(
        &target.repo_lock_path,
        acdd_core::contracts::limits::locks::SECONDARY_REPO_LOCK_TIMEOUT,
        acdd_core::contracts::limits::locks::SECONDARY_REPO_LOCK_POLL,
    )
    .map(Some)
    .map_err(|err| {
        let timed_out = err.kind() == std::io::ErrorKind::TimedOut;
        let msg = if timed_out {
            format!(
                "repository lock is busy: '{}'",
                target.repo_lock_path.display()
            )
        } else {
            err.to_string()
        };
        AcddError::new(ErrorCode::BackendConflict, msg)
    })
}

fn has_matching_ref_prefix(
    layout: &RepoWorktreeLayout,
    prefixes: &[String],
) -> Result<bool, AcddError> {
    if prefixes.is_empty() {
        return Ok(false);
    }
    let mut args = vec!["for-each-ref", "--count=1", "--format=%(refname)"];
    args.extend(prefixes.iter().map(String::as_str));
    let out = run_git_stdout(
        &layout.primary_worktree,
        &args,
        None,
        ErrorCode::ExternalGitDrift,
    )?;
    Ok(!out.trim().is_empty())
}

fn cleanup_refs<'a>(
    locked: Option<&'a RepoWorktreeLayout>,
    workspaces: impl IntoIterator<Item = &'a PathBuf>,
    run_id: &RunId,
    snapshot: Option<String>,
) -> Result<Vec<String>, AcddError> {
    let prefixes = match &snapshot {
        Some(prefix) => vec![prefix.clone()],
        None => ["runs", "snapshots", "keep"]
            .map(|kind| format!("refs/acdd/{kind}/{run_id}/"))
            .to_vec(),
    };
    let repos = lock_cleanup_repos(locked, workspaces, &prefixes, None)?;
    cleanup_locked_refs(&repos, run_id, snapshot, None, None, None)
}

pub(crate) fn lock_cleanup_repos<'a>(
    locked: Option<&'a RepoWorktreeLayout>,
    workspaces: impl IntoIterator<Item = &'a PathBuf>,
    prefixes: &[String],
    active_target: Option<&RepoWorktreeLayout>,
) -> Result<Vec<(RepoWorktreeLayout, Option<FileLockGuard>)>, AcddError> {
    let mut seen_common_dirs = BTreeSet::new();
    let mut candidates = Vec::new();
    for ws in locked
        .map(|layout| &layout.primary_worktree)
        .into_iter()
        .chain(workspaces)
    {
        if !locked.is_some_and(|primary| primary.primary_worktree == *ws)
            && ws.is_dir()
            && ws
                .join(".git")
                .symlink_metadata()
                .is_err_and(|err| err.kind() == std::io::ErrorKind::NotFound)
            && acdd_core::git::git_common_dir(ws).is_err()
        {
            continue;
        }
        let layout = resolve_repo_layout(ws)?;
        if !seen_common_dirs.insert(layout.git_common_dir.clone()) {
            continue;
        }
        let skip_precheck = locked
            .is_some_and(|primary| primary.git_common_dir == layout.git_common_dir)
            || active_target.is_some_and(|target| target.git_common_dir == layout.git_common_dir);
        if !skip_precheck && !has_matching_ref_prefix(&layout, prefixes)? {
            continue;
        }
        candidates.push(layout);
    }
    // Canonical lock order by git_common_dir prevents multi-repo LockRank::Repo deadlocks.
    sort_cleanup_candidates(&mut candidates);
    let mut repos = Vec::with_capacity(candidates.len());
    for layout in candidates {
        let guard = try_lock_secondary_repo(locked, &layout)?;
        repos.push((layout, guard));
    }
    Ok(repos)
}

fn sort_cleanup_candidates(candidates: &mut [RepoWorktreeLayout]) {
    candidates.sort_by(|a, b| a.git_common_dir.cmp(&b.git_common_dir));
}

pub(crate) fn cleanup_locked_refs(
    repos: &[(RepoWorktreeLayout, Option<FileLockGuard>)],
    run_id: &RunId,
    snapshot: Option<String>,
    exact: Option<&str>,
    suffix: Option<&str>,
    older_than: Option<i64>,
) -> Result<Vec<String>, AcddError> {
    let mut deleted = Vec::new();
    let prefixes = match snapshot {
        Some(prefix) => vec![prefix],
        None => ["runs", "snapshots", "keep"]
            .map(|kind| format!("refs/acdd/{kind}/{run_id}/"))
            .to_vec(),
    };
    let mut args = vec![
        "for-each-ref",
        "--format=%(refname)%09%(committerdate:unix)%09%(objectname)",
    ];
    args.extend(prefixes.iter().map(String::as_str));
    for (layout, _) in repos {
        let listed = run_git_stdout(
            &layout.primary_worktree,
            &args,
            None,
            ErrorCode::ExternalGitDrift,
        )?;
        let names: Vec<(String, String)> = listed.lines().filter_map(|line| {
            let mut fields = line.split('\t'); let (name, ts, oid) = (fields.next()?, fields.next()?, fields.next()?);
            let valid_shape = name.strip_prefix("refs/acdd/snapshots/").is_none_or(|tail| { let mut parts = tail.split('/'); matches!((parts.next(), parts.next(), parts.next(), parts.next()), (Some(k), Some(lbl), Some(r), None) if if k == "_adhoc" { validate_snapshot_label(lbl).is_ok() && parse_canonical_revision(r, "").is_some() } else { r == "pre" || parse_canonical_revision(r, "").is_some() }) });
            (exact.is_none_or(|r| name == r) && valid_shape && suffix.is_none_or(|s| name.ends_with(s) && name.rsplit('/').next() == s.strip_prefix('/')) && older_than.is_none_or(|c| ts.parse::<i64>().ok().filter(|ts| *ts > 0).is_some_and(|ts| ts < c))).then(|| (name.to_owned(), oid.to_owned()))
        }).collect();
        if names.is_empty() {
            continue;
        }
        let batch: String = names
            .iter()
            .map(|(r, oid)| format!("delete {r} {oid}\n"))
            .collect();
        run_git_checked(
            &layout.primary_worktree,
            &["update-ref", "--no-deref", "--stdin"],
            None,
            Some(batch.as_bytes()),
            ErrorCode::ExternalGitDrift,
        )?;
        deleted.extend(names.into_iter().map(|(name, _)| name));
    }
    Ok(deleted)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cleanup_candidates_sort_by_git_common_dir() {
        let mk = |name: &str| RepoWorktreeLayout {
            primary_worktree: PathBuf::from(name),
            git_common_dir: PathBuf::from(format!("/{name}/.git")),
            target_worktree: PathBuf::from(name),
            acdd_common_dir: PathBuf::from(format!("/{name}/.git/acdd")),
            repo_lock_path: PathBuf::from(format!("/{name}/.git/acdd/repo.lock")),
            backup_lock_path: PathBuf::from(format!("/{name}/.git/acdd/backup.lock")),
            traces_lock_path: PathBuf::from(format!("/{name}/.git/acdd/traces.lock")),
            state_bak_path: PathBuf::from(format!("/{name}/.git/acdd/state.bak.sqlite")),
        };
        let mut items = vec![mk("z-repo"), mk("a-repo"), mk("m-repo")];
        sort_cleanup_candidates(&mut items);
        let order: Vec<_> = items
            .iter()
            .map(|l| l.git_common_dir.to_string_lossy().into_owned())
            .collect();
        assert_eq!(order, vec!["/a-repo/.git", "/m-repo/.git", "/z-repo/.git"]);
    }
}
