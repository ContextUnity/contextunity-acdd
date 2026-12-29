//! Task branch integration (`rebase-ff` landing) and completeness checks.

use super::commit::{
    current_branch_name, current_head_commit, ensure_non_empty_git_identity,
    format_message_with_trailer, is_protected_main_branch,
};
use super::exec::{create_scoped_temp_dir, run_git_checked, run_git_output, run_git_stdout};
use super::snapshot::tree_entry_at;

use crate::workflow::schema::HandoffScopeMode;
use acdd_core::contracts::ids::{CommitOid, RunId, TaskRef, TreeOid};
use acdd_core::errors::{AcddError, ErrorCode};
use acdd_core::fs::path_identity::canonicalize_macos_var;
use acdd_core::fs::temp::ScopedTempDir;
use acdd_core::git::GitWorktree;
use acdd_core::path_policy::{normalize_rel_path, WorkspacePathPolicy};
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

/// Parameters for integrating a completed task branch into the target run worktree.
#[derive(Debug, Clone)]
pub struct IntegrateTaskReq {
    /// Target run worktree where the integrated result lands.
    pub target_worktree: PathBuf,
    /// Optional task worktree path (must be clean of dangling merge/rebase markers).
    pub source_worktree: Option<PathBuf>,
    /// Source task branch or commit ref to integrate.
    pub source_branch: String,
    /// Owning run identifier for the `Acdd-Integrated` trailer.
    pub run_id: RunId,
    /// Completed task reference for the `Acdd-Integrated` trailer.
    pub task_ref: TaskRef,
    /// Accepted candidate tree OID for the `Acdd-Integrated` trailer.
    pub accepted_tree: TreeOid,
    /// Explicitly permit integrating onto `main` / `master`.
    pub allow_main: bool,
}

/// Result of integrating a task branch.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IntegrateTaskResp {
    /// Created/landed commit OID.
    pub integrated_commit: Option<CommitOid>,
    /// Resulting `HEAD` commit OID in `target_worktree`.
    pub target_head: CommitOid,
}

/// Metadata for checking whether a completed task's scoped delta is present in `run_worktree`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TaskIntegrationCheckInput {
    /// Completed task reference.
    pub task_ref: TaskRef,
    /// Initial `claim_tree` captured when the task was first claimed.
    pub initial_claim_tree: TreeOid,
    /// Final `accepted_tree` captured at task delivery.
    pub accepted_tree: TreeOid,
    /// Effective admitted scope (`scope ∪ extended_scope`) of the task.
    pub admitted_scope: Vec<String>,
    /// Transitive downstream completed tasks that may legitimately overwrite paths in `admitted_scope`.
    pub downstream_tasks: Vec<TaskRef>,
}

/// Abort any dangling `.git/MERGE_HEAD`, `.git/rebase-merge`, or `.git/rebase-apply` state in `worktree`.
pub fn abort_in_progress_git_ops(worktree: &Path) -> Result<bool, AcddError> {
    let git_dir = git_dir_path(worktree)?;
    let mut aborted = false;

    if git_dir.join("rebase-merge").exists() || git_dir.join("rebase-apply").exists() {
        run_git_checked(
            worktree,
            &["rebase", "--abort"],
            None,
            None,
            ErrorCode::ExternalGitDrift,
        )?;
        aborted = true;
    }

    if git_dir.join("MERGE_HEAD").exists() {
        run_git_checked(
            worktree,
            &["merge", "--abort"],
            None,
            None,
            ErrorCode::ExternalGitDrift,
        )?;
        aborted = true;
    }

    if git_dir.join("SQUASH_MSG").exists() {
        let unmerged = run_git_checked(
            worktree,
            &["ls-files", "-u"],
            None,
            None,
            ErrorCode::ExternalGitDrift,
        )?;
        if !unmerged.stdout.iter().all(u8::is_ascii_whitespace) {
            run_git_checked(
                worktree,
                &["reset", "--merge"],
                None,
                None,
                ErrorCode::ExternalGitDrift,
            )?;
            #[expect(clippy::let_underscore_must_use, reason = "merge aborted by reset")]
            let _ = fs::remove_file(git_dir.join("SQUASH_MSG"));
            aborted = true;
        }
    }

    Ok(aborted)
}

/// Integrate `source_branch` into `target_worktree` via `rebase-ff`, aborting cleanly on conflict.
pub fn integrate_task_branch(req: &IntegrateTaskReq) -> Result<IntegrateTaskResp, AcddError> {
    abort_in_progress_git_ops(&req.target_worktree)?;
    if let Some(src_wt) = &req.source_worktree {
        abort_in_progress_git_ops(src_wt)?;
    }

    if req.source_branch.trim().is_empty() || req.source_branch.starts_with('-') {
        return Err(AcddError::new(
            ErrorCode::WorkflowSchemaInvalid,
            format!("invalid source branch '{}'", req.source_branch),
        ));
    }
    let src_spec = format!("{}^{{commit}}", req.source_branch);
    run_git_stdout(
        &req.target_worktree,
        &["rev-parse", "--verify", &src_spec],
        None,
        ErrorCode::ExternalGitDrift,
    )?;

    let target_branch = current_branch_name(&req.target_worktree)?;
    if !req.allow_main && is_protected_main_branch(target_branch.as_deref()) {
        return Err(AcddError::new(
            ErrorCode::MainBranchProtected,
            format!(
                "refusing to integrate onto protected branch '{}'; pass --allow-main to override",
                target_branch.as_deref().unwrap_or("main")
            ),
        ));
    }

    let trailer = format!(
        "Acdd-Integrated: {}/{}/{}",
        req.run_id.as_str(),
        req.task_ref.as_str(),
        req.accepted_tree.as_str()
    );
    let target_head_before = current_head_commit(&req.target_worktree)?;
    let identity_env = ensure_non_empty_git_identity(&req.target_worktree);

    let mut temp_wt_guard: Option<TempRebaseWorktree> = None;
    let existing_wt = match &req.source_worktree {
        Some(wt) => Some(wt.clone()),
        None => find_branch_worktree(&req.target_worktree, &req.source_branch),
    };
    let rebase_wt = match existing_wt.as_deref() {
        Some(wt) => {
            abort_in_progress_git_ops(wt)?;
            wt
        }
        None => {
            let wt = TempRebaseWorktree::create(&req.target_worktree, &req.source_branch)?;
            temp_wt_guard = Some(wt);
            temp_wt_guard
                .as_ref()
                .map(|g| g.worktree_dir.as_path())
                .unwrap()
        }
    };

    let rebase_out = run_git_output(
        rebase_wt,
        &[
            "-c",
            "commit.gpgsign=false",
            "rebase",
            target_head_before.as_str(),
        ],
        None,
        &identity_env,
        None,
    )?;
    if !rebase_out.status.success() {
        let conflicts = collect_conflicting_paths(rebase_wt);
        acdd_core::platform::failpoint::hit("git_integrate_before_abort");
        let abort_note = match run_git_output(rebase_wt, &["rebase", "--abort"], None, &[], None) {
            Ok(out) if !out.status.success() => format!(
                "; rebase --abort failed: {}",
                String::from_utf8_lossy(&out.stderr).trim()
            ),
            Err(e) => format!("; rebase --abort error: {e}"),
            Ok(_) => String::new(),
        };
        drop(temp_wt_guard);
        let mut err = integration_conflict_error(
            "rebase-ff",
            &conflicts,
            &req.source_branch,
            target_branch.as_deref(),
        );
        err.message.push_str(&abort_note);
        return Err(err);
    }

    let rebased_tip = current_head_commit(rebase_wt)?;
    if rebased_tip != target_head_before {
        let existing_msg = run_git_stdout(
            rebase_wt,
            &["show", "-s", "--format=%B", rebased_tip.as_str()],
            None,
            ErrorCode::ExternalGitDrift,
        )?;
        let amended_msg = format_message_with_trailer(&existing_msg, &trailer);
        let amend_out = run_git_output(
            rebase_wt,
            &[
                "commit",
                "--amend",
                "--no-verify",
                "--no-gpg-sign",
                "-F",
                "-",
            ],
            None,
            &identity_env,
            Some(amended_msg.as_bytes()),
        )?;
        if !amend_out.status.success() {
            drop(temp_wt_guard);
            return Err(AcddError::new(
                ErrorCode::ExternalGitDrift,
                format!(
                    "failed appending Acdd-Integrated trailer on rebased tip: {}",
                    String::from_utf8_lossy(&amend_out.stderr).trim()
                ),
            ));
        }
        let final_tip = current_head_commit(rebase_wt)?;
        let ff_out = run_git_output(
            &req.target_worktree,
            &["merge", "--ff-only", final_tip.as_str()],
            None,
            &identity_env,
            None,
        )?;
        if !ff_out.status.success() {
            let conflicts = collect_conflicting_paths(&req.target_worktree);
            let abort_note = abort_in_progress_git_ops(&req.target_worktree)
                .err()
                .map(|e| format!("; abort cleanup failed: {e}"))
                .unwrap_or_default();
            drop(temp_wt_guard);
            let mut err = integration_conflict_error(
                "rebase-ff",
                &conflicts,
                &req.source_branch,
                target_branch.as_deref(),
            );
            err.message.push_str(&abort_note);
            return Err(err);
        }
    }
    drop(temp_wt_guard);
    let target_head = current_head_commit(&req.target_worktree)?;
    Ok(IntegrateTaskResp {
        integrated_commit: Some(target_head.clone()),
        target_head,
    })
}

/// Verify every completed task's scoped delta is present in `run_worktree`, returning unintegrated `TaskRef`s.
pub fn verify_tasks_integrated(
    run_id: &RunId,
    run_worktree: &Path,
    tasks: &[TaskIntegrationCheckInput],
) -> Result<Vec<TaskRef>, AcddError> {
    verify_tasks_integrated_with_mode(run_id, run_worktree, tasks, HandoffScopeMode::Lazy)
}

/// Verify completed task integration under an explicit `HandoffScopeMode` (`lazy | strict | off`).
pub fn verify_tasks_integrated_with_mode(
    run_id: &RunId,
    run_worktree: &Path,
    tasks: &[TaskIntegrationCheckInput],
    scope_mode: HandoffScopeMode,
) -> Result<Vec<TaskRef>, AcddError> {
    if scope_mode == HandoffScopeMode::Off {
        return Ok(Vec::new());
    }
    current_head_commit(run_worktree)?;
    let policy = WorkspacePathPolicy::default();
    let tasks_by_ref: BTreeMap<&TaskRef, &TaskIntegrationCheckInput> =
        tasks.iter().map(|t| (&t.task_ref, t)).collect();
    let mut missing = Vec::new();

    let is_zero = |t: &TreeOid| t.as_str().bytes().all(|b| b == b'0');
    for task in tasks {
        if is_zero(&task.initial_claim_tree) || is_zero(&task.accepted_tree) {
            continue;
        }
        let diff_out = acdd_core::git::GitWorktree::new(run_worktree)
            .diff_z(
                task.initial_claim_tree.as_str(),
                task.accepted_tree.as_str(),
                &["--no-commit-id", "--name-only", "--no-renames", "-r"],
            )
            .map_err(|e| AcddError::new(ErrorCode::ExternalGitDrift, e.to_string()))?;

        let changed_paths: Vec<String> = diff_out
            .split(|b| *b == 0)
            .filter(|r| !r.is_empty())
            .filter_map(|raw| normalize_rel_path(&String::from_utf8_lossy(raw)))
            .filter(|norm| {
                task.admitted_scope.is_empty()
                    || policy.is_scope_admitted(norm, &task.admitted_scope)
            })
            .collect();
        if changed_paths.is_empty() {
            continue;
        }

        let integrated_commit = if scope_mode == HandoffScopeMode::Lazy {
            find_task_integration_commit(run_id, run_worktree, task)?
        } else {
            None
        };

        for path in &changed_paths {
            if !is_task_path_integrated(
                run_worktree,
                task,
                path,
                &tasks_by_ref,
                &policy,
                integrated_commit.as_ref(),
            )? {
                missing.push(task.task_ref.clone());
                break;
            }
        }
    }

    Ok(missing)
}

fn is_task_path_integrated(
    run_worktree: &Path,
    task: &TaskIntegrationCheckInput,
    path: &str,
    tasks_by_ref: &BTreeMap<&TaskRef, &TaskIntegrationCheckInput>,
    policy: &WorkspacePathPolicy,
    integrated_commit: Option<&CommitOid>,
) -> Result<bool, AcddError> {
    let head_entry = tree_entry_at(run_worktree, "HEAD", path)?;
    let accepted_entry = tree_entry_at(run_worktree, task.accepted_tree.as_str(), path)?;

    // Rule (b): exact `(mode, blob_oid)` tree entry match (or both absent) in run_worktree HEAD.
    if head_entry == accepted_entry {
        return Ok(true);
    }

    // Rule (c): transitive downstream completed task owning `path` modified its `(mode, blob_oid)`
    // and its accepted entry matches run_worktree HEAD.
    let downstream_owners = task
        .downstream_tasks
        .iter()
        .filter_map(|downstream_ref| tasks_by_ref.get(downstream_ref))
        .filter(|d| {
            !d.admitted_scope.is_empty() && policy.is_scope_admitted(path, &d.admitted_scope)
        });
    for downstream in downstream_owners {
        let downstream_initial =
            tree_entry_at(run_worktree, downstream.initial_claim_tree.as_str(), path)?;
        let downstream_accepted =
            tree_entry_at(run_worktree, downstream.accepted_tree.as_str(), path)?;
        if downstream_initial != downstream_accepted && downstream_accepted == head_entry {
            return Ok(true);
        }
    }

    // Rule (a, lazy only): Acdd-Integrated or delivered Acdd-Claim trailer in HEAD history
    // absorbs pre-handoff polish unless `path` was reverted to initial_claim_tree.
    if let Some(int_oid) = integrated_commit {
        let initial_entry = tree_entry_at(run_worktree, task.initial_claim_tree.as_str(), path)?;
        let range = format!("{int_oid}..HEAD");
        let later_commits = run_git_stdout(
            run_worktree,
            &["rev-list", &range, "--", path],
            None,
            ErrorCode::ExternalGitDrift,
        )?;
        let reverted_to_initial = !later_commits.trim().is_empty()
            && head_entry == initial_entry
            && initial_entry != accepted_entry;
        if !reverted_to_initial {
            return Ok(true);
        }
    }

    Ok(false)
}

fn find_task_integration_commit(
    run_id: &RunId,
    run_worktree: &Path,
    task: &TaskIntegrationCheckInput,
) -> Result<Option<CommitOid>, AcddError> {
    let trailer = format!(
        "Acdd-Integrated: {}/{}/{}",
        run_id.as_str(),
        task.task_ref.as_str(),
        task.accepted_tree.as_str()
    );
    if let Some(oid) = find_commit_with_trailer(run_worktree, &trailer, |line| line == trailer)? {
        return Ok(Some(oid));
    }
    let claim_prefix = format!(
        "Acdd-Claim: {}/task:{}:deliver/",
        run_id.as_str(),
        task.task_ref.as_str()
    );
    find_commit_with_trailer(run_worktree, &claim_prefix, |line| {
        line.strip_prefix(&claim_prefix).is_some_and(|rev| {
            rev.bytes().all(|b| b.is_ascii_digit()) && rev.parse::<u32>().is_ok_and(|n| n > 0)
        })
    })
}

fn find_commit_with_trailer(
    worktree: &Path,
    grep_needle: &str,
    matches_line: impl Fn(&str) -> bool,
) -> Result<Option<CommitOid>, AcddError> {
    let out = run_git_checked(
        worktree,
        &[
            "log",
            "--fixed-strings",
            "--grep",
            grep_needle,
            "--format=%H",
            "HEAD",
        ],
        None,
        None,
        ErrorCode::ExternalGitDrift,
    )?;
    let stdout = String::from_utf8_lossy(&out.stdout);
    let oids: Vec<CommitOid> = stdout
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .map(CommitOid::new)
        .collect::<Result<_, _>>()?;
    if oids.is_empty() {
        return Ok(None);
    }
    let oid_refs: Vec<&CommitOid> = oids.iter().collect();
    let infos = GitWorktree::new(worktree)
        .commits_batch(&oid_refs)
        .map_err(|e| AcddError::new(ErrorCode::ExternalGitDrift, e.to_string()))?;
    Ok(infos
        .into_iter()
        .find(|info| info.body.lines().any(|line| matches_line(line.trim())))
        .map(|info| info.oid))
}

fn collect_conflicting_paths(worktree: &Path) -> Vec<String> {
    let Ok(out) = run_git_output(
        worktree,
        &["diff", "--name-only", "--diff-filter=U", "-z"],
        None,
        &[],
        None,
    ) else {
        return Vec::new();
    };
    if !out.status.success() {
        return Vec::new();
    }
    out.stdout
        .split(|b| *b == 0)
        .filter(|r| !r.is_empty())
        .filter_map(|r| normalize_rel_path(&String::from_utf8_lossy(r)))
        .collect()
}

fn integration_conflict_error(
    strategy: &str,
    conflicting_paths: &[String],
    source_branch: &str,
    target_branch: Option<&str>,
) -> AcddError {
    let target = target_branch.unwrap_or("HEAD");
    let paths_display = if conflicting_paths.is_empty() {
        "none (non-fast-forward or structural conflict)".to_owned()
    } else {
        conflicting_paths.join(", ")
    };
    AcddError::new(
        ErrorCode::GitIntegrationConflict,
        format!(
            "GitIntegrationConflict {{ strategy: \"{strategy}\", source_branch: \"{source_branch}\", target_branch: \"{target}\", conflicting_paths: [{paths_display}] }}"
        ),
    )
    .with_hint("Resolve conflicts manually or rebase the task branch before re-running integration.")
}

fn find_branch_worktree(repo_worktree: &Path, branch: &str) -> Option<PathBuf> {
    let short = branch.strip_prefix("refs/heads/").unwrap_or(branch);
    // allow-discard: unavailable worktree list returns None
    GitWorktree::new(repo_worktree)
        .list_owned_worktrees_info()
        .ok()?
        .into_iter()
        .find(|info| info.branch.as_deref() == Some(short))
        .map(|info| info.path)
}

struct TempRebaseWorktree {
    primary_worktree: PathBuf,
    worktree_dir: PathBuf,
    _temp_dir: ScopedTempDir,
}

impl TempRebaseWorktree {
    fn create(primary_worktree: &Path, branch: &str) -> Result<Self, AcddError> {
        let temp_dir = create_scoped_temp_dir("acdd-rebase")?;
        let worktree_dir = temp_dir.path().join("wt");
        let wt_str = worktree_dir.to_string_lossy().into_owned();
        run_git_checked(
            primary_worktree,
            &["worktree", "add", &wt_str, branch],
            None,
            None,
            ErrorCode::ExternalGitDrift,
        )?;
        Ok(Self {
            primary_worktree: primary_worktree.to_path_buf(),
            worktree_dir,
            _temp_dir: temp_dir,
        })
    }
}

impl Drop for TempRebaseWorktree {
    #[expect(clippy::let_underscore_must_use, reason = "Drop cannot propagate")]
    fn drop(&mut self) {
        let _ = abort_in_progress_git_ops(&self.worktree_dir); // allow-discard: Drop cannot propagate
        let wt_str = self.worktree_dir.to_string_lossy().into_owned();
        // allow-discard: Drop cannot propagate
        let _ = run_git_output(
            &self.primary_worktree,
            &["worktree", "remove", "--force", &wt_str],
            None,
            &[],
            None,
        );
        // allow-discard: Drop cannot propagate
        let _ = run_git_output(
            &self.primary_worktree,
            &["worktree", "prune"],
            None,
            &[],
            None,
        );
    }
}

/// Resolve `target_base` to its current commit OID and verify fail-closed that it is an ancestor
/// of `run_worktree` `HEAD` (used by `acdd sync --rebind-base` after rebasing a run branch).
pub fn resolve_rebound_target_base(
    run_worktree: &Path,
    target_base: &str,
) -> Result<CommitOid, AcddError> {
    let ref_spec = format!("{target_base}^{{commit}}");
    let resolved = run_git_checked(
        run_worktree,
        &["rev-parse", "--verify", &ref_spec],
        None,
        None,
        ErrorCode::ExternalGitDrift,
    )?;
    let commit = CommitOid::new(String::from_utf8_lossy(&resolved.stdout).trim())?;
    let ancestor = run_git_output(
        run_worktree,
        &["merge-base", "--is-ancestor", commit.as_str(), "HEAD"],
        None,
        &[],
        None,
    )?;
    if !ancestor.status.success() {
        return Err(AcddError::new(
            ErrorCode::ExternalGitDrift,
            format!(
                "cannot rebind target_base '{target_base}' ({commit}): not an ancestor of run worktree HEAD; rebase the run branch onto '{target_base}' first"
            ),
        ));
    }
    Ok(commit)
}

pub(super) fn git_dir_path(worktree: &Path) -> Result<std::path::PathBuf, AcddError> {
    let raw = run_git_stdout(
        worktree,
        &["rev-parse", "--path-format=absolute", "--git-dir"],
        None,
        ErrorCode::ExternalGitDrift,
    )?;
    Ok(canonicalize_macos_var(Path::new(&raw)))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn git(dir: &Path, args: &[&str]) -> String {
        let out = run_git_checked(dir, args, None, None, ErrorCode::ExternalGitDrift)
            .expect("git fixture cmd");
        String::from_utf8_lossy(&out.stdout).trim().to_owned()
    }

    #[test]
    fn integrate_gpgsign_disabled_and_commits_batch_framing() {
        let tmp = create_scoped_temp_dir("git-ops-gpg").expect("temp dir");
        let repo = tmp.path();
        git(repo, &["init", "-b", "main"]);
        git(repo, &["config", "user.name", "Test"]);
        git(repo, &["config", "user.email", "t@example.com"]);
        git(repo, &["config", "commit.gpgsign", "true"]);
        git(repo, &["config", "gpg.program", "/bin/false"]);
        git(repo, &["config", "log.showSignature", "true"]);
        let body = (0..10).map(|i| format!("line {i}\n")).collect::<String>();
        fs::write(repo.join("old.rs"), &body).expect("write old");
        git(repo, &["add", "old.rs"]);
        git(repo, &["commit", "--no-gpg-sign", "-m", "base\x1emsg"]);
        let base_oid = current_head_commit(repo).expect("base oid");

        git(repo, &["checkout", "-b", "feat/task"]);
        git(repo, &["mv", "old.rs", "new.rs"]);
        fs::write(repo.join("new.rs"), format!("{body}extra1\nextra2\n")).expect("write new");
        git(repo, &["add", "new.rs"]);
        git(repo, &["commit", "--no-gpg-sign", "-m", "rename\x1ecommit"]);
        let task_oid = current_head_commit(repo).expect("task oid");

        // commits_batch handles log.showSignature=true and 0x1e bytes in messages.
        let infos = GitWorktree::new(repo)
            .commits_batch(&[&base_oid, &task_oid])
            .expect("commits_batch");
        assert_eq!(infos.len(), 2);
        assert!(infos.iter().any(|c| c.body.contains("base\x1emsg")));
        assert!(infos.iter().any(|c| c.body.contains("rename\x1ecommit")));

        // Rename-aware net LOC counts only +2 instead of +12/-10 or missing rename.
        let policy = WorkspacePathPolicy::default();
        let tree = acdd_core::git::GitWorktree::new(repo)
            .resolve_tree(task_oid.as_str())
            .expect("task tree");
        let net = crate::usecases::submit::compute_scoped_prod_net_loc(
            repo,
            base_oid.as_str(),
            &tree,
            &["new.rs".to_owned()],
            &policy,
            None,
            None,
        )
        .expect("net loc");
        assert_eq!(net, 2);

        // git_diff_z preserves --name-only, --name-status, --no-renames --numstat, and rejects unknown subcommands.
        let names = crate::usecases::submit::git_diff_z(
            repo,
            "--name-only",
            base_oid.as_str(),
            tree.as_str(),
            None,
        )
        .expect("name-only");
        assert!(String::from_utf8_lossy(&names).contains("new.rs"));
        assert!(!String::from_utf8_lossy(&names).contains("@@"));
        let numstat_raw = crate::usecases::submit::git_diff_z(
            repo,
            "--numstat",
            base_oid.as_str(),
            tree.as_str(),
            None,
        )
        .expect("numstat");
        assert!(String::from_utf8_lossy(&numstat_raw).contains("\tnew.rs"));
        assert!(String::from_utf8_lossy(&numstat_raw).contains("\told.rs"));
        assert!(crate::usecases::submit::git_diff_z(
            repo,
            "--bogus",
            base_oid.as_str(),
            tree.as_str(),
            None,
        )
        .is_err());

        // Advance main so rebase must actually replay feat/task under commit.gpgsign=true.
        git(repo, &["checkout", "main"]);
        fs::write(repo.join("main_only.txt"), "diverged\n").expect("write main_only");
        git(repo, &["add", "main_only.txt"]);
        git(repo, &["commit", "--no-gpg-sign", "-m", "main diverge"]);
        let resp = integrate_task_branch(&IntegrateTaskReq {
            target_worktree: repo.to_path_buf(),
            source_worktree: None,
            source_branch: "feat/task".to_owned(),
            run_id: RunId::new("r1").expect("run id"),
            task_ref: TaskRef::new("t1").expect("task ref"),
            accepted_tree: tree,
            allow_main: true,
        })
        .expect("integrate under gpgsign=true");
        assert!(resp.integrated_commit.is_some());
    }
}
