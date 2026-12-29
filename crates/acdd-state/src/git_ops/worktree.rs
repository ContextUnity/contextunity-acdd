//! Repository common-dir/worktree layout resolution and managed worktree lifecycle.

use super::exec::{run_git_checked, run_git_output, run_git_stdout};
use acdd_core::contracts::ids::CommitOid;
use acdd_core::errors::{AcddError, ErrorCode};
use acdd_core::fs::confined_dir::ConfinedDir;
use acdd_core::fs::confined_dirs::ensure_confined_dir_all;
use acdd_core::fs::confined_io::{checked_child, open_confined};
use acdd_core::git::GitWorktree;
use acdd_core::path_policy::normalize_rel_path;
use std::fs::{self, OpenOptions};
use std::io::Read;
use std::path::{Path, PathBuf};

pub use acdd_core::fs::path_identity::canonicalize_macos_var;

/// Resolved repository and common-dir lock/backup paths across primary and linked worktrees.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RepoWorktreeLayout {
    /// Canonical primary worktree root (first entry in `git worktree list --porcelain`).
    pub primary_worktree: PathBuf,
    /// Shared `.git` common directory resolved via `--git-common-dir`.
    pub git_common_dir: PathBuf,
    /// Canonical path of the requested target worktree.
    pub target_worktree: PathBuf,
    /// Shared `<git_common_dir>/acdd` directory holding locks and backup SQLite.
    pub acdd_common_dir: PathBuf,
    /// `<git_common_dir>/acdd/repo.lock`.
    pub repo_lock_path: PathBuf,
    /// `<git_common_dir>/acdd/backup.lock`.
    pub backup_lock_path: PathBuf,
    /// `<git_common_dir>/acdd/traces.lock`.
    pub traces_lock_path: PathBuf,
    /// `<git_common_dir>/acdd/state.bak.sqlite`.
    pub state_bak_path: PathBuf,
}

/// Request parameters for creating a managed run or task worktree.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CreateWorktreeReq {
    /// Primary workspace root.
    pub primary_worktree: PathBuf,
    /// Target filesystem path for the new worktree.
    pub worktree_path: PathBuf,
    /// New branch name to create at `base_ref`.
    pub branch_name: String,
    /// Base branch, ref, or commit OID.
    pub base_ref: String,
    /// Optional uncommitted relative paths (e.g. `spec_path`) to copy into the new worktree.
    pub copy_uncommitted_paths: Vec<String>,
}

/// Metadata describing a newly created managed worktree.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CreatedWorktree {
    /// Canonical created worktree path.
    pub worktree: PathBuf,
    /// Branch checked out in the worktree.
    pub branch: String,
    /// Initial `HEAD` commit OID of the new worktree.
    pub head_commit: CommitOid,
}

/// Resolve primary worktree, `--git-common-dir`, and shared lock/backup paths for `worktree`.
pub fn resolve_repo_layout(worktree: &Path) -> Result<RepoWorktreeLayout, AcddError> {
    if !worktree.exists() {
        return Err(AcddError::new(
            ErrorCode::ExternalGitDrift,
            format!("worktree path '{}' does not exist", worktree.display()),
        ));
    }

    let top_raw = run_git_stdout(
        worktree,
        &["rev-parse", "--path-format=absolute", "--show-toplevel"],
        None,
        ErrorCode::ExternalGitDrift,
    )?;
    let target_worktree = canonicalize_macos_var(Path::new(&top_raw));

    let common_raw = run_git_stdout(
        worktree,
        &["rev-parse", "--path-format=absolute", "--git-common-dir"],
        None,
        ErrorCode::ExternalGitDrift,
    )?;
    let git_common_dir = canonicalize_macos_var(Path::new(&common_raw));

    // allow-discard: fall back to git_common_dir parent when worktree list is unavailable
    let primary_worktree = GitWorktree::new(&target_worktree)
        .list_owned_worktrees_info()
        .ok()
        .and_then(|infos| infos.into_iter().next().map(|info| info.path))
        .unwrap_or_else(|| {
            if git_common_dir.file_name() == Some(std::ffi::OsStr::new(".git")) {
                git_common_dir
                    .parent()
                    .map(canonicalize_macos_var)
                    .unwrap_or_else(|| target_worktree.clone())
            } else {
                target_worktree.clone()
            }
        });

    let acdd_common_dir = git_common_dir.join("acdd");
    Ok(RepoWorktreeLayout {
        primary_worktree,
        git_common_dir,
        target_worktree,
        repo_lock_path: acdd_common_dir.join("repo.lock"),
        backup_lock_path: acdd_common_dir.join("backup.lock"),
        traces_lock_path: acdd_common_dir.join("traces.lock"),
        state_bak_path: acdd_common_dir.join("state.bak.sqlite"),
        acdd_common_dir,
    })
}

/// Create a managed task-level worktree under `.worktrees/<run_name>-<task_ref>`, copying
/// `copy_uncommitted_paths` from `copy_source` (the run worktree) or the primary checkout.
pub fn create_task_worktree(
    req: &CreateWorktreeReq,
    copy_source: Option<&Path>,
) -> Result<CreatedWorktree, AcddError> {
    create_managed_worktree(req, copy_source)
}

pub(crate) fn ensure_managed_worktree_target_available(
    primary: &Path,
    worktree_path: &Path,
) -> Result<PathBuf, AcddError> {
    let raw_target = if worktree_path.is_absolute() {
        worktree_path.to_path_buf()
    } else {
        primary.join(worktree_path)
    };
    let target_wt = canonicalize_macos_var(&raw_target);
    if target_wt.exists() || target_wt.symlink_metadata().is_ok() {
        return Err(AcddError::new(
            ErrorCode::ExternalGitDrift,
            format!("worktree path '{}' already exists", target_wt.display()),
        ));
    }
    Ok(target_wt)
}

/// Create a managed worktree: a run-level one under `.worktrees/<run_name>` (`copy_source = None`)
/// or a task-level one copying uncommitted paths from `copy_source`.
pub fn create_managed_worktree(
    req: &CreateWorktreeReq,
    copy_source: Option<&Path>,
) -> Result<CreatedWorktree, AcddError> {
    let primary = canonicalize_macos_var(&req.primary_worktree);
    if !primary.exists() {
        return Err(AcddError::new(
            ErrorCode::ExternalGitDrift,
            format!("primary worktree '{}' does not exist", primary.display()),
        ));
    }

    if req.branch_name.trim().is_empty() || req.branch_name.starts_with('-') {
        return Err(AcddError::new(
            ErrorCode::WorkflowSchemaInvalid,
            format!("invalid worktree branch name '{}'", req.branch_name),
        ));
    }
    if req.base_ref.trim().is_empty() || req.base_ref.starts_with('-') {
        return Err(AcddError::new(
            ErrorCode::WorkflowSchemaInvalid,
            format!("invalid base ref '{}'", req.base_ref),
        ));
    }

    run_git_checked(
        &primary,
        &["check-ref-format", "--branch", &req.branch_name],
        None,
        None,
        ErrorCode::WorkflowSchemaInvalid,
    )?;

    let base_check = format!("{}^{{commit}}", req.base_ref);
    run_git_stdout(
        &primary,
        &["rev-parse", "--verify", &base_check],
        None,
        ErrorCode::ExternalGitDrift,
    )?;

    let target_wt = ensure_managed_worktree_target_available(&primary, &req.worktree_path)?;

    let parent = target_wt.parent().ok_or_else(|| {
        AcddError::new(
            ErrorCode::WorkflowSchemaInvalid,
            format!(
                "worktree path '{}' requires a parent directory",
                target_wt.display()
            ),
        )
    })?;
    ensure_confined_dir_exists(parent)?;

    let target_str = target_wt.to_string_lossy().into_owned();
    run_git_checked(
        &primary,
        &[
            "worktree",
            "add",
            "-b",
            &req.branch_name,
            &target_str,
            &req.base_ref,
        ],
        None,
        None,
        ErrorCode::ExternalGitDrift,
    )?;

    let copy_source = copy_source.unwrap_or(&primary);
    if let Err(copy_err) =
        copy_uncommitted_files(copy_source, &target_wt, &req.copy_uncommitted_paths)
    {
        #[expect(clippy::let_underscore_must_use, reason = "error-path cleanup")]
        let _ = // allow-discard: best-effort cleanup before returning copy_err
            remove_worktree_and_branch(&primary, Some(&target_wt), Some(&req.branch_name), true);
        return Err(copy_err);
    }

    let canonical_wt = canonicalize_macos_var(&target_wt);
    let head_commit = super::commit::current_head_commit(&canonical_wt)?;
    Ok(CreatedWorktree {
        worktree: canonical_wt,
        branch: req.branch_name.clone(),
        head_commit,
    })
}

fn ensure_confined_dir_exists(dir: &Path) -> Result<(), AcddError> {
    ensure_confined_dir_all(dir, dir)
        .map(|_| ())
        .map_err(|err| {
            AcddError::new(
                ErrorCode::ExternalGitDrift,
                format!(
                    "failed preparing confined directory '{}': {err}",
                    dir.display()
                ),
            )
        })
}

fn copy_uncommitted_files(
    primary: &Path,
    target_wt: &Path,
    paths: &[String],
) -> Result<(), AcddError> {
    for raw in paths {
        let Some(norm) = normalize_rel_path(raw) else {
            return Err(AcddError::new(
                ErrorCode::WorkflowSchemaInvalid,
                format!("invalid uncommitted relative path '{raw}'"),
            ));
        };
        let rel = Path::new(&norm);
        let src = checked_child(primary, rel).map_err(|err| {
            AcddError::new(
                ErrorCode::ExternalGitDrift,
                format!("uncommitted path '{norm}' failed confinement check: {err}"),
            )
        })?;
        match fs::symlink_metadata(&src) {
            Ok(meta) if meta.file_type().is_symlink() => {
                return Err(AcddError::new(
                    ErrorCode::ExternalGitDrift,
                    format!("refusing to copy symlink '{norm}' into managed worktree"),
                ));
            }
            Ok(meta) if meta.is_file() => {
                let mut open_opts = OpenOptions::new();
                open_opts.read(true);
                let mut file = open_confined(primary, rel, &mut open_opts).map_err(|err| {
                    AcddError::new(
                        ErrorCode::ExternalGitDrift,
                        format!("failed reading '{norm}': {err}"),
                    )
                })?;
                let mut bytes = Vec::new();
                file.read_to_end(&mut bytes).map_err(|err| {
                    AcddError::new(
                        ErrorCode::ExternalGitDrift,
                        format!("failed reading bytes from '{norm}': {err}"),
                    )
                })?;
                let target_dir = ConfinedDir::open(target_wt).map_err(|err| {
                    AcddError::new(
                        ErrorCode::ExternalGitDrift,
                        format!("destination root failed confinement check: {err}"),
                    )
                })?;
                #[cfg(unix)]
                let mode = {
                    use std::os::unix::fs::PermissionsExt;
                    if meta.permissions().mode() & 0o111 != 0 {
                        0o755
                    } else {
                        0o644
                    }
                };
                #[cfg(not(unix))]
                let mode = 0o644;
                target_dir.atomic_write(rel, &bytes, mode).map_err(|err| {
                    AcddError::new(
                        ErrorCode::ExternalGitDrift,
                        format!("failed writing '{norm}' into managed worktree: {err}"),
                    )
                })?;
            }
            Ok(_) => {}
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
            Err(err) => {
                return Err(AcddError::new(
                    ErrorCode::ExternalGitDrift,
                    format!("failed inspecting '{norm}': {err}"),
                ));
            }
        }
    }
    Ok(())
}

/// Return `true` when `rel_path` is tracked in the Git index of `worktree`.
pub(crate) fn is_path_tracked(worktree: &Path, rel_path: &str) -> bool {
    run_git_output(
        worktree,
        &["ls-files", "--cached", "--error-unmatch", "--", rel_path],
        None,
        &[],
        None,
    )
    .is_ok_and(|out| out.status.success())
}

/// Return `true` when `branch` exists and is an ancestor of `target_ref` (e.g. `HEAD` or a `closed_commit`).
pub(crate) fn is_branch_merged_into_ref(
    primary_worktree: &Path,
    branch_ref: &str,
    target_ref: &str,
) -> Result<bool, AcddError> {
    let primary = canonicalize_macos_var(primary_worktree);
    let full_ref = if branch_ref.starts_with("refs/") {
        branch_ref.to_owned()
    } else {
        format!("refs/heads/{branch_ref}")
    };
    let exists = run_git_output(
        &primary,
        &["show-ref", "--verify", "--quiet", &full_ref],
        None,
        &[],
        None,
    )?;
    if !exists.status.success() {
        return Ok(false);
    }
    let out = run_git_output(
        &primary,
        &["merge-base", "--is-ancestor", &full_ref, target_ref],
        None,
        &[],
        None,
    )?;
    Ok(out.status.success())
}

/// Remove a task/run worktree and delete its temporary branch.
pub fn remove_worktree_and_branch(
    primary_worktree: &Path,
    worktree: Option<&Path>,
    branch: Option<&str>,
    force: bool,
) -> Result<(), AcddError> {
    let primary = canonicalize_macos_var(primary_worktree);

    if let Some(wt) = worktree {
        let can_wt = canonicalize_macos_var(wt);
        if can_wt == primary {
            return Err(AcddError::new(
                ErrorCode::ExternalGitDrift,
                "refusing to remove the primary repository worktree",
            ));
        }
        if wt.exists() {
            #[expect(clippy::let_underscore_must_use, reason = "removal reports failures")]
            let _ = super::integrate::abort_in_progress_git_ops(wt); // allow-discard: removal reports real failure below
            let wt_str = can_wt.to_string_lossy().into_owned();
            let mut args = vec!["worktree", "remove"];
            if force {
                args.push("--force");
            }
            args.push(&wt_str);
            run_git_checked(&primary, &args, None, None, ErrorCode::ExternalGitDrift)?;
        }
        #[expect(clippy::let_underscore_must_use, reason = "prune retried later")]
        // allow-discard: prune retried on next op
        let _ = run_git_output(&primary, &["worktree", "prune"], None, &[], None);
    }

    if let Some(raw_branch) = branch {
        if super::commit::is_protected_main_branch(Some(raw_branch)) {
            return Err(AcddError::new(
                ErrorCode::MainBranchProtected,
                format!("refusing to delete protected branch '{raw_branch}'"),
            ));
        }
        let short = raw_branch.strip_prefix("refs/heads/").unwrap_or(raw_branch);
        if short.trim().is_empty() || short.starts_with('-') {
            return Err(AcddError::new(
                ErrorCode::WorkflowSchemaInvalid,
                format!("invalid branch name '{raw_branch}'"),
            ));
        }
        let full_ref = format!("refs/heads/{short}");
        let exists = run_git_output(
            &primary,
            &["show-ref", "--verify", "--quiet", &full_ref],
            None,
            &[],
            None,
        )?;
        if exists.status.success() {
            let flag = if force { "-D" } else { "-d" };
            run_git_checked(
                &primary,
                &["branch", flag, short],
                None,
                None,
                ErrorCode::ExternalGitDrift,
            )?;
        }
    }

    Ok(())
}
