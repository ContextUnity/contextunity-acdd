//! Scoped plumbing Git commits and crash-safe archive commits.

use super::archive_links::{prepare_archive_link_rewrites, RewrittenDoc};
use super::candidates::{
    collect_literal_scope_paths, guard_candidate_path, list_stage_entries, list_untracked_entries,
};
use super::exec::{run_git_checked, run_git_output, run_git_stdout};
use super::snapshot::blob_oid_at;
use super::temp_index::{remove_confined_file, TemporaryGitIndex};
use acdd_core::contracts::ids::{CommitOid, RunId, TreeOid};
use acdd_core::errors::{AcddError, ErrorCode};
use acdd_core::format::hash::sha256_hex;
use acdd_core::fs::confined_dir::ConfinedDir;
use acdd_core::fs::confined_io::{checked_child, open_confined};
use acdd_core::fs::temp::ScopedTempDir;
use acdd_core::git::GitWorktree;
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
    pub node_id: acdd_core::contracts::ids::NodeId,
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
    pub node_id: acdd_core::contracts::ids::NodeId,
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
    acdd_core::git::GitWorktree::new(worktree)
        .resolve_commit("HEAD")
        .map_err(|e| drift_err(e.to_string()))
}

/// Read the current `HEAD` commit OID, returning `Ok(None)` only for a confirmed unborn `HEAD`.
pub(crate) fn current_head_commit_opt(worktree: &Path) -> Result<Option<CommitOid>, AcddError> {
    acdd_core::git::GitWorktree::new(worktree)
        .head_oid()
        .map_err(|e| {
            drift_err(format!(
                "failed to read HEAD in '{}': {e}",
                worktree.display()
            ))
        })
}

/// Read the current symbolic branch name (`None` when detached).
pub(crate) fn current_branch_name(worktree: &Path) -> Result<Option<String>, AcddError> {
    run_git_stdout(
        worktree,
        &["rev-parse", "--git-dir"],
        None,
        ErrorCode::ExternalGitDrift,
    )?;
    let out = run_git_output(worktree, &["symbolic-ref", "-q", "HEAD"], None, &[], None)?;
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
pub(crate) fn is_protected_main_branch(branch: Option<&str>) -> bool {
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
    let claim_trailer = format_claim_trailer(&req.run_id, req.node_id.as_str(), req.claim_revision);

    ensure_branch_writable(&req.worktree, req.allow_main)?;
    let actual_head = current_head_commit(&req.worktree)?;

    let (temp_index, idx_dir) = TemporaryGitIndex::create_temp(&req.worktree)?;
    temp_index.read_tree(req.base_head.as_str())?;

    let candidates =
        collect_scoped_commit_candidates(req, &temp_index, &actual_head, &claim_trailer)?;
    let (to_stage, to_remove) = partition_scoped_candidates(req, candidates)?;

    temp_index.remove_paths(&to_remove)?;
    temp_index.update_paths(&["add", "-f", "--"], &to_stage)?;
    let expected_tree = temp_index.write_tree()?;

    if let Some(expected_scoped) = expected_scoped_tree {
        verify_staged_scoped_tree(req, &temp_index, expected_scoped)?;
    }

    if actual_head != req.base_head {
        return recover_or_reject_drifted_head(req, actual_head, expected_tree, &claim_trailer);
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

fn drift_err(msg: impl Into<String>) -> AcddError {
    AcddError::new(ErrorCode::ExternalGitDrift, msg.into())
}

fn schema_err(msg: impl Into<String>) -> AcddError {
    AcddError::new(ErrorCode::WorkflowSchemaInvalid, msg.into())
}

fn collect_scoped_commit_candidates(
    req: &ScopedCommitReq,
    temp_index: &TemporaryGitIndex,
    actual_head: &CommitOid,
    claim_trailer: &str,
) -> Result<BTreeMap<String, Option<String>>, AcddError> {
    let staged = list_stage_entries(&req.worktree, Some(&temp_index.index_path))?;
    let worktree_staged = list_stage_entries(&req.worktree, None)?;
    let untracked = list_untracked_entries(&req.worktree)?;

    let mut candidates: BTreeMap<String, Option<String>> = BTreeMap::new();
    if actual_head != &req.base_head
        && commit_tree_and_single_parent(&req.worktree, actual_head.as_str())
            .is_ok_and(|(_, parent)| parent == req.base_head)
        && commit_has_exact_trailer(&req.worktree, actual_head.as_str(), claim_trailer)?
    {
        for path in diff_tree_paths(&req.worktree, req.base_head.as_str(), actual_head.as_str())? {
            candidates.entry(path).or_insert(None);
        }
    }
    for (path, (mode, _oid)) in staged.into_iter().chain(worktree_staged) {
        candidates.insert(path, Some(mode));
    }
    for raw in untracked {
        let is_dir_entry = raw.ends_with('/');
        let Some(norm) = normalize_rel_path(raw.trim_end_matches('/')) else {
            continue;
        };
        if is_dir_entry && req.worktree.join(&norm).join(".git").exists() {
            if is_scoped_candidate(req, &norm) {
                return Err(drift_err(format!(
                    "nested git repository/submodule '{norm}' is not permitted in scoped commit"
                )));
            }
            continue;
        }
        candidates.entry(norm).or_insert(None);
    }
    collect_literal_scope_paths(&req.worktree, &req.admitted_scope, &mut candidates);
    Ok(candidates)
}

fn partition_scoped_candidates(
    req: &ScopedCommitReq,
    candidates: BTreeMap<String, Option<String>>,
) -> Result<(Vec<String>, Vec<String>), AcddError> {
    let mut to_stage = Vec::new();
    let mut to_remove = Vec::new();
    for (norm, index_mode) in candidates {
        if !is_scoped_candidate(req, &norm) {
            continue;
        }
        guard_candidate_path(
            &req.worktree,
            &norm,
            index_mode.as_deref(),
            &req.path_policy,
        )?;
        match fs::symlink_metadata(req.worktree.join(&norm)) {
            Ok(meta) if !meta.is_dir() => to_stage.push(norm),
            Ok(_) => {}
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
                if index_mode.is_some() {
                    to_remove.push(norm);
                }
            }
            Err(err) => {
                return Err(drift_err(format!(
                    "failed inspecting scoped path '{norm}': {err}"
                )))
            }
        }
    }
    Ok((to_stage, to_remove))
}

fn recover_or_reject_drifted_head(
    req: &ScopedCommitReq,
    actual_head: CommitOid,
    expected_tree: TreeOid,
    claim_trailer: &str,
) -> Result<ScopedCommitResp, AcddError> {
    // allow-discard: non-single-parent HEAD falls through to drift error
    if let Ok((head_tree, head_parent)) =
        commit_tree_and_single_parent(&req.worktree, actual_head.as_str())
    {
        if head_tree == expected_tree
            && head_parent == req.base_head
            && commit_has_exact_trailer(&req.worktree, actual_head.as_str(), claim_trailer)?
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
    Err(drift_err(format!(
        "HEAD '{}' drifted from expected base_head '{}' without a matching Acdd-Claim commit",
        actual_head, req.base_head
    )))
}

fn is_scoped_candidate(req: &ScopedCommitReq, path: &str) -> bool {
    req.path_policy.is_candidate_included(path)
        && req.path_policy.is_scope_admitted(path, &req.admitted_scope)
}

fn verify_staged_scoped_tree(
    req: &ScopedCommitReq,
    temp_index: &TemporaryGitIndex,
    expected_scoped: &TreeOid,
) -> Result<(), AcddError> {
    let staged_entries = list_stage_entries(&req.worktree, Some(&temp_index.index_path))?;
    let mut index_info = String::new();
    for (path, (mode, oid)) in staged_entries {
        if is_scoped_candidate(req, &path) {
            index_info.push_str(&format!("{mode} blob {oid}\t{path}\0"));
        }
    }
    let (scoped_idx, _scoped_dir) = TemporaryGitIndex::create_temp(&req.worktree)?;
    scoped_idx.read_tree("--empty")?;
    if !index_info.is_empty() {
        let out = run_git_output(
            &req.worktree,
            &["update-index", "-z", "--index-info"],
            Some(&scoped_idx.index_path),
            &[],
            Some(index_info.as_bytes()),
        )?;
        if !out.status.success() {
            return Err(drift_err(format!(
                "failed verifying staged scoped tree via update-index: {}",
                String::from_utf8_lossy(&out.stderr).trim()
            )));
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
    Ok(())
}

/// Commit the working-tree contents of `paths` onto `HEAD` in `worktree` without a claim trailer,
/// returning `None` when every path is already clean against `HEAD`.
pub(crate) fn commit_paths_onto_head(
    worktree: &Path,
    paths: &[String],
    message: &str,
) -> Result<Option<CommitOid>, AcddError> {
    let rels: Vec<&str> = paths.iter().map(String::as_str).collect();
    let clean = acdd_core::git::git_paths_clean_against_head(worktree, &rels)
        .map_err(|err| drift_err(format!("failed inspecting {paths:?} status: {err:#}")))?;
    if clean {
        return Ok(None);
    }
    ensure_branch_writable(worktree, false)?;
    let base_head = current_head_commit(worktree)?;
    let (temp_index, idx_dir) = TemporaryGitIndex::create_temp(worktree)?;
    temp_index.read_tree(base_head.as_str())?;
    temp_index.update_paths(&["add", "-f", "--"], paths)?;
    let tree = temp_index.write_tree()?;
    commit_temp_index(worktree, temp_index, idx_dir, &base_head, &tree, message).map(Some)
}

/// Write `archive_relpath` (confined + atomic), optionally commit, or idempotently recover after crash.
pub fn archive_spec_with_git(req: &ArchiveCommitReq) -> Result<ArchiveCommitResp, AcddError> {
    let norm_spec = normalize_rel_path(&req.spec_relpath)
        .ok_or_else(|| schema_err(format!("invalid spec relative path '{}'", req.spec_relpath)))?;
    let norm_archive = normalize_rel_path(&req.archive_relpath).ok_or_else(|| {
        schema_err(format!(
            "invalid archive relative path '{}'",
            req.archive_relpath
        ))
    })?;

    let expected_digest = sha256_hex(req.rendered_archive_markdown.as_bytes());
    if expected_digest != req.rendered_archive_digest {
        return Err(schema_err(format!(
            "rendered_archive_digest mismatch: expected '{expected_digest}', got '{}'",
            req.rendered_archive_digest
        )));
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
    let archive_abs = checked_child(&req.worktree, Path::new(&norm_archive)).map_err(|e| {
        drift_err(format!(
            "archive path '{norm_archive}' failed confinement check: {e}"
        ))
    })?;

    if let Some(recovered) = try_recover_archive_commit(
        req,
        &norm_spec,
        &norm_archive,
        &archive_abs,
        &final_archive_md,
        &final_archive_digest,
        &claim_trailer,
    )? {
        return Ok(recovered);
    }

    if req.should_commit {
        ensure_branch_writable(&req.worktree, req.allow_main)?;
    }

    let archive_existed_before = fs::symlink_metadata(&archive_abs).is_ok();
    let archive_tracked_before =
        req.should_commit && blob_oid_at(&req.worktree, "HEAD", &norm_archive)?.is_some();

    let wt_dir = ConfinedDir::open(&req.worktree)
        .map_err(|e| drift_err(format!("worktree confinement check failed: {e}")))?;
    wt_dir
        .atomic_write(&norm_archive, final_archive_md.as_bytes(), 0o644)
        .map_err(|e| drift_err(format!("failed writing archive '{norm_archive}': {e}")))?;
    for doc in &rewritten.updated_docs {
        wt_dir
            .atomic_write(&doc.relpath, doc.updated.as_bytes(), 0o644)
            .map_err(|e| drift_err(format!("failed writing doc '{}': {e}", doc.relpath)))?;
    }
    acdd_core::platform::failpoint::hit("archive_after_write");

    let committed_oid = if req.should_commit {
        Some(commit_archive_writes(
            req,
            &norm_spec,
            &norm_archive,
            &rewritten.updated_docs,
            &claim_trailer,
            archive_existed_before,
            archive_tracked_before,
        )?)
    } else {
        None
    };

    Ok(ArchiveCommitResp {
        archive_path: norm_archive,
        archive_digest: final_archive_digest,
        committed_oid,
        recovered_idempotently: false,
    })
}

fn try_recover_archive_commit(
    req: &ArchiveCommitReq,
    norm_spec: &str,
    norm_archive: &str,
    archive_abs: &Path,
    final_archive_md: &str,
    final_archive_digest: &str,
    claim_trailer: &str,
) -> Result<Option<ArchiveCommitResp>, AcddError> {
    if !req.should_commit {
        if !matches!(fs::symlink_metadata(archive_abs), Ok(m) if m.is_file()) {
            return Ok(None);
        }
        let mut opts = OpenOptions::new();
        opts.read(true);
        let on_disk_digest = open_confined(&req.worktree, Path::new(norm_archive), &mut opts) // allow-discard: missing archive yields no recovery match
            .ok()
            .and_then(|mut file| {
                let mut bytes = Vec::new();
                file.read_to_end(&mut bytes).ok()?;
                Some(sha256_hex(&bytes))
            });
        return Ok(
            (on_disk_digest.as_deref() == Some(final_archive_digest)).then(|| ArchiveCommitResp {
                archive_path: norm_archive.to_owned(),
                archive_digest: final_archive_digest.to_owned(),
                committed_oid: None,
                recovered_idempotently: true,
            }),
        );
    }
    let Some(existing_oid) =
        find_claim_commit_in_range(&req.worktree, req.run_base_head.as_ref(), claim_trailer)?
    else {
        return Ok(None);
    };
    let archive_on_disk = archive_abs.is_file();
    if !archive_on_disk
        && blob_oid_at(&req.worktree, existing_oid.as_str(), norm_archive)?.is_none()
    {
        return Ok(None);
    }
    if !archive_on_disk {
        ConfinedDir::open(&req.worktree)
            .and_then(|dir| dir.atomic_write(norm_archive, final_archive_md.as_bytes(), 0o644))
            .map_err(|e| {
                drift_err(format!(
                    "failed re-materializing '{norm_archive}' on retry: {e}"
                ))
            })?;
    }
    remove_confined_file(&req.worktree, norm_spec)?;
    if existing_oid == current_head_commit(&req.worktree)? {
        let changed = diff_tree_paths(
            &req.worktree,
            &format!("{existing_oid}^1"),
            existing_oid.as_str(),
        )?;
        sync_default_index_paths(&req.worktree, existing_oid.as_str(), &changed)?;
    }
    Ok(Some(ArchiveCommitResp {
        archive_path: norm_archive.to_owned(),
        archive_digest: final_archive_digest.to_owned(),
        committed_oid: Some(existing_oid),
        recovered_idempotently: true,
    }))
}

fn commit_archive_writes(
    req: &ArchiveCommitReq,
    norm_spec: &str,
    norm_archive: &str,
    updated_docs: &[RewrittenDoc],
    claim_trailer: &str,
    archive_existed_before: bool,
    archive_tracked_before: bool,
) -> Result<CommitOid, AcddError> {
    let rollback_writes = || -> Vec<String> {
        let mut failures = Vec::new();
        if !archive_existed_before && !archive_tracked_before {
            if let Err(err) = remove_confined_file(&req.worktree, norm_archive) {
                failures.push(format!("rollback remove '{norm_archive}': {err}"));
            }
        }
        for doc in updated_docs {
            match ConfinedDir::open(&req.worktree)
                .and_then(|dir| dir.atomic_write(&doc.relpath, doc.original.as_bytes(), 0o644))
            {
                Ok(_) => {}
                Err(err) => failures.push(format!("rollback restore '{}': {err}", doc.relpath)),
            }
        }
        failures
    };
    let mut stage_list = vec![norm_archive.to_owned()];
    stage_list.extend(updated_docs.iter().map(|d| d.relpath.clone()));
    let base_head = current_head_commit(&req.worktree)?;
    let (temp_index, idx_dir) = TemporaryGitIndex::create_temp(&req.worktree)?;
    let expected_tree = match (|| -> Result<TreeOid, AcddError> {
        temp_index.read_tree(base_head.as_str())?;
        temp_index.update_paths(&["add", "-f", "--"], &stage_list)?;
        temp_index.remove_paths(&[norm_spec.to_owned()])?;
        temp_index.write_tree()
    })() {
        Ok(tree) => tree,
        Err(err) => return Err(append_rollback_errors(err, rollback_writes())),
    };
    let full_msg = format_message_with_trailer(&req.commit_message, claim_trailer);
    let committed_oid = match commit_temp_index(
        &req.worktree,
        temp_index,
        idx_dir,
        &base_head,
        &expected_tree,
        &full_msg,
    ) {
        Ok(oid) => oid,
        Err(err) => return Err(append_rollback_errors(err, rollback_writes())),
    };
    acdd_core::platform::failpoint::hit("archive_after_commit");
    remove_confined_file(&req.worktree, norm_spec)?;
    Ok(committed_oid)
}

fn append_rollback_errors(err: AcddError, rb_errs: Vec<String>) -> AcddError {
    if rb_errs.is_empty() {
        return err;
    }
    let mut out = AcddError::new(err.code, format!("{}; {}", err.message, rb_errs.join("; ")));
    if let Some(hint) = err.hint {
        out = out.with_hint(hint);
    }
    if let Some(diag_code) = err.diag_code {
        out = out.with_diag_code(diag_code);
    }
    out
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
    let out = run_git_output(
        worktree,
        &[
            "commit-tree",
            expected_tree.as_str(),
            "--no-gpg-sign",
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
        return Err(drift_err(format!(
            "git commit-tree failed: {}",
            String::from_utf8_lossy(&out.stderr).trim()
        )));
    }
    let new_head = CommitOid::new(String::from_utf8_lossy(&out.stdout).trim())?;
    run_git_checked(
        worktree,
        &["update-ref", "HEAD", new_head.as_str(), base_head.as_str()],
        None,
        None,
        ErrorCode::ExternalGitDrift,
    )?;
    acdd_core::platform::failpoint::hit("git_commit_after_update_ref");

    let changed = diff_tree_paths(worktree, base_head.as_str(), new_head.as_str())?;
    sync_default_index_paths(worktree, new_head.as_str(), &changed)?;
    acdd_core::platform::failpoint::hit("git_commit_after_index_sync");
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
        return Err(drift_err(format!(
            "commit '{commit_oid}' does not have exactly one parent"
        )));
    }
    Ok((
        commit_tree(worktree, commit_oid)?,
        CommitOid::new(fields[1])?,
    ))
}

pub(crate) fn diff_tree_paths(
    worktree: &Path,
    base: &str,
    new: &str,
) -> Result<Vec<String>, AcddError> {
    let stdout = acdd_core::git::GitWorktree::new(worktree)
        .diff_z(
            base,
            new,
            &["--no-commit-id", "--name-only", "--no-renames", "-r"],
        )
        .map_err(|e| AcddError::new(ErrorCode::ExternalGitDrift, e.to_string()))?;
    Ok(stdout
        .split(|b| *b == 0)
        .filter(|r| !r.is_empty())
        .filter_map(|r| normalize_rel_path(&String::from_utf8_lossy(r)))
        .collect())
}

pub(crate) fn find_claim_commit_in_range(
    worktree: &Path,
    run_base_head: Option<&CommitOid>,
    claim_trailer: &str,
) -> Result<Option<CommitOid>, AcddError> {
    let rev_out = if let Some(base) = run_base_head {
        let range = format!("{base}..HEAD");
        run_git_output(worktree, &["rev-list", &range], None, &[], None)?
    } else {
        run_git_output(worktree, &["rev-list", "-n", "16", "HEAD"], None, &[], None)?
    };
    if !rev_out.status.success() {
        return Ok(None);
    }
    first_commit_with_exact_trailer(worktree, &rev_out.stdout, claim_trailer)
}

fn commit_has_exact_trailer(
    worktree: &Path,
    commit_oid: &str,
    trailer_line: &str,
) -> Result<bool, AcddError> {
    let msg = run_git_stdout(
        worktree,
        &["show", "-s", "--format=%B", commit_oid],
        None,
        ErrorCode::ExternalGitDrift,
    )?;
    Ok(msg.lines().any(|line| line.trim() == trailer_line))
}

/// Returns the most recent commit touching `rel_path` reachable from `git_ref`, if any.
pub(crate) fn last_commit_for_path(
    worktree: &Path,
    git_ref: &str,
    rel_path: &str,
) -> Result<Option<CommitOid>, AcddError> {
    let out = run_git_output(
        worktree,
        &[
            "log",
            "-n",
            "1",
            "--format=%H",
            "--end-of-options",
            git_ref,
            "--",
            rel_path,
        ],
        None,
        &[],
        None,
    )?;
    if !out.status.success() {
        return Ok(None);
    }
    let trimmed = String::from_utf8_lossy(&out.stdout).trim().to_owned();
    if trimmed.is_empty() {
        return Ok(None);
    }
    Ok(CommitOid::new(trimmed).ok())
}

fn first_commit_with_exact_trailer(
    worktree: &Path,
    rev_list_stdout: &[u8],
    trailer_line: &str,
) -> Result<Option<CommitOid>, AcddError> {
    let stdout = String::from_utf8_lossy(rev_list_stdout);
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
        .map_err(|e| drift_err(e.to_string()))?;
    Ok(infos
        .into_iter()
        .find(|info| info.body.lines().any(|line| line.trim() == trailer_line))
        .map(|info| info.oid))
}

fn sync_default_index_paths(
    worktree: &Path,
    target_commit: &str,
    rel_paths: &[String],
) -> Result<(), AcddError> {
    if rel_paths.is_empty() {
        return Ok(());
    }
    let mut pathspecs = Vec::new();
    for path in rel_paths {
        pathspecs.extend_from_slice(b":(literal)");
        pathspecs.extend_from_slice(path.as_bytes());
        pathspecs.push(0);
    }
    run_git_checked(
        worktree,
        &[
            "reset",
            "--quiet",
            target_commit,
            "--pathspec-from-file=-",
            "--pathspec-file-nul",
        ],
        None,
        Some(&pathspecs),
        ErrorCode::ExternalGitDrift,
    )?;
    Ok(())
}

pub(super) fn format_message_with_trailer(message: &str, trailer: &str) -> String {
    let trimmed = message.trim_end();
    if trimmed.lines().any(|line| line.trim() == trailer) {
        return format!("{trimmed}\n");
    }
    if trimmed.is_empty() {
        format!("{trailer}\n")
    } else {
        format!("{trimmed}\n\n{trailer}\n")
    }
}

pub(super) fn ensure_non_empty_git_identity<'a>(worktree: &Path) -> Vec<(&'a str, &'a str)> {
    let has_name = run_git_output(worktree, &["config", "user.name"], None, &[], None)
        .is_ok_and(|o| o.status.success() && !String::from_utf8_lossy(&o.stdout).trim().is_empty());
    let has_email = run_git_output(worktree, &["config", "user.email"], None, &[], None)
        .is_ok_and(|o| o.status.success() && !String::from_utf8_lossy(&o.stdout).trim().is_empty());
    let mut env = Vec::new();
    if !has_name {
        env.push(("GIT_AUTHOR_NAME", "acdd-agent"));
        env.push(("GIT_COMMITTER_NAME", "acdd-agent"));
    }
    if !has_email {
        env.push(("GIT_AUTHOR_EMAIL", "acdd@contextunity.local"));
        env.push(("GIT_COMMITTER_EMAIL", "acdd@contextunity.local"));
    }
    env
}
