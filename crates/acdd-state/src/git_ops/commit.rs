//! Scoped plumbing Git commits and crash-safe archive commits.

use super::exec::{
    commit_has_exact_trailer, ensure_non_empty_git_identity, failpoint_hit,
    first_commit_with_exact_trailer, format_message_with_trailer, run_git_checked, run_git_raw,
    run_git_stdout, sync_default_index_paths,
};
use super::snapshot::{
    blob_oid_at, collect_literal_scope_paths, guard_candidate_path, list_stage_entries,
    list_untracked_entries, remove_confined_file, TemporaryGitIndex,
};
use acdd_core::errors::{AcddError, ErrorCode};
use acdd_core::format::sha256_hex;
use acdd_core::fs::ScopedTempDir;
use acdd_core::fs::{atomic_write, checked_child, open_confined};
use acdd_core::ids::{CommitOid, RunId, TreeOid};
use acdd_core::path_policy::{normalize_rel_path, WorkspacePathPolicy};
use std::collections::BTreeMap;
use std::fs::{self, OpenOptions};
use std::io::Read;
use std::path::Path;

/// Parameters for creating a scoped commit with `Acdd-Claim` trailer.
#[derive(Debug, Clone)]
pub struct ScopedCommitReq {
    /// Worktree where the commit executes.
    pub worktree: std::path::PathBuf,
    /// Owning run identifier.
    pub run_id: RunId,
    /// Node identifier embedded in the `Acdd-Claim` trailer.
    pub node_id: String,
    /// Active claim revision embedded in the `Acdd-Claim` trailer.
    pub claim_revision: u32,
    /// Expected parent commit OID (`baseline_commit` / `HEAD`).
    pub base_head: CommitOid,
    /// Scoped paths (`scope ∪ extended_scope` + optional spec/archive paths) to include.
    pub admitted_scope: Vec<String>,
    /// Workspace path policy.
    pub path_policy: WorkspacePathPolicy,
    /// Commit subject/message body (excluding trailer).
    pub message: String,
    /// Explicitly permit committing on `main` / `master`.
    pub allow_main: bool,
}

/// Result of creating or idempotently recovering a scoped commit.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScopedCommitResp {
    /// New or recovered HEAD commit OID.
    pub committed_oid: Option<CommitOid>,
    /// Tree OID of the committed scoped state.
    pub committed_tree: TreeOid,
    /// `true` if a pre-existing `Acdd-Claim` commit was recovered idempotently after a crash.
    pub recovered_idempotently: bool,
}

/// Parameters for writing and optionally committing the final archive Markdown document.
#[derive(Debug, Clone)]
pub struct ArchiveCommitReq {
    /// Primary or run worktree root.
    pub worktree: std::path::PathBuf,
    /// Owning run identifier.
    pub run_id: RunId,
    /// Closing root gate node ID.
    pub node_id: String,
    /// Closing claim revision.
    pub claim_revision: u32,
    /// Base commit captured at run start (`run_base_head..HEAD` idempotency scan).
    pub run_base_head: Option<CommitOid>,
    /// Source specification path relative to `worktree` (removed on archive).
    pub spec_relpath: String,
    /// Target archive path relative to `worktree`.
    pub archive_relpath: String,
    /// Rendered archive Markdown bytes.
    pub rendered_archive_markdown: String,
    /// Expected SHA-256 digest of `rendered_archive_markdown`.
    pub rendered_archive_digest: String,
    /// Whether `save.post == SaveAction::Commit`.
    pub should_commit: bool,
    /// Explicitly permit committing on `main` / `master`.
    pub allow_main: bool,
    /// Commit message used when `should_commit == true`.
    pub commit_message: String,
}

/// Result of writing/committing the archive Markdown document.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ArchiveCommitResp {
    /// Archive relative path written on disk.
    pub archive_path: String,
    /// SHA-256 digest of the archive contents.
    pub archive_digest: String,
    /// Committed OID if committed.
    pub committed_oid: Option<CommitOid>,
    /// `true` if recovered idempotently from an interrupted archive commit.
    pub recovered_idempotently: bool,
}

/// Read the current `HEAD` commit OID in `worktree`.
pub fn current_head_commit(worktree: &Path) -> Result<CommitOid, AcddError> {
    let oid = run_git_stdout(
        worktree,
        &["rev-parse", "--verify", "HEAD"],
        None,
        ErrorCode::ExternalGitDrift,
    )?;
    CommitOid::new(oid).map_err(AcddError::from)
}

/// Read the current symbolic branch name (`None` when detached).
pub fn current_branch_name(worktree: &Path) -> Result<Option<String>, AcddError> {
    run_git_stdout(
        worktree,
        &["rev-parse", "--git-dir"],
        None,
        ErrorCode::ExternalGitDrift,
    )?;
    let out = run_git_raw(worktree, &["symbolic-ref", "-q", "HEAD"], None, &[], None)?;
    if out.status.success() {
        let full = String::from_utf8_lossy(&out.stdout).trim().to_owned();
        let short = full.strip_prefix("refs/heads/").unwrap_or(&full).to_owned();
        if short.is_empty() {
            Ok(None)
        } else {
            Ok(Some(short))
        }
    } else if out.status.code() == Some(1) {
        Ok(None)
    } else {
        Err(AcddError::new(
            ErrorCode::ExternalGitDrift,
            format!(
                "git symbolic-ref failed in '{}': {}",
                worktree.display(),
                String::from_utf8_lossy(&out.stderr).trim()
            ),
        ))
    }
}

/// Return `true` when `branch` is `main` or `master` (`refs/heads/{main,master}`).
pub fn is_protected_main_branch(branch: Option<&str>) -> bool {
    matches!(
        branch,
        Some("main" | "master" | "refs/heads/main" | "refs/heads/master")
    )
}

fn format_claim_trailer(run_id: &RunId, node_id: &str, claim_revision: u32) -> String {
    format!(
        "Acdd-Claim: {}/{}/{}",
        run_id.as_str(),
        node_id,
        claim_revision
    )
}

/// Return the tree OID of `commit_oid`.
pub(crate) fn commit_tree(worktree: &Path, commit_oid: &str) -> Result<TreeOid, AcddError> {
    let tree_spec = format!("{commit_oid}^{{tree}}");
    let tree_raw = run_git_stdout(
        worktree,
        &["rev-parse", "--verify", &tree_spec],
        None,
        ErrorCode::ExternalGitDrift,
    )?;
    TreeOid::new(tree_raw).map_err(AcddError::from)
}

/// If `HEAD` in `worktree` already carries the exact `Acdd-Claim` trailer for
/// `(run_id, node_id, claim_revision)` and has a single parent, return `Some(HEAD^)`.
pub(crate) fn head_parent_if_exact_claim_commit(
    worktree: &Path,
    run_id: &RunId,
    node_id: &str,
    claim_revision: u32,
) -> Result<Option<CommitOid>, AcddError> {
    let head = current_head_commit(worktree)?;
    let trailer = format_claim_trailer(run_id, node_id, claim_revision);
    if commit_has_exact_trailer(worktree, head.as_str(), &trailer)? {
        let (_, parent) = commit_tree_and_single_parent(worktree, head.as_str())?;
        return Ok(Some(parent));
    }
    Ok(None)
}

/// Create or idempotently recover a scoped plumbing commit while verifying the staged scoped subset matches `expected_scoped_tree`.
pub fn create_scoped_commit_with_expected(
    req: &ScopedCommitReq,
    expected_scoped_tree: Option<&TreeOid>,
) -> Result<ScopedCommitResp, AcddError> {
    let claim_trailer = format_claim_trailer(&req.run_id, &req.node_id, req.claim_revision);

    ensure_branch_writable(&req.worktree, req.allow_main)?;
    let actual_head = current_head_commit(&req.worktree)?;

    let (temp_index, idx_dir) = TemporaryGitIndex::create_temp(&req.worktree)?;
    temp_index.read_tree(req.base_head.as_str())?;

    let staged = list_stage_entries(&req.worktree, Some(&temp_index.index_path))?;
    let worktree_staged = list_stage_entries(&req.worktree, None)?;
    let untracked = list_untracked_entries(&req.worktree)?;

    let mut candidates: BTreeMap<String, Option<String>> = BTreeMap::new();
    if actual_head != req.base_head
        && commit_tree_and_single_parent(&req.worktree, actual_head.as_str())
            .is_ok_and(|(_, parent)| parent == req.base_head)
        && commit_has_exact_trailer(&req.worktree, actual_head.as_str(), &claim_trailer)?
    {
        for path in diff_tree_paths(&req.worktree, req.base_head.as_str(), actual_head.as_str())? {
            candidates.entry(path).or_insert(None);
        }
    }
    for (path, (mode, _oid)) in staged {
        candidates.insert(path, Some(mode));
    }
    for (path, (mode, _oid)) in worktree_staged {
        candidates.insert(path, Some(mode));
    }
    for raw in untracked {
        let is_dir_entry = raw.ends_with('/');
        let Some(norm) = normalize_rel_path(raw.trim_end_matches('/')) else {
            continue;
        };
        if is_dir_entry && req.worktree.join(&norm).join(".git").exists() {
            let admitted = req.path_policy.is_candidate_included(&norm)
                && req
                    .path_policy
                    .is_scope_admitted(&norm, &req.admitted_scope);
            if admitted {
                return Err(AcddError::new(
                    ErrorCode::ExternalGitDrift,
                    format!(
                        "nested git repository/submodule '{norm}' is not permitted in scoped commit"
                    ),
                ));
            }
            continue;
        }
        candidates.entry(norm).or_insert(None);
    }
    collect_literal_scope_paths(&req.worktree, &req.admitted_scope, &mut candidates);

    let mut to_stage = Vec::new();
    let mut to_remove = Vec::new();
    for (norm, index_mode) in candidates {
        if !req.path_policy.is_candidate_included(&norm)
            || !req
                .path_policy
                .is_scope_admitted(&norm, &req.admitted_scope)
        {
            continue;
        }
        guard_candidate_path(
            &req.worktree,
            &norm,
            index_mode.as_deref(),
            &req.path_policy,
        )?;
        match fs::symlink_metadata(req.worktree.join(&norm)) {
            Ok(meta) => {
                if !meta.is_dir() {
                    to_stage.push(norm);
                }
            }
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
                if index_mode.is_some() {
                    to_remove.push(norm);
                }
            }
            Err(err) => {
                return Err(AcddError::new(
                    ErrorCode::ExternalGitDrift,
                    format!("failed inspecting scoped path '{norm}': {err}"),
                ));
            }
        }
    }

    temp_index.remove_paths(&to_remove)?;
    temp_index.stage_paths(&to_stage)?;
    let expected_tree = temp_index.write_tree()?;

    if let Some(expected_scoped) = expected_scoped_tree {
        let staged_entries = list_stage_entries(&req.worktree, Some(&temp_index.index_path))?;
        let mut index_info = String::new();
        for (path, (mode, oid)) in staged_entries {
            if !req.path_policy.is_candidate_included(&path)
                || !req
                    .path_policy
                    .is_scope_admitted(&path, &req.admitted_scope)
            {
                continue;
            }
            index_info.push_str(&mode);
            index_info.push_str(" blob ");
            index_info.push_str(&oid);
            index_info.push('\t');
            index_info.push_str(&path);
            index_info.push('\0');
        }
        let (scoped_idx, _scoped_dir) = TemporaryGitIndex::create_temp(&req.worktree)?;
        scoped_idx.read_tree("--empty")?;
        if !index_info.is_empty() {
            let out = run_git_raw(
                &req.worktree,
                &["update-index", "-z", "--index-info"],
                Some(&scoped_idx.index_path),
                &[],
                Some(index_info.as_bytes()),
            )?;
            if !out.status.success() {
                return Err(AcddError::new(
                    ErrorCode::ExternalGitDrift,
                    format!(
                        "failed verifying staged scoped tree via update-index: {}",
                        String::from_utf8_lossy(&out.stderr).trim()
                    ),
                ));
            }
        }
        let staged_scoped_tree = scoped_idx.write_tree()?;
        if &staged_scoped_tree != expected_scoped {
            return Err(AcddError::new(
                ErrorCode::TaskCandidateMismatch,
                format!(
                    "working tree changed before scoped commit (expected scoped tree {}, got {})",
                    expected_scoped, staged_scoped_tree
                ),
            ));
        }
    }

    if actual_head != req.base_head {
        if let Ok((head_tree, head_parent)) =
            commit_tree_and_single_parent(&req.worktree, actual_head.as_str())
        {
            if head_tree == expected_tree
                && head_parent == req.base_head
                && commit_has_exact_trailer(&req.worktree, actual_head.as_str(), &claim_trailer)?
            {
                let changed =
                    diff_tree_paths(&req.worktree, req.base_head.as_str(), actual_head.as_str())?;
                sync_default_index_paths(&req.worktree, actual_head.as_str(), &changed)?;
                return Ok(ScopedCommitResp {
                    committed_oid: Some(actual_head),
                    committed_tree: expected_tree,
                    recovered_idempotently: true,
                });
            }
        }
        return Err(AcddError::new(
            ErrorCode::ExternalGitDrift,
            format!(
                "HEAD '{}' drifted from expected base_head '{}' without a matching Acdd-Claim commit",
                actual_head, req.base_head
            ),
        ));
    }

    let full_msg = format_message_with_trailer(&req.message, &claim_trailer);
    let committed_oid = commit_temp_index(
        &req.worktree,
        temp_index,
        idx_dir,
        &req.base_head,
        &expected_tree,
        &full_msg,
    )?;

    Ok(ScopedCommitResp {
        committed_oid: Some(committed_oid),
        committed_tree: expected_tree,
        recovered_idempotently: false,
    })
}

/// Commit the working-tree contents of `paths` onto `HEAD` in `worktree` without a claim trailer,
/// returning `None` when every path is already clean against `HEAD`.
pub fn commit_paths_onto_head(
    worktree: &Path,
    paths: &[String],
    message: &str,
) -> Result<Option<CommitOid>, AcddError> {
    let rels: Vec<&str> = paths.iter().map(String::as_str).collect();
    let clean = acdd_core::git::git_paths_clean_against_head(worktree, &rels).map_err(|err| {
        AcddError::new(
            ErrorCode::ExternalGitDrift,
            format!("failed inspecting {paths:?} status: {err:#}"),
        )
    })?;
    if clean {
        return Ok(None);
    }
    ensure_branch_writable(worktree, false)?;
    let base_head = current_head_commit(worktree)?;
    let (temp_index, idx_dir) = TemporaryGitIndex::create_temp(worktree)?;
    temp_index.read_tree(base_head.as_str())?;
    temp_index.stage_paths(paths)?;
    let tree = temp_index.write_tree()?;
    commit_temp_index(worktree, temp_index, idx_dir, &base_head, &tree, message).map(Some)
}

/// Write `archive_relpath` (confined + atomic), optionally commit, or idempotently recover after crash.
pub fn archive_spec_with_git(req: &ArchiveCommitReq) -> Result<ArchiveCommitResp, AcddError> {
    let Some(norm_spec) = normalize_rel_path(&req.spec_relpath) else {
        return Err(AcddError::new(
            ErrorCode::WorkflowSchemaInvalid,
            format!("invalid spec relative path '{}'", req.spec_relpath),
        ));
    };
    let Some(norm_archive) = normalize_rel_path(&req.archive_relpath) else {
        return Err(AcddError::new(
            ErrorCode::WorkflowSchemaInvalid,
            format!("invalid archive relative path '{}'", req.archive_relpath),
        ));
    };

    let expected_digest = sha256_hex(req.rendered_archive_markdown.as_bytes());
    if expected_digest != req.rendered_archive_digest {
        return Err(AcddError::new(
            ErrorCode::WorkflowSchemaInvalid,
            format!(
                "rendered_archive_digest mismatch: expected '{expected_digest}', got '{}'",
                req.rendered_archive_digest
            ),
        ));
    }

    let rewritten = prepare_archive_link_rewrites(
        &req.worktree,
        &norm_spec,
        &norm_archive,
        &req.rendered_archive_markdown,
    )?;
    let final_archive_md = rewritten.archive_markdown;
    let final_archive_digest = sha256_hex(final_archive_md.as_bytes());

    let claim_trailer = format!(
        "Acdd-Claim: {}/{}/{}",
        req.run_id.as_str(),
        req.node_id,
        req.claim_revision
    );
    let archive_abs = checked_child(&req.worktree, Path::new(&norm_archive)).map_err(|err| {
        AcddError::new(
            ErrorCode::ExternalGitDrift,
            format!("archive path '{norm_archive}' failed confinement check: {err}"),
        )
    })?;

    let will_commit = req.should_commit;
    if will_commit {
        if let Some(existing_oid) =
            find_claim_commit_in_range(&req.worktree, req.run_base_head.as_ref(), &claim_trailer)?
        {
            let archive_on_disk = archive_abs.is_file();
            let archive_in_commit =
                blob_oid_at(&req.worktree, existing_oid.as_str(), &norm_archive)?.is_some();
            if archive_on_disk || archive_in_commit {
                if !archive_on_disk {
                    atomic_write(&archive_abs, final_archive_md.as_bytes(), false).map_err(
                        |err| {
                            AcddError::new(
                                ErrorCode::ExternalGitDrift,
                                format!("failed re-materializing '{norm_archive}' on retry: {err}"),
                            )
                        },
                    )?;
                }
                remove_confined_file(&req.worktree, &norm_spec)?;
                if existing_oid == current_head_commit(&req.worktree)? {
                    let changed = diff_tree_paths(
                        &req.worktree,
                        &format!("{existing_oid}^1"),
                        existing_oid.as_str(),
                    )
                    .unwrap_or_default();
                    let _ =
                        sync_default_index_paths(&req.worktree, existing_oid.as_str(), &changed);
                }
                return Ok(ArchiveCommitResp {
                    archive_path: norm_archive,
                    archive_digest: final_archive_digest,
                    committed_oid: Some(existing_oid),
                    recovered_idempotently: true,
                });
            }
        }
    } else if matches!(fs::symlink_metadata(&archive_abs), Ok(m) if m.is_file()) {
        let mut opts = OpenOptions::new();
        opts.read(true);
        if let Ok(mut file) = open_confined(&req.worktree, Path::new(&norm_archive), &mut opts) {
            let mut bytes = Vec::new();
            if file.read_to_end(&mut bytes).is_ok() && sha256_hex(&bytes) == final_archive_digest {
                return Ok(ArchiveCommitResp {
                    archive_path: norm_archive,
                    archive_digest: final_archive_digest,
                    committed_oid: None,
                    recovered_idempotently: true,
                });
            }
        }
    }

    if will_commit {
        ensure_branch_writable(&req.worktree, req.allow_main)?;
    }

    let archive_existed_before = fs::symlink_metadata(&archive_abs).is_ok();
    let archive_tracked_before = if will_commit {
        blob_oid_at(&req.worktree, "HEAD", &norm_archive)?.is_some()
    } else {
        false
    };

    atomic_write(&archive_abs, final_archive_md.as_bytes(), false).map_err(|e| {
        AcddError::new(
            ErrorCode::ExternalGitDrift,
            format!("failed writing archive '{norm_archive}': {e}"),
        )
    })?;
    for doc in &rewritten.updated_docs {
        let abs = checked_child(&req.worktree, Path::new(&doc.relpath)).map_err(|e| {
            AcddError::new(
                ErrorCode::ExternalGitDrift,
                format!("doc '{}' confinement: {e}", doc.relpath),
            )
        })?;
        atomic_write(&abs, doc.updated.as_bytes(), false).map_err(|e| {
            AcddError::new(
                ErrorCode::ExternalGitDrift,
                format!("failed writing doc '{}': {e}", doc.relpath),
            )
        })?;
    }
    failpoint_hit("archive_after_write");

    if will_commit {
        let rollback_writes = || {
            if !archive_existed_before && !archive_tracked_before {
                let _ = remove_confined_file(&req.worktree, &norm_archive);
            }
            for doc in &rewritten.updated_docs {
                if let Ok(abs) = checked_child(&req.worktree, Path::new(&doc.relpath)) {
                    let _ = atomic_write(&abs, doc.original.as_bytes(), false);
                }
            }
        };
        let mut stage_list = vec![norm_archive.clone()];
        stage_list.extend(rewritten.updated_docs.iter().map(|d| d.relpath.clone()));
        let base_head = current_head_commit(&req.worktree)?;
        let (temp_index, idx_dir) = TemporaryGitIndex::create_temp(&req.worktree)?;
        if let Err(err) = (|| -> Result<TreeOid, AcddError> {
            temp_index.read_tree(base_head.as_str())?;
            temp_index.stage_paths(&stage_list)?;
            temp_index.remove_paths(std::slice::from_ref(&norm_spec))?;
            temp_index.write_tree()
        })() {
            rollback_writes();
            return Err(err);
        }
        let expected_tree = temp_index.write_tree()?;
        let full_msg = format_message_with_trailer(&req.commit_message, &claim_trailer);
        let committed_oid = match commit_temp_index(
            &req.worktree,
            temp_index,
            idx_dir,
            &base_head,
            &expected_tree,
            &full_msg,
        ) {
            Ok(oid) => oid,
            Err(err) => {
                rollback_writes();
                return Err(err);
            }
        };
        failpoint_hit("archive_after_commit");
        remove_confined_file(&req.worktree, &norm_spec)?;
        return Ok(ArchiveCommitResp {
            archive_path: norm_archive,
            archive_digest: final_archive_digest,
            committed_oid: Some(committed_oid),
            recovered_idempotently: false,
        });
    }

    Ok(ArchiveCommitResp {
        archive_path: norm_archive,
        archive_digest: final_archive_digest,
        committed_oid: None,
        recovered_idempotently: false,
    })
}

fn ensure_branch_writable(worktree: &Path, allow_main: bool) -> Result<(), AcddError> {
    let branch = current_branch_name(worktree)?;
    if !allow_main && is_protected_main_branch(branch.as_deref()) {
        return Err(AcddError::new(
            ErrorCode::MainBranchProtected,
            format!(
                "refusing to commit onto protected branch '{}'; pass --allow-main to override",
                branch.as_deref().unwrap_or("main")
            ),
        ));
    }
    Ok(())
}

fn commit_temp_index(
    worktree: &Path,
    temp_index: TemporaryGitIndex,
    idx_dir: ScopedTempDir,
    base_head: &CommitOid,
    expected_tree: &TreeOid,
    commit_message: &str,
) -> Result<CommitOid, AcddError> {
    let identity_env = ensure_non_empty_git_identity(worktree);
    drop((temp_index, idx_dir));
    let out = run_git_raw(
        worktree,
        &[
            "commit-tree",
            expected_tree.as_str(),
            "-p",
            base_head.as_str(),
            "-F",
            "-",
        ],
        None,
        &identity_env,
        Some(commit_message.as_bytes()),
    )?;
    if !out.status.success() {
        return Err(AcddError::new(
            ErrorCode::ExternalGitDrift,
            format!(
                "git commit-tree failed: {}",
                String::from_utf8_lossy(&out.stderr).trim()
            ),
        ));
    }
    let new_head = CommitOid::new(String::from_utf8_lossy(&out.stdout).trim())?;
    run_git_checked(
        worktree,
        &["update-ref", "HEAD", new_head.as_str(), base_head.as_str()],
        None,
        None,
        ErrorCode::ExternalGitDrift,
    )?;
    failpoint_hit("git_commit_after_update_ref");

    let changed = diff_tree_paths(worktree, base_head.as_str(), new_head.as_str())?;
    sync_default_index_paths(worktree, new_head.as_str(), &changed)?;
    failpoint_hit("git_commit_after_index_sync");
    Ok(new_head)
}

fn commit_tree_and_single_parent(
    worktree: &Path,
    commit_oid: &str,
) -> Result<(TreeOid, CommitOid), AcddError> {
    let parents_line = run_git_stdout(
        worktree,
        &["rev-list", "--parents", "-n", "1", commit_oid],
        None,
        ErrorCode::ExternalGitDrift,
    )?;
    let fields: Vec<&str> = parents_line.split_whitespace().collect();
    if fields.len() != 2 {
        return Err(AcddError::new(
            ErrorCode::ExternalGitDrift,
            format!("commit '{commit_oid}' does not have exactly one parent"),
        ));
    }
    Ok((
        commit_tree(worktree, commit_oid)?,
        CommitOid::new(fields[1])?,
    ))
}

fn diff_tree_paths(worktree: &Path, base: &str, new: &str) -> Result<Vec<String>, AcddError> {
    let out = run_git_checked(
        worktree,
        &[
            "diff-tree",
            "--no-commit-id",
            "--name-only",
            "--no-renames",
            "-r",
            "-z",
            base,
            new,
        ],
        None,
        None,
        ErrorCode::ExternalGitDrift,
    )?;
    let mut paths = Vec::new();
    for raw in out.stdout.split(|b| *b == 0).filter(|r| !r.is_empty()) {
        let s = String::from_utf8_lossy(raw);
        if let Some(norm) = normalize_rel_path(&s) {
            paths.push(norm);
        }
    }
    Ok(paths)
}

pub(crate) fn find_claim_commit_in_range(
    worktree: &Path,
    run_base_head: Option<&CommitOid>,
    claim_trailer: &str,
) -> Result<Option<CommitOid>, AcddError> {
    let rev_out = if let Some(base) = run_base_head {
        let range = format!("{base}..HEAD");
        run_git_raw(worktree, &["rev-list", &range], None, &[], None)?
    } else {
        run_git_raw(worktree, &["rev-list", "-n", "16", "HEAD"], None, &[], None)?
    };
    if !rev_out.status.success() {
        return Ok(None);
    }
    first_commit_with_exact_trailer(worktree, &rev_out.stdout, claim_trailer)
}

struct RewrittenDoc {
    relpath: String,
    original: String,
    updated: String,
}

struct PreparedArchiveRewrites {
    archive_markdown: String,
    updated_docs: Vec<RewrittenDoc>,
}

fn prepare_archive_link_rewrites(
    worktree: &Path,
    norm_spec: &str,
    norm_archive: &str,
    archive_markdown: &str,
) -> Result<PreparedArchiveRewrites, AcddError> {
    let spec_dir = norm_spec.rfind('/').map_or("", |i| &norm_spec[..i]);
    let archive_dir = norm_archive.rfind('/').map_or("", |i| &norm_archive[..i]);
    let mut errors = Vec::new();

    let archive_markdown = process_markdown_links(archive_markdown, |line_no, path_part| {
        let new_path = if spec_dir == archive_dir {
            path_part.to_owned()
        } else if let Some(res) = resolve_rel_from_dir(spec_dir, path_part) {
            relative_path_between(
                archive_dir,
                if res == norm_spec { norm_archive } else { &res },
            )
        } else {
            path_part.to_owned()
        };
        check_archive_link(
            worktree,
            norm_archive,
            line_no,
            archive_dir,
            &new_path,
            true,
            norm_spec,
            norm_archive,
            &mut errors,
        );
        (new_path != path_part).then_some(new_path)
    });

    let mut candidate_docs = Vec::new();
    if fs::symlink_metadata(worktree.join("ROADMAP.md")).is_ok_and(|m| m.is_file()) {
        candidate_docs.push("ROADMAP.md".to_owned());
    }
    let spec_dir_abs = if spec_dir.is_empty() {
        worktree.to_path_buf()
    } else {
        worktree.join(spec_dir)
    };
    if let Ok(entries) = fs::read_dir(&spec_dir_abs) {
        let mut siblings: Vec<String> = entries
            .filter_map(Result::ok)
            .filter(|e| e.file_type().is_ok_and(|ft| ft.is_file()))
            .filter_map(|e| e.file_name().into_string().ok())
            .filter(|n| n.ends_with(".md"))
            .map(|n| {
                if spec_dir.is_empty() {
                    n
                } else {
                    format!("{spec_dir}/{n}")
                }
            })
            .filter(|rel| rel != norm_spec && rel != norm_archive)
            .collect();
        siblings.sort();
        candidate_docs.extend(siblings);
    }

    let mut updated_docs = Vec::new();
    for doc_rel in candidate_docs {
        let Ok(original) = acdd_core::fs::read_confined_utf8(worktree, Path::new(&doc_rel)) else {
            continue;
        };
        let doc_dir = doc_rel.rfind('/').map_or("", |i| &doc_rel[..i]);
        let updated = process_markdown_links(&original, |line_no, path_part| {
            let rewritten = resolve_rel_from_dir(doc_dir, path_part)
                .filter(|r| r == norm_spec)
                .map(|_| relative_path_between(doc_dir, norm_archive));
            let effective = rewritten.as_deref().unwrap_or(path_part);
            check_archive_link(
                worktree,
                &doc_rel,
                line_no,
                doc_dir,
                effective,
                false,
                norm_spec,
                norm_archive,
                &mut errors,
            );
            rewritten
        });
        if updated != original {
            updated_docs.push(RewrittenDoc {
                relpath: doc_rel,
                original,
                updated,
            });
        }
    }

    if !errors.is_empty() {
        return Err(AcddError::new(
            ErrorCode::ExternalGitDrift,
            format!(
                "post-archive docs check failed with broken relative links: {}",
                errors.join("; ")
            ),
        ));
    }
    Ok(PreparedArchiveRewrites {
        archive_markdown,
        updated_docs,
    })
}

fn resolve_rel_from_dir(base_dir: &str, rel_target: &str) -> Option<String> {
    let mut parts: Vec<&str> = base_dir.split('/').filter(|s| !s.is_empty()).collect();
    for seg in rel_target.split('/') {
        match seg {
            "" | "." => {}
            ".." => {
                parts.pop()?;
            }
            other => parts.push(other),
        }
    }
    Some(parts.join("/"))
}

fn relative_path_between(from_dir: &str, to_path: &str) -> String {
    let from_parts: Vec<&str> = from_dir.split('/').filter(|s| !s.is_empty()).collect();
    let to_parts: Vec<&str> = to_path.split('/').filter(|s| !s.is_empty()).collect();
    let common = from_parts
        .iter()
        .zip(to_parts.iter())
        .take_while(|(a, b)| a == b)
        .count();
    let mut out = vec![".."; from_parts.len() - common];
    out.extend_from_slice(&to_parts[common..]);
    if out.is_empty() {
        ".".to_owned()
    } else {
        out.join("/")
    }
}

#[allow(clippy::too_many_arguments)]
fn check_archive_link(
    worktree: &Path,
    doc_relpath: &str,
    line_no: usize,
    doc_dir: &str,
    path_part: &str,
    is_archive: bool,
    norm_spec: &str,
    norm_archive: &str,
    errors: &mut Vec<String>,
) {
    match resolve_rel_from_dir(doc_dir, path_part) {
        None => errors.push(format!(
            "{doc_relpath}:{line_no}: link escapes workspace '{path_part}'"
        )),
        Some(r) if r == norm_spec => errors.push(format!(
            "{doc_relpath}:{line_no}: dangling link '{path_part}'"
        )),
        Some(r)
            if r != norm_archive
                && (!is_archive || acdd_core::fs::is_doc_path(&r))
                && !checked_child(worktree, Path::new(&r)).is_ok_and(|p| p.exists()) =>
        {
            errors.push(format!(
                "{doc_relpath}:{line_no}: missing target '{path_part}'"
            ));
        }
        _ => {}
    }
}

fn process_markdown_links(
    text: &str,
    mut on_link: impl FnMut(usize, &str) -> Option<String>,
) -> String {
    let mut out = String::with_capacity(text.len());
    let (mut in_fence, mut fence_ch) = (false, b'`');
    for (idx, line) in text.split_inclusive('\n').enumerate() {
        let t = line.trim_start();
        if let Some(fc) = t
            .starts_with("```")
            .then_some(b'`')
            .or_else(|| t.starts_with("~~~").then_some(b'~'))
        {
            if !in_fence {
                in_fence = true;
                fence_ch = fc;
            } else if fc == fence_ch {
                in_fence = false;
            }
            out.push_str(line);
            continue;
        }
        if in_fence {
            out.push_str(line);
            continue;
        }
        let bytes = line.as_bytes();
        let (mut i, mut in_code) = (0usize, false);
        while i < bytes.len() {
            if bytes[i] == b'`' {
                in_code = !in_code;
                out.push('`');
                i += 1;
                continue;
            }
            if !in_code && bytes[i] == b']' && bytes.get(i + 1) == Some(&b'(') {
                if let Some(close) = bytes[i + 2..].iter().position(|&b| b == b')') {
                    let inner = &line[i + 2..i + 2 + close];
                    let trimmed = inner.trim();
                    let (url_part, tail) = trimmed
                        .find(char::is_whitespace)
                        .map_or((trimmed, ""), |w| (&trimmed[..w], &trimmed[w..]));
                    let (wrap, raw) = url_part
                        .strip_prefix('<')
                        .and_then(|s| s.strip_suffix('>'))
                        .map_or((false, url_part), |u| (true, u));
                    let (pq, frag) = raw.find('#').map_or((raw, ""), |p| (&raw[..p], &raw[p..]));
                    let (path, query) = pq.find('?').map_or((pq, ""), |p| (&pq[..p], &pq[p..]));
                    let is_ext = trimmed.starts_with('#')
                        || trimmed.starts_with('/')
                        || trimmed.split_once(':').is_some_and(|(s, _)| {
                            !s.is_empty()
                                && s.bytes().all(|b| {
                                    b.is_ascii_alphanumeric() || matches!(b, b'+' | b'-' | b'.')
                                })
                        });
                    out.push_str("](");
                    if !path.is_empty() && !is_ext {
                        if let Some(rep) = on_link(idx + 1, path) {
                            if wrap {
                                out.push('<');
                            }
                            out.push_str(&rep);
                            out.push_str(query);
                            out.push_str(frag);
                            if wrap {
                                out.push('>');
                            }
                            out.push_str(tail);
                        } else {
                            out.push_str(inner);
                        }
                    } else {
                        out.push_str(inner);
                    }
                    out.push(')');
                    i += close + 3;
                    continue;
                }
            }
            let clen = line[i..].chars().next().map_or(1, char::len_utf8);
            out.push_str(&line[i..i + clen]);
            i += clen;
        }
    }
    out
}
