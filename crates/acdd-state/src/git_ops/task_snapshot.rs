//! Task snapshot refs under `refs/acdd/snapshots/` and their confined restore.

use super::candidates::guard_candidate_path;
use super::exec::{run_git_checked, run_git_stdout};
use super::snapshot::current_scope_tree;
use super::temp_index::{remove_confined_file, snapshot_path_error, TemporaryGitIndex};
use acdd_core::contracts::ids::{RunId, TaskRef, TreeOid};
use acdd_core::errors::{AcddError, ErrorCode};
use acdd_core::fs::confined_dir::ConfinedDir;
use acdd_core::fs::confined_io::checked_child;
use acdd_core::path_policy::{
    is_under_dir_case_insensitive, normalize_rel_path, WorkspacePathPolicy,
};
use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};

pub(crate) fn snapshot_prefix(run: &RunId, task: Option<&TaskRef>) -> String {
    let mut prefix = format!("refs/acdd/snapshots/{run}/");
    if let Some(task) = task {
        prefix.push_str(&format!("{task}/"));
    }
    prefix
}

pub(crate) fn validate_snapshot_label(raw: &str) -> Result<(), AcddError> {
    ((1..=64).contains(&raw.len())
        && raw != "_adhoc"
        && !raw.starts_with('.')
        && !raw.ends_with('.')
        && !raw.ends_with(".lock")
        && !raw.contains("..")
        && raw
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'.' | b'_' | b'-')))
    .then_some(())
    .ok_or_else(|| {
        AcddError::new(
            ErrorCode::WorkflowSchemaInvalid,
            format!("invalid snapshot name '{raw}'"),
        )
    })
}

pub(crate) fn list_snapshot_refs(
    worktree: &Path,
    prefix: &str,
) -> Result<Vec<(String, i64)>, AcddError> {
    Ok(run_git_stdout(
        worktree,
        &[
            "for-each-ref",
            "--format=%(refname)%09%(committerdate:unix)",
            prefix,
        ],
        None,
        ErrorCode::ExternalGitDrift,
    )?
    .lines()
    .filter(|line| !line.is_empty())
    .map(|line| {
        let (name, ts) = line.split_once('\t').unwrap_or((line, "0"));
        (name.to_owned(), ts.parse().unwrap_or(0))
    })
    .collect())
}

pub(crate) fn parse_canonical_revision(name: &str, prefix: &str) -> Option<u32> {
    let rest = name.strip_prefix(prefix)?;
    let num = rest.strip_prefix('r')?;
    num.parse::<u32>().ok().filter(|v| v.to_string() == num)
}

pub(crate) fn save_task_snapshot(
    worktree: &Path,
    reference: &str,
    tree: &TreeOid,
    create_only: bool,
) -> Result<(), AcddError> {
    let code = ErrorCode::ExternalGitDrift;
    let commit = run_git_stdout(
        worktree,
        &[
            "-c",
            "user.name=acdd-agent",
            "-c",
            "user.email=acdd@contextunity.local",
            "commit-tree",
            tree.as_str(),
            "--no-gpg-sign",
            "-m",
            reference,
        ],
        None,
        code,
    )?;
    let zero = "0".repeat(commit.trim().len());
    let args = if create_only {
        vec!["update-ref", "--no-deref", reference, &commit, &zero]
    } else {
        vec!["update-ref", "--no-deref", reference, &commit]
    };
    run_git_checked(worktree, &args, None, None, code).map(|_| ())
}

pub(crate) fn restore_task_snapshot(
    worktree: &Path,
    prefix: &str,
    revision: Option<u32>,
    scope: Option<&[String]>,
    policy: &WorkspacePathPolicy,
) -> Result<String, AcddError> {
    let code = ErrorCode::ExternalGitDrift;
    let reference = if let Some(rev) = revision {
        format!("{prefix}r{rev}")
    } else {
        list_snapshot_refs(worktree, prefix)?
            .into_iter()
            .filter_map(|(name, _)| parse_canonical_revision(&name, prefix).map(|r| (r, name)))
            .max_by_key(|(rev, _)| *rev)
            .map(|(_, name)| name)
            .unwrap_or_default()
    };
    if reference.is_empty() {
        return Err(AcddError::new(
            code,
            format!("no snapshot ref found under {prefix}"),
        ));
    }
    let wt = acdd_core::git::GitWorktree::new(worktree);
    let tree = wt
        .resolve_tree(&reference)
        .map_err(|e| AcddError::new(code, e.to_string()))?;
    restore_worktree_to_tree(worktree, &tree, scope, policy)?;
    Ok(reference)
}

/// Restore `worktree` paths (optionally restricted to `scope`) to their exact content and mode
/// in `tree`, deleting only paths that the raw tree diff proves absent from `tree`.
pub(crate) fn restore_worktree_to_tree(
    worktree: &Path,
    tree: &TreeOid,
    scope: Option<&[String]>,
    policy: &WorkspacePathPolicy,
) -> Result<(), AcddError> {
    let code = ErrorCode::ExternalGitDrift;
    let current = current_scope_tree(worktree, scope, policy)?;
    if &current == tree {
        return Ok(());
    }
    let wt = acdd_core::git::GitWorktree::new(worktree);
    let diff = wt
        .diff_z(
            current.as_str(),
            tree.as_str(),
            &["-r", "--no-renames", "--raw"],
        )
        .map_err(|e| AcddError::new(code, e.to_string()))?;
    let (index, backup_dir) = TemporaryGitIndex::create_temp(worktree)?;
    index.read_tree(tree.as_str())?;
    let mut plan = SnapshotRestorePlan::default();
    let mut records = diff.split(|b| *b == 0).filter(|record| !record.is_empty());
    while let Some(header) = records.next() {
        let raw = records
            .next()
            .and_then(|p| std::str::from_utf8(p).ok())
            .ok_or_else(|| AcddError::new(code, "snapshot path must be UTF-8"))?;
        stage_snapshot_restore_entry(
            worktree,
            scope,
            policy,
            backup_dir.path(),
            header,
            raw,
            &mut plan,
        )?;
    }
    let result = if plan.writes.is_empty() {
        Ok(())
    } else {
        let args = ["checkout-index", "--force", "-z", "--stdin"];
        run_git_checked(
            worktree,
            &args,
            Some(&index.index_path),
            Some(&plan.writes),
            code,
        )
        .map(|_| ())
    }
    .and_then(|()| {
        plan.removals
            .iter()
            .try_for_each(|rel| remove_confined_file(worktree, rel))
    });
    if let Err(error) = result {
        let failures = rollback_snapshot_restore(worktree, plan.originals, &plan.absent_dirs);
        return Err(AcddError {
            message: format!("{}{failures}", error.message),
            ..error
        });
    }
    Ok(())
}

#[derive(Default)]
struct SnapshotRestorePlan<'a> {
    writes: Vec<u8>,
    removals: Vec<String>,
    originals: Vec<(&'a str, Option<PathBuf>)>,
    absent_dirs: BTreeSet<PathBuf>,
}

fn stage_snapshot_restore_entry<'a>(
    worktree: &Path,
    scope: Option<&[String]>,
    policy: &WorkspacePathPolicy,
    backup_dir: &Path,
    header: &[u8],
    raw: &'a str,
    plan: &mut SnapshotRestorePlan<'a>,
) -> Result<(), AcddError> {
    let code = ErrorCode::ExternalGitDrift;
    if normalize_rel_path(raw).as_deref() != Some(raw) {
        return Err(AcddError::new(
            code,
            format!("snapshot path '{raw}' is not normalized"),
        ));
    }
    if !policy.is_candidate_included(raw)
        || is_under_dir_case_insensitive(raw, ".acdd")
        || scope.is_some_and(|scope| !policy.is_scope_admitted(raw, scope))
    {
        return Ok(());
    }
    let path =
        checked_child(worktree, Path::new(raw)).map_err(|err| snapshot_path_error(raw, err))?;
    guard_candidate_path(worktree, raw, None, policy)?;
    let dest_meta = match fs::symlink_metadata(&path) {
        Ok(meta) => Some(meta),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => None,
        Err(err) => return Err(snapshot_path_error(raw, err)),
    };
    if dest_meta.as_ref().is_some_and(|m| !m.is_file()) {
        return Err(AcddError::new(
            code,
            format!("snapshot destination '{raw}' is not a regular file"),
        ));
    }
    match header.split(|b| *b == b' ').nth(1) {
        Some(b"000000") if dest_meta.is_some() => plan.removals.push(raw.to_owned()),
        Some(b"000000") => return Ok(()),
        Some(b"100644" | b"100755") => {
            plan.writes.extend_from_slice(raw.as_bytes());
            plan.writes.push(0);
        }
        _ => {
            return Err(AcddError::new(
                code,
                format!("snapshot entry '{raw}' is not a regular file"),
            ))
        }
    }
    let backup = if dest_meta.is_some() {
        let name = plan.originals.len().to_string();
        let wt_dir = ConfinedDir::open(worktree).map_err(|err| snapshot_path_error(raw, err))?;
        let bytes = wt_dir
            .read_bytes(raw)
            .map_err(|err| snapshot_path_error(raw, err))?;
        #[cfg(unix)]
        let mode = {
            use std::os::unix::fs::PermissionsExt;
            dest_meta
                .as_ref()
                .map_or(0o644, |m| m.permissions().mode() & 0o777)
        };
        #[cfg(not(unix))]
        let mode = 0o644;
        let bk_dir = ConfinedDir::open(backup_dir).map_err(|err| snapshot_path_error(raw, err))?;
        let backup = bk_dir
            .atomic_write(&name, &bytes, mode)
            .map_err(|err| snapshot_path_error(raw, err))?;
        Some(backup)
    } else {
        plan.absent_dirs.extend(
            path.ancestors()
                .skip(1)
                .take_while(|p| !p.exists())
                .map(Path::to_path_buf),
        );
        None
    };
    plan.originals.push((raw, backup));
    Ok(())
}

fn rollback_snapshot_restore(
    worktree: &Path,
    originals: Vec<(&str, Option<PathBuf>)>,
    absent_dirs: &BTreeSet<PathBuf>,
) -> String {
    let mut failures = String::new();
    for (raw, backup) in originals {
        if let Err(err) = rollback_snapshot_path(worktree, raw, backup.as_deref()) {
            failures.push_str(&format!(". Rollback of '{raw}' failed: {err}"));
        }
    }
    for dir in absent_dirs.iter().rev().filter(|dir| dir.exists()) {
        if let Err(err) = fs::remove_dir(dir) {
            failures.push_str(&format!(". Rollback of '{}' failed: {err}", dir.display()));
        }
    }
    failures
}

fn rollback_snapshot_path(
    worktree: &Path,
    raw: &str,
    backup: Option<&Path>,
) -> std::io::Result<()> {
    let path = checked_child(worktree, Path::new(raw))?;
    if let Some(backup) = backup {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        let bytes = fs::read(backup)?;
        let permissions = fs::metadata(backup)?.permissions();
        if !fs::read(&path).is_ok_and(|actual| actual == bytes) {
            #[cfg(unix)]
            let mode = {
                use std::os::unix::fs::PermissionsExt;
                permissions.mode() & 0o777
            };
            #[cfg(not(unix))]
            let mode = 0o644;
            ConfinedDir::open(worktree)?.atomic_write(raw, &bytes, mode)?;
        }
        if fs::metadata(&path)?.permissions() != permissions {
            fs::set_permissions(&path, permissions)?;
        }
    } else if path.exists() {
        fs::remove_file(path)?;
    }
    Ok(())
}
