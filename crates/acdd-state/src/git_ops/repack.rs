//! Fail-closed worktree-only history repacking for `save: handoff`.

use super::commit::{
    current_branch_name, current_head_commit, ensure_non_empty_git_identity,
    format_message_with_trailer, is_protected_main_branch,
};
use super::exec::{run_git_checked, run_git_output, run_git_stdout};
use super::integrate::{abort_in_progress_git_ops, git_dir_path};
use crate::workflow::schema::HandoffRepackMode;
use acdd_core::contracts::ids::CommitOid;
use acdd_core::contracts::ids::TreeOid;
use acdd_core::errors::{AcddError, ErrorCode};
use acdd_core::git::GitWorktree;
use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};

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
    let tree_before = git_tree_oid(&req.worktree, "HEAD^{tree}")?;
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

    validate_repack_preconditions(req)?;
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
            let out = run_git_output(
                &req.worktree,
                &[
                    "-c",
                    "commit.gpgsign=false",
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
                let abort_note =
                    match run_git_output(&req.worktree, &["rebase", "--abort"], None, &[], None) {
                        Ok(ab) if !ab.status.success() => format!(
                            "; rebase --abort failed: {}",
                            String::from_utf8_lossy(&ab.stderr).trim()
                        ),
                        Err(e) => format!("; rebase --abort error: {e}"),
                        Ok(_) => String::new(),
                    };
                return Err(AcddError::new(
                    ErrorCode::ExternalGitDrift,
                    format!(
                        "linear repack rebase failed: {}{abort_note}",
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
            repack_squash_or_last(req, &commits, &tree_before, &identity_env)?
        }
        HandoffRepackMode::ByTask => {
            repack_by_task(req, &commits, &head_before, &tree_before, &identity_env)?
        }
    };

    let final_tree = git_tree_oid(&req.worktree, "HEAD^{tree}")?;
    if final_tree != tree_before {
        return Err(AcddError::new(
            ErrorCode::ExternalGitDrift,
            format!("repack violated T_final tree equivalence: expected {tree_before}, got {final_tree}"),
        ));
    }
    Ok(RepackWorktreeResp {
        head_before,
        head_after,
        final_tree,
        commit_count,
    })
}

fn git_tree_oid(worktree: &Path, spec: &str) -> Result<TreeOid, AcddError> {
    let out = run_git_stdout(
        worktree,
        &["rev-parse", "--verify", spec],
        None,
        ErrorCode::ExternalGitDrift,
    )?;
    TreeOid::new(out.trim()).map_err(AcddError::from)
}

fn validate_repack_preconditions(req: &RepackWorktreeReq) -> Result<(), AcddError> {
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
            return Err(AcddError::new(
                ErrorCode::ExternalGitDrift,
                "repack is only permitted inside an isolated linked worktree; pass --allow-main to override",
            ));
        }
    }
    if !GitWorktree::new(&req.worktree)
        .is_clean()
        .map_err(|e| AcddError::new(ErrorCode::ExternalGitDrift, e.to_string()))?
    {
        return Err(AcddError::new(
            ErrorCode::ExternalGitDrift,
            "refusing to repack dirty worktree; commit or clean changes first",
        ));
    }
    if !run_git_output(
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
    Ok(())
}

fn repack_squash_or_last(
    req: &RepackWorktreeReq,
    commits: &[CommitOid],
    tree_before: &TreeOid,
    identity_env: &[(&str, &str)],
) -> Result<(CommitOid, usize), AcddError> {
    let oid_refs: Vec<&CommitOid> = commits.iter().collect();
    let msgs: Vec<String> = GitWorktree::new(&req.worktree)
        .commits_batch(&oid_refs)
        .map_err(|e| AcddError::new(ErrorCode::ExternalGitDrift, e.to_string()))?
        .into_iter()
        .map(|info| info.body)
        .collect();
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
        tree_before,
        &req.base_commit,
        &full_msg,
        identity_env,
    )?;
    run_git_checked(
        &req.worktree,
        &["reset", "--hard", new_oid.as_str()],
        None,
        None,
        ErrorCode::ExternalGitDrift,
    )?;
    Ok((new_oid, 1))
}

fn repack_by_task(
    req: &RepackWorktreeReq,
    commits: &[CommitOid],
    head_before: &CommitOid,
    tree_before: &TreeOid,
    identity_env: &[(&str, &str)],
) -> Result<(CommitOid, usize), AcddError> {
    let oid_refs: Vec<&CommitOid> = commits.iter().collect();
    let entries: Vec<(TreeOid, String)> = GitWorktree::new(&req.worktree)
        .commits_batch(&oid_refs)
        .map_err(|e| AcddError::new(ErrorCode::ExternalGitDrift, e.to_string()))?
        .into_iter()
        .map(|info| (info.tree, info.body))
        .collect();
    let keys: Vec<_> = entries
        .iter()
        .map(|(_, m)| extract_task_key_from_message(m))
        .collect();
    let group_starts = by_task_group_starts(&keys);
    let has_merge = run_git_stdout(
        &req.worktree,
        &[
            "rev-list",
            "--merges",
            "--count",
            &format!("{}..HEAD", req.base_commit),
        ],
        None,
        ErrorCode::ExternalGitDrift,
    )?
    .trim()
    .parse::<usize>()
    .unwrap_or(1)
        > 0;
    // Index 0 always opens the first group (`by_task_group_starts` returns `false` at 0 for tagged commits).
    if !has_merge && group_starts.iter().skip(1).all(|&s| s) {
        return Ok((head_before.clone(), commits.len()));
    }
    let mut groups: Vec<(TreeOid, Vec<String>)> = Vec::new();
    for ((tree, msg), starts) in entries.into_iter().zip(group_starts) {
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
        parent =
            commit_tree_with_parent(&req.worktree, &group_tree, &parent, &full_msg, identity_env)?;
    }
    let cand_tree = git_tree_oid(&req.worktree, &format!("{parent}^{{tree}}"))?;
    if cand_tree != *tree_before {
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
    Ok((parent, group_count))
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
    let out = run_git_output(
        worktree,
        &[
            "commit-tree",
            tree.as_str(),
            "--no-gpg-sign",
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
