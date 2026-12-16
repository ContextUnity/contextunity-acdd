//! Task branch integration (`rebase-ff` landing) and completeness checks.

use super::commit::{current_branch_name, current_head_commit, is_protected_main_branch};
use super::exec::{
    create_scoped_temp_dir, ensure_non_empty_git_identity, format_message_with_trailer,
    git_dir_path, run_git_checked, run_git_raw, run_git_stdout,
};
use super::snapshot::tree_entry_at;
use crate::workflow::schema::{HandoffRepackMode, HandoffScopeMode};
use acdd_core::contracts::ids::{CommitOid, RunId, TaskRef, TreeOid};
use acdd_core::errors::{AcddError, ErrorCode};
use acdd_core::fs::ScopedTempDir;
use acdd_core::path_policy::{normalize_rel_path, WorkspacePathPolicy};
use std::collections::{BTreeMap, BTreeSet};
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

    let rebase_out = run_git_raw(
        rebase_wt,
        &["rebase", target_head_before.as_str()],
        None,
        &identity_env,
        None,
    )?;
    if !rebase_out.status.success() {
        let conflicts = collect_conflicting_paths(rebase_wt);
        acdd_core::platform::failpoint::hit("git_integrate_before_abort");
        #[expect(clippy::let_underscore_must_use, reason = "error-path abort")]
        let _ = run_git_raw(rebase_wt, &["rebase", "--abort"], None, &[], None);
        drop(temp_wt_guard);
        return Err(integration_conflict_error(
            "rebase-ff",
            &conflicts,
            &req.source_branch,
            target_branch.as_deref(),
        ));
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
        let amend_out = run_git_raw(
            rebase_wt,
            &["commit", "--amend", "--no-verify", "-F", "-"],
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
        let ff_out = run_git_raw(
            &req.target_worktree,
            &["merge", "--ff-only", final_tip.as_str()],
            None,
            &identity_env,
            None,
        )?;
        if !ff_out.status.success() {
            let conflicts = collect_conflicting_paths(&req.target_worktree);
            #[expect(clippy::let_underscore_must_use, reason = "error-path abort")]
            let _ = abort_in_progress_git_ops(&req.target_worktree);
            drop(temp_wt_guard);
            return Err(integration_conflict_error(
                "rebase-ff",
                &conflicts,
                &req.source_branch,
                target_branch.as_deref(),
            ));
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
        let diff_out = run_git_checked(
            run_worktree,
            &[
                "diff-tree",
                "--no-commit-id",
                "--name-only",
                "--no-renames",
                "-r",
                "-z",
                task.initial_claim_tree.as_str(),
                task.accepted_tree.as_str(),
            ],
            None,
            None,
            ErrorCode::ExternalGitDrift,
        )?;

        let mut changed_paths = Vec::new();
        for raw in diff_out.stdout.split(|b| *b == 0).filter(|r| !r.is_empty()) {
            let s = String::from_utf8_lossy(raw);
            if let Some(norm) = normalize_rel_path(&s) {
                if task.admitted_scope.is_empty()
                    || policy.is_scope_admitted(&norm, &task.admitted_scope)
                {
                    changed_paths.push(norm);
                }
            }
        }
        if changed_paths.is_empty() {
            continue;
        }

        let integrated_commit = if scope_mode == HandoffScopeMode::Lazy {
            let trailer = format!(
                "Acdd-Integrated: {}/{}/{}",
                run_id.as_str(),
                task.task_ref.as_str(),
                task.accepted_tree.as_str()
            );
            match find_commit_with_trailer(run_worktree, &trailer, |line| line == trailer)? {
                Some(oid) => Some(oid),
                None => {
                    let claim_prefix = format!(
                        "Acdd-Claim: {}/task:{}:deliver/",
                        run_id.as_str(),
                        task.task_ref.as_str()
                    );
                    find_commit_with_trailer(run_worktree, &claim_prefix, |line| {
                        line.strip_prefix(&claim_prefix).is_some_and(|rev| {
                            rev.bytes().all(|b| b.is_ascii_digit())
                                && rev.parse::<u32>().is_ok_and(|n| n > 0)
                        })
                    })?
                }
            }
        } else {
            None
        };

        let mut task_ok = true;
        for path in &changed_paths {
            let head_entry = tree_entry_at(run_worktree, "HEAD", path)?;
            let accepted_entry = tree_entry_at(run_worktree, task.accepted_tree.as_str(), path)?;

            // Rule (b): exact `(mode, blob_oid)` tree entry match (or both absent) in run_worktree HEAD.
            if head_entry == accepted_entry {
                continue;
            }

            // Rule (c): transitive downstream completed task owning `path` modified its `(mode, blob_oid)`
            // and its accepted entry matches run_worktree HEAD.
            let mut covered_by_downstream = false;
            for downstream_ref in &task.downstream_tasks {
                let Some(downstream) = tasks_by_ref.get(downstream_ref) else {
                    continue;
                };
                if downstream.admitted_scope.is_empty()
                    || !policy.is_scope_admitted(path, &downstream.admitted_scope)
                {
                    continue;
                }
                let downstream_initial =
                    tree_entry_at(run_worktree, downstream.initial_claim_tree.as_str(), path)?;
                let downstream_accepted =
                    tree_entry_at(run_worktree, downstream.accepted_tree.as_str(), path)?;
                if downstream_initial != downstream_accepted && downstream_accepted == head_entry {
                    covered_by_downstream = true;
                    break;
                }
            }
            if covered_by_downstream {
                continue;
            }

            // Rule (a, lazy only): Acdd-Integrated or delivered Acdd-Claim trailer in HEAD history
            // absorbs pre-handoff polish unless `path` was reverted to initial_claim_tree.
            if let Some(ref int_oid) = integrated_commit {
                let initial_entry =
                    tree_entry_at(run_worktree, task.initial_claim_tree.as_str(), path)?;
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
                    continue;
                }
            }

            task_ok = false;
            break;
        }

        if !task_ok {
            missing.push(task.task_ref.clone());
        }
    }

    Ok(missing)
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
    for oid in stdout.lines().map(str::trim).filter(|l| !l.is_empty()) {
        let msg = run_git_stdout(
            worktree,
            &["show", "-s", "--format=%B", oid],
            None,
            ErrorCode::ExternalGitDrift,
        )?;
        if msg.lines().any(|line| matches_line(line.trim())) {
            return Ok(Some(CommitOid::new(oid)?));
        }
    }
    Ok(None)
}

fn collect_conflicting_paths(worktree: &Path) -> Vec<String> {
    let Ok(out) = run_git_raw(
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
    let expected_ref = format!("refs/heads/{short}");
    let out = run_git_stdout(
        repo_worktree,
        &["worktree", "list", "--porcelain"],
        None,
        ErrorCode::ExternalGitDrift,
    )
    .ok()?;
    let mut current_wt: Option<PathBuf> = None;
    for line in out.lines() {
        if let Some(path) = line.strip_prefix("worktree ") {
            current_wt = Some(PathBuf::from(path.trim()));
        } else if let Some(br) = line.strip_prefix("branch ") {
            if br.trim() == expected_ref {
                return current_wt;
            }
        } else if line.trim().is_empty() {
            current_wt = None;
        }
    }
    None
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
        let _ = abort_in_progress_git_ops(&self.worktree_dir);
        let wt_str = self.worktree_dir.to_string_lossy().into_owned();
        let _ = run_git_raw(
            &self.primary_worktree,
            &["worktree", "remove", "--force", &wt_str],
            None,
            &[],
            None,
        );
        let _ = run_git_raw(
            &self.primary_worktree,
            &["worktree", "prune"],
            None,
            &[],
            None,
        );
    }
}

/// Parameters for fail-closed worktree-only history repacking on `save: handoff`.
#[derive(Debug, Clone)]
pub struct RepackWorktreeReq {
    /// Target run worktree where repacking executes.
    pub worktree: PathBuf,
    /// Base commit (`target_base_commit`) bounding `base_commit..HEAD`.
    pub base_commit: CommitOid,
    /// Repack mode (`none | linear | by_task | last | squash`).
    pub mode: HandoffRepackMode,
    /// Explicitly permit repacking outside an isolated worktree or on `main` / `master`.
    pub allow_main: bool,
    /// Optional commit message override for `last` / `squash` modes.
    pub squash_message: Option<String>,
}

/// Result of repacking commits in a run worktree.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RepackWorktreeResp {
    /// `HEAD` commit OID before repacking.
    pub head_before: CommitOid,
    /// `HEAD` commit OID after repacking.
    pub head_after: CommitOid,
    /// Final tree OID preserved by the repacked `HEAD`.
    pub final_tree: TreeOid,
    /// Number of commits present in `base_commit..HEAD` after repacking.
    pub commit_count: usize,
}

/// Repack commits in `base_commit..HEAD` strictly inside an isolated worktree (unless `allow_main`),
/// preserving `T_final` tree equivalence and `Acdd-Integrated` trailers or failing closed.
pub fn repack_run_worktree(req: &RepackWorktreeReq) -> Result<RepackWorktreeResp, AcddError> {
    let head_before = current_head_commit(&req.worktree)?;
    let tree_before = TreeOid::new(
        run_git_stdout(
            &req.worktree,
            &["rev-parse", "--verify", "HEAD^{tree}"],
            None,
            ErrorCode::ExternalGitDrift,
        )?
        .trim(),
    )?;
    let commits_raw = run_git_stdout(
        &req.worktree,
        &[
            "rev-list",
            "--reverse",
            &format!("{}..HEAD", req.base_commit),
        ],
        None,
        ErrorCode::ExternalGitDrift,
    )?;
    let commits: Vec<CommitOid> = commits_raw
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .map(|s| CommitOid::new(s).map_err(AcddError::from))
        .collect::<Result<_, _>>()?;
    if req.mode == HandoffRepackMode::None {
        return Ok(RepackWorktreeResp {
            head_before: head_before.clone(),
            head_after: head_before,
            final_tree: tree_before,
            commit_count: commits.len(),
        });
    }

    abort_in_progress_git_ops(&req.worktree)?;
    let branch = current_branch_name(&req.worktree)?;
    if !req.allow_main && is_protected_main_branch(branch.as_deref()) {
        return Err(AcddError::new(
            ErrorCode::MainBranchProtected,
            format!(
                "refusing to repack protected branch '{}'; pass --allow-main to override",
                branch.as_deref().unwrap_or("main")
            ),
        ));
    }
    if !req.allow_main {
        let dot_git = fs::symlink_metadata(req.worktree.join(".git")).map_err(|e| {
            AcddError::new(
                ErrorCode::ExternalGitDrift,
                format!("failed inspecting .git entry: {e}"),
            )
        })?;
        let common = acdd_core::git::git_common_dir(&req.worktree).map_err(|e| {
            AcddError::new(
                ErrorCode::ExternalGitDrift,
                format!("failed resolving git common dir: {e:#}"),
            )
        })?;
        if dot_git.file_type().is_symlink()
            || !dot_git.file_type().is_file()
            || git_dir_path(&req.worktree)? == common
        {
            return Err(AcddError::new(ErrorCode::ExternalGitDrift, "repack is only permitted inside an isolated linked worktree; pass --allow-main to override"));
        }
    }
    if !run_git_stdout(
        &req.worktree,
        &["status", "--porcelain"],
        None,
        ErrorCode::ExternalGitDrift,
    )?
    .trim()
    .is_empty()
    {
        return Err(AcddError::new(
            ErrorCode::ExternalGitDrift,
            "refusing to repack dirty worktree; commit or clean changes first",
        ));
    }
    if !run_git_raw(
        &req.worktree,
        &[
            "merge-base",
            "--is-ancestor",
            req.base_commit.as_str(),
            "HEAD",
        ],
        None,
        &[],
        None,
    )?
    .status
    .success()
    {
        return Err(AcddError::new(
            ErrorCode::ExternalGitDrift,
            format!(
                "repack base_commit '{}' is not an ancestor of HEAD",
                req.base_commit
            ),
        ));
    }
    if commits.is_empty() {
        return Ok(RepackWorktreeResp {
            head_before: head_before.clone(),
            head_after: head_before,
            final_tree: tree_before,
            commit_count: 0,
        });
    }

    let identity_env = ensure_non_empty_git_identity(&req.worktree);
    let (head_after, commit_count) = match req.mode {
        HandoffRepackMode::None => unreachable!(),
        HandoffRepackMode::Linear => {
            let out = run_git_raw(
                &req.worktree,
                &[
                    "rebase",
                    "--onto",
                    req.base_commit.as_str(),
                    req.base_commit.as_str(),
                    "HEAD",
                ],
                None,
                &identity_env,
                None,
            )?;
            if !out.status.success() {
                #[expect(clippy::let_underscore_must_use, reason = "error-path abort")]
                let _ = run_git_raw(&req.worktree, &["rebase", "--abort"], None, &[], None);
                return Err(AcddError::new(
                    ErrorCode::ExternalGitDrift,
                    format!(
                        "linear repack rebase failed: {}",
                        String::from_utf8_lossy(&out.stderr).trim()
                    ),
                ));
            }
            let cnt = run_git_stdout(
                &req.worktree,
                &["rev-list", "--count", &format!("{}..HEAD", req.base_commit)],
                None,
                ErrorCode::ExternalGitDrift,
            )?
            .trim()
            .parse::<usize>()
            .unwrap_or(commits.len());
            (current_head_commit(&req.worktree)?, cnt)
        }
        HandoffRepackMode::Squash | HandoffRepackMode::Last => {
            let msgs: Vec<String> = commits
                .iter()
                .map(|o| {
                    run_git_stdout(
                        &req.worktree,
                        &["show", "-s", "--format=%B", o.as_str()],
                        None,
                        ErrorCode::ExternalGitDrift,
                    )
                })
                .collect::<Result<_, _>>()?;
            let base_msg = match (&req.squash_message, req.mode) {
                (Some(custom), _) => custom.clone(),
                (None, HandoffRepackMode::Last) => msgs.last().cloned().unwrap_or_default(),
                (None, _) => {
                    let subjects: Vec<&str> = msgs
                        .iter()
                        .filter_map(|m| m.lines().next().map(str::trim).filter(|s| !s.is_empty()))
                        .collect();
                    if subjects.is_empty() {
                        "acdd(repack): squash run commits".to_owned()
                    } else {
                        format!("acdd(repack): {}\n\n{}", subjects[0], subjects.join("\n"))
                    }
                }
            };
            let full_msg = append_missing_trailers(&base_msg, &msgs);
            let new_oid = commit_tree_with_parent(
                &req.worktree,
                &tree_before,
                &req.base_commit,
                &full_msg,
                &identity_env,
            )?;
            run_git_checked(
                &req.worktree,
                &["reset", "--hard", new_oid.as_str()],
                None,
                None,
                ErrorCode::ExternalGitDrift,
            )?;
            (new_oid, 1)
        }
        HandoffRepackMode::ByTask => {
            let mut entries: Vec<(TreeOid, String)> = Vec::new();
            for oid in &commits {
                let msg = run_git_stdout(
                    &req.worktree,
                    &["show", "-s", "--format=%B", oid.as_str()],
                    None,
                    ErrorCode::ExternalGitDrift,
                )?;
                let tree = TreeOid::new(
                    run_git_stdout(
                        &req.worktree,
                        &["rev-parse", "--verify", &format!("{oid}^{{tree}}")],
                        None,
                        ErrorCode::ExternalGitDrift,
                    )?
                    .trim(),
                )?;
                entries.push((tree, msg));
            }
            let keys: Vec<_> = entries
                .iter()
                .map(|(_, m)| extract_task_key_from_message(m))
                .collect();
            let mut groups: Vec<(TreeOid, Vec<String>)> = Vec::new();
            for ((tree, msg), starts) in entries.into_iter().zip(by_task_group_starts(&keys)) {
                match groups.last_mut() {
                    Some((last_tree, msgs)) if !starts => {
                        *last_tree = tree;
                        msgs.push(msg);
                    }
                    _ => groups.push((tree, vec![msg])),
                }
            }
            let mut parent = req.base_commit.clone();
            let group_count = groups.len();
            for (group_tree, msgs) in groups {
                let full_msg = append_missing_trailers(
                    msgs.iter()
                        .rfind(|m| extract_task_key_from_message(m).is_some())
                        .or(msgs.last())
                        .map(String::as_str)
                        .unwrap_or_default(),
                    &msgs,
                );
                parent = commit_tree_with_parent(
                    &req.worktree,
                    &group_tree,
                    &parent,
                    &full_msg,
                    &identity_env,
                )?;
            }
            let cand_tree = TreeOid::new(
                run_git_stdout(
                    &req.worktree,
                    &["rev-parse", "--verify", &format!("{parent}^{{tree}}")],
                    None,
                    ErrorCode::ExternalGitDrift,
                )?
                .trim(),
            )?;
            if cand_tree != tree_before {
                return Err(AcddError::new(
                    ErrorCode::ExternalGitDrift,
                    format!("repack aborted before reset: {cand_tree} != {tree_before}"),
                ));
            }
            run_git_checked(
                &req.worktree,
                &["reset", "--hard", parent.as_str()],
                None,
                None,
                ErrorCode::ExternalGitDrift,
            )?;
            (parent, group_count)
        }
    };

    let final_tree = TreeOid::new(
        run_git_stdout(
            &req.worktree,
            &["rev-parse", "--verify", "HEAD^{tree}"],
            None,
            ErrorCode::ExternalGitDrift,
        )?
        .trim(),
    )?;
    if final_tree != tree_before {
        return Err(AcddError::new(ErrorCode::ExternalGitDrift, format!("repack violated T_final tree equivalence: expected {tree_before}, got {final_tree}")));
    }
    Ok(RepackWorktreeResp {
        head_before,
        head_after,
        final_tree,
        commit_count,
    })
}

fn append_missing_trailers(base_msg: &str, messages: &[String]) -> String {
    let mut seen = BTreeSet::new();
    let mut out = base_msg.to_owned();
    for line in messages.iter().flat_map(|m| m.lines()).map(str::trim) {
        if line.starts_with("Acdd-Integrated:")
            && seen.insert(line.to_owned())
            && !out.lines().any(|l| l.trim() == line)
        {
            out = format_message_with_trailer(&out, line);
        }
    }
    out
}

/// Marks which commits open a new `by_task` group: a changed task key starts a group, untagged
/// commits before/between tagged ones fold into the neighbouring task group, and untagged commits
/// after the last tagged commit collapse into one trailing polish group.
fn by_task_group_starts(keys: &[Option<String>]) -> Vec<bool> {
    let last_tagged = keys.iter().rposition(Option::is_some);
    let trailing_start = last_tagged.map_or(0, |l| l + 1);
    let mut prev: Option<&String> = None;
    keys.iter()
        .enumerate()
        .map(|(i, key)| {
            if i >= trailing_start {
                return i == trailing_start;
            }
            let started = key.as_ref().is_some_and(|k| prev.is_some_and(|p| p != k));
            prev = key.as_ref().or(prev);
            started
        })
        .collect()
}

fn extract_task_key_from_message(msg: &str) -> Option<String> {
    for line in msg.lines().map(str::trim) {
        if let Some(task) = line
            .strip_prefix("Acdd-Integrated:")
            .and_then(|r| r.trim().split('/').nth(1))
            .filter(|s| !s.is_empty())
        {
            return Some(task.to_owned());
        }
        if let Some(task) = line
            .strip_prefix("Acdd-Claim:")
            .and_then(|r| r.trim().split('/').nth(1))
            .and_then(|n| n.strip_prefix("task:"))
            .and_then(|s| s.split_once(':'))
            .map(|(t, _)| t)
            .filter(|s| !s.is_empty())
        {
            return Some(task.to_owned());
        }
    }
    None
}

fn commit_tree_with_parent(
    worktree: &Path,
    tree: &TreeOid,
    parent: &CommitOid,
    message: &str,
    identity_env: &[(&str, &str)],
) -> Result<CommitOid, AcddError> {
    let out = run_git_raw(
        worktree,
        &[
            "commit-tree",
            tree.as_str(),
            "-p",
            parent.as_str(),
            "-F",
            "-",
        ],
        None,
        identity_env,
        Some(message.as_bytes()),
    )?;
    if !out.status.success() {
        return Err(AcddError::new(
            ErrorCode::ExternalGitDrift,
            format!(
                "git commit-tree failed during repack: {}",
                String::from_utf8_lossy(&out.stderr).trim()
            ),
        ));
    }
    Ok(CommitOid::new(String::from_utf8_lossy(&out.stdout).trim())?)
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
    let ancestor = run_git_raw(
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
