//! Scoped candidate trees: path enumeration, admission guards, previews, and change diffs.

use super::candidates::{
    candidate_drift, check_blob_size, collect_literal_scope_paths, guard_candidate_path,
    list_stage_entries, list_untracked_entries, BINARY_SNIFF_BYTES,
};
use super::exec::{create_scoped_temp_dir, run_git_checked, run_git_stdout};
use super::temp_index::{snapshot_path_error, TemporaryGitIndex};
use crate::types::IsolationMode;
use acdd_core::contracts::ids::{CommitOid, TreeOid};
use acdd_core::errors::{AcddError, ErrorCode};
use acdd_core::fs::temp::ScopedTempDir;
use acdd_core::git::{GitWorktree, RenamePolicy};
use acdd_core::path_policy::{normalize_rel_path, WorkspacePathPolicy};
use std::collections::{BTreeMap, BTreeSet};
use std::fs::{self};
use std::path::Path;
pub(super) fn collect_scope_candidates(
    worktree: &Path,
    scope: Option<&[String]>,
    path_policy: &WorkspacePathPolicy,
) -> Result<BTreeMap<String, Option<String>>, AcddError> {
    let staged = list_stage_entries(worktree, None)?;
    let untracked = list_untracked_entries(worktree)?;

    let mut candidates: BTreeMap<String, Option<String>> = staged
        .into_iter()
        .map(|(path, (mode, _oid))| (path, Some(mode)))
        .collect();
    for raw in untracked {
        let is_dir_entry = raw.ends_with('/');
        let Some(norm) = normalize_rel_path(raw.trim_end_matches('/')) else {
            continue;
        };
        if is_dir_entry && worktree.join(&norm).join(".git").exists() {
            let admitted = path_policy.is_candidate_included(&norm)
                && scope.is_none_or(|s| path_policy.is_scope_admitted(&norm, s));
            if admitted {
                return Err(AcddError::new(
                    ErrorCode::ExternalGitDrift,
                    format!(
                        "nested git repository/submodule '{norm}' is not permitted in snapshot/commit scope"
                    ),
                ));
            }
            continue;
        }
        candidates.entry(norm).or_insert(None);
    }
    if let Some(scope_patterns) = scope {
        collect_literal_scope_paths(worktree, scope_patterns, &mut candidates);
    }
    Ok(candidates)
}

fn sniff_pending_base_binaries(
    idx: &TemporaryGitIndex,
    blobs: &[(String, String)],
) -> Result<(), AcddError> {
    if blobs.is_empty() {
        return Ok(());
    }
    let oids: Vec<&str> = blobs.iter().map(|(oid, _)| oid.as_str()).collect();
    let env_owned = idx.object_dir_env();
    let env_refs: Vec<(&str, &str)> = env_owned
        .iter()
        .map(|(k, v)| (k.as_str(), v.as_str()))
        .collect();
    let contents = GitWorktree::new(&idx.worktree)
        .read_blobs_bytes_batch(&oids, Some(&idx.index_path), &env_refs)
        .map_err(|e| AcddError::new(ErrorCode::ExternalGitDrift, e.to_string()))?;
    for ((_, path), bytes) in blobs.iter().zip(contents) {
        let Some(data) = bytes else {
            return Err(candidate_drift(path, "invalid git cat-file stream"));
        };
        let end = data.len().min(BINARY_SNIFF_BYTES);
        if data[..end].contains(&0) {
            return Err(candidate_drift(path, "binary file contains NUL bytes"));
        }
    }
    Ok(())
}

/// Runs `git diff -z <sub> <from> <to>` with explicit [`RenamePolicy`], supporting
/// `--numstat`, `--name-only`, `--name-status`, and `-U<n>`.
pub(crate) fn diff_sub_z(
    worktree: &Path,
    sub: &str,
    from: &str,
    to: &str,
    rename: RenamePolicy,
    alt_object_dir: Option<&str>,
) -> Result<Vec<u8>, AcddError> {
    if sub == "--numstat" {
        return GitWorktree::new(worktree)
            .diff_numstat(from, to, rename, alt_object_dir)
            .map_err(|e| AcddError::new(ErrorCode::ExternalGitDrift, e.to_string()));
    }
    if matches!(sub, "--name-only" | "--name-status") {
        let args = [
            "-c",
            "core.quotePath=false",
            "-c",
            "diff.noprefix=false",
            "diff",
            "--no-ext-diff",
            "--no-renames",
            "-z",
            sub,
            "--end-of-options",
            from,
            to,
        ];
        let env: Vec<(&str, &str)> = alt_object_dir
            .map(|dir| ("GIT_ALTERNATE_OBJECT_DIRECTORIES", dir))
            .into_iter()
            .collect();
        return super::exec::run_git_checked_with_env(
            worktree,
            &args,
            None,
            &env,
            None,
            ErrorCode::ExternalGitDrift,
        )
        .map(|out| out.stdout);
    }
    if let Some(Ok(ctx)) = sub.strip_prefix("-U").map(str::parse::<usize>) {
        return GitWorktree::new(worktree)
            .diff_hunks(from, to, rename, ctx, alt_object_dir)
            .map_err(|e| AcddError::new(ErrorCode::ExternalGitDrift, e.to_string()));
    }
    Err(AcddError::new(
        ErrorCode::WorkflowSchemaInvalid,
        format!("unsupported git diff subcommand '{sub}'"),
    ))
}

/// Compute a read-only candidate snapshot preview in `git_cwd` using an isolated temporary
/// `GIT_OBJECT_DIRECTORY` (`temp_dir/objects`) without writing into `real_objects`.
pub(crate) fn preview_scope_tree(
    git_cwd: &Path,
    real_objects: &Path,
    copy_src: &Path,
    spec_path: Option<&str>,
    pending_base: Option<&str>,
    path_policy: &WorkspacePathPolicy,
) -> Result<(TreeOid, Option<CommitOid>, ScopedTempDir), AcddError> {
    let temp_dir = create_scoped_temp_dir("acdd-preview-obj")?;
    let obj_dir = temp_dir.path().join("objects");
    fs::create_dir_all(&obj_dir).map_err(|e| snapshot_path_error(obj_dir.display(), e))?;
    let (tree, baseline) = if let Some(base) = pending_base {
        let (tree, commit) = preview_pending_base_tree(
            git_cwd,
            real_objects,
            copy_src,
            spec_path,
            base,
            path_policy,
            temp_dir.path(),
        )?;
        (tree, Some(commit))
    } else {
        (
            current_scope_tree_in(git_cwd, None, path_policy, Some((&obj_dir, real_objects)))?,
            super::commit::current_head_commit_opt(git_cwd)?,
        )
    };
    Ok((tree, baseline, temp_dir))
}

fn resolve_spec_copy_path(
    copy_src: &Path,
    spec_path: Option<&str>,
    path_policy: &WorkspacePathPolicy,
) -> Result<Option<String>, AcddError> {
    let Some(n) = spec_path
        .and_then(normalize_rel_path)
        .filter(|n| path_policy.is_candidate_included(n))
    else {
        return Ok(None);
    };
    match fs::symlink_metadata(copy_src.join(&n)) {
        Ok(m) if m.file_type().is_symlink() => Err(AcddError::new(
            ErrorCode::ExternalGitDrift,
            format!("refusing to copy symlink '{n}' into managed worktree"),
        )),
        Ok(m) if m.is_file() => Ok(Some(n)),
        Ok(_) => Ok(None),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(snapshot_path_error(&n, e)),
    }
}

fn parse_ls_tree_record(rec: &[u8]) -> Option<(&str, &str, &str, &[u8])> {
    let tab = rec.iter().position(|&b| b == b'\t')?;
    let mut parts = std::str::from_utf8(&rec[..tab]).ok()?.split_whitespace();
    let (mode, _kind, oid, size_s) = (parts.next()?, parts.next()?, parts.next()?, parts.next()?);
    Some((mode, oid, size_s, &rec[tab + 1..]))
}

fn preview_pending_base_tree(
    git_cwd: &Path,
    real_objects: &Path,
    copy_src: &Path,
    spec_path: Option<&str>,
    base: &str,
    path_policy: &WorkspacePathPolicy,
    temp_root: &Path,
) -> Result<(TreeOid, CommitOid), AcddError> {
    let oid = run_git_stdout(
        git_cwd,
        &["rev-parse", "--verify", &format!("{base}^{{commit}}")],
        None,
        ErrorCode::ExternalGitDrift,
    )?;
    let commit = CommitOid::new(oid)?;
    let obj_dir = temp_root.join("objects");
    let idx = TemporaryGitIndex::new(git_cwd, temp_root.join("index"))
        .with_object_dir(&obj_dir, real_objects);
    let tree_ref = format!("{}^{{tree}}", commit.as_str());
    idx.read_tree(&tree_ref)?;
    let tree_list = idx.git_checked(&["ls-tree", "-r", "-l", "-z", &tree_ref], None)?;
    let spec_copy = resolve_spec_copy_path(copy_src, spec_path, path_policy)?;
    let mut excl = Vec::new();
    let mut sniff_blobs = Vec::new();
    for rec in tree_list
        .stdout
        .split(|b| *b == 0)
        .filter(|r| !r.is_empty())
    {
        let Some((mode, oid, size_s, raw)) = parse_ls_tree_record(rec) else {
            continue;
        };
        let Some(n) = std::str::from_utf8(raw)
            .ok()
            .and_then(normalize_rel_path)
            .filter(|n| path_policy.is_candidate_included(n))
        else {
            excl.extend_from_slice(b":(literal)");
            excl.extend_from_slice(raw);
            excl.push(0);
            continue;
        };
        if mode == "160000" {
            return Err(candidate_drift(&n, "submodule gitlink is not permitted"));
        }
        if !mode.starts_with("100") || spec_copy.as_deref() == Some(n.as_str()) {
            continue;
        }
        let size = size_s.parse::<u64>().unwrap_or(0);
        check_blob_size(&n, size, path_policy)?;
        if size > 0 && !path_policy.is_binary_extension_allowed(&n) {
            sniff_blobs.push((oid.to_owned(), n));
        }
    }
    sniff_pending_base_binaries(&idx, &sniff_blobs)?;
    if !excl.is_empty() {
        let rm_args = [
            "rm",
            "--cached",
            "--quiet",
            "--ignore-unmatch",
            "--pathspec-from-file=-",
            "--pathspec-file-nul",
        ];
        idx.git_checked(&rm_args, Some(&excl))?;
    }
    if let Some(norm) = spec_copy {
        guard_candidate_path(copy_src, &norm, None, path_policy)?;
        let wt_arg = format!("--work-tree={}", copy_src.display());
        idx.update_paths(&[&wt_arg, "add", "-f", "--"], &[norm])?;
    }
    Ok((idx.write_tree()?, commit))
}

/// Compute the deterministic `TreeOid` over `scope` (or full `is_candidate_included`) in `worktree`.
pub fn current_scope_tree(
    worktree: &Path,
    scope: Option<&[String]>,
    path_policy: &WorkspacePathPolicy,
) -> Result<TreeOid, AcddError> {
    current_scope_tree_in(worktree, scope, path_policy, None)
}

pub(super) fn current_scope_tree_in(
    worktree: &Path,
    scope: Option<&[String]>,
    path_policy: &WorkspacePathPolicy,
    object_dir: Option<(&Path, &Path)>,
) -> Result<TreeOid, AcddError> {
    let candidates = collect_scope_candidates(worktree, scope, path_policy)?;
    let mut existing_paths = Vec::new();
    for (norm, index_mode) in candidates {
        if !path_policy.is_candidate_included(&norm)
            || scope.is_some_and(|s| !path_policy.is_scope_admitted(&norm, s))
        {
            continue;
        }
        guard_candidate_path(worktree, &norm, index_mode.as_deref(), path_policy)?;
        if fs::symlink_metadata(worktree.join(&norm)).is_ok_and(|meta| !meta.is_dir()) {
            existing_paths.push(norm);
        }
    }

    let (mut temp_index, _dir) = TemporaryGitIndex::create_temp(worktree)?;
    if let Some((o, a)) = object_dir {
        temp_index = temp_index.with_object_dir(o, a);
    }
    temp_index.read_tree("--empty")?;
    temp_index.update_paths(&["add", "-f", "--"], &existing_paths)?;
    temp_index.write_tree()
}

/// Compute candidate changed paths in `worktree` according to `isolation` (`baseline_commit` vs `claim_tree`).
pub fn diff_scope_changed_paths(
    worktree: &Path,
    isolation: IsolationMode,
    baseline_commit: Option<&CommitOid>,
    claim_tree: Option<&TreeOid>,
    path_policy: &WorkspacePathPolicy,
) -> Result<Vec<String>, AcddError> {
    let mut changed = BTreeSet::new();
    match isolation {
        IsolationMode::Worktree => {
            let base = baseline_commit.ok_or_else(|| {
                AcddError::new(
                    ErrorCode::ExternalGitDrift,
                    "missing baseline_commit for worktree scope diff",
                )
            })?;
            let diff_out = run_git_checked(
                worktree,
                &["diff", "--name-only", "--no-renames", "-z", base.as_str()],
                None,
                None,
                ErrorCode::ExternalGitDrift,
            )?;
            collect_included_z_paths(&diff_out.stdout, path_policy, &mut changed);
            for raw in list_untracked_entries(worktree)? {
                if let Some(norm) = normalize_rel_path(raw.trim_end_matches('/')) {
                    if path_policy.is_candidate_included(&norm) {
                        changed.insert(norm);
                    }
                }
            }
        }
        IsolationMode::InPlace => {
            let base_tree = claim_tree.ok_or_else(|| {
                AcddError::new(
                    ErrorCode::ExternalGitDrift,
                    "missing claim_tree for in_place scope diff",
                )
            })?;
            let current_tree = current_scope_tree(worktree, None, path_policy)?;
            if current_tree != *base_tree {
                let diff_out = acdd_core::git::GitWorktree::new(worktree)
                    .diff_z(
                        base_tree.as_str(),
                        current_tree.as_str(),
                        &["--no-commit-id", "--name-only", "--no-renames", "-r"],
                    )
                    .map_err(|e| AcddError::new(ErrorCode::ExternalGitDrift, e.to_string()))?;
                collect_included_z_paths(&diff_out, path_policy, &mut changed);
            }
        }
    }
    Ok(changed.into_iter().collect())
}

fn collect_included_z_paths(
    raw_z: &[u8],
    path_policy: &acdd_core::path_policy::WorkspacePathPolicy,
    changed: &mut BTreeSet<String>,
) {
    for raw in raw_z.split(|b| *b == 0).filter(|r| !r.is_empty()) {
        let s = String::from_utf8_lossy(raw);
        if let Some(norm) = normalize_rel_path(&s) {
            if path_policy.is_candidate_included(&norm) {
                changed.insert(norm);
            }
        }
    }
}

/// Read `(mode, object_id)` of `rel_path` at `tree_or_commit` (or `None` if absent).
pub(crate) fn tree_entry_at(
    worktree: &Path,
    tree_or_commit: &str,
    rel_path: &str,
) -> Result<Option<(String, String)>, AcddError> {
    let trimmed = tree_or_commit.trim();
    if trimmed.is_empty() || trimmed.starts_with('-') {
        return Err(AcddError::new(
            ErrorCode::WorkflowSchemaInvalid,
            format!("invalid tree/commit reference '{tree_or_commit}'"),
        ));
    }
    let Some(norm) = normalize_rel_path(rel_path) else {
        return Err(AcddError::new(
            ErrorCode::WorkflowSchemaInvalid,
            format!("invalid repository-relative path '{rel_path}'"),
        ));
    };
    let tree_spec = format!("{trimmed}^{{tree}}");
    run_git_stdout(
        worktree,
        &["rev-parse", "--verify", &tree_spec],
        None,
        ErrorCode::ExternalGitDrift,
    )?;
    let out = run_git_checked(
        worktree,
        &["ls-tree", "-z", "--full-tree", trimmed, "--", &norm],
        None,
        None,
        ErrorCode::ExternalGitDrift,
    )?;
    for record in out.stdout.split(|b| *b == 0).filter(|r| !r.is_empty()) {
        if let Some((mode, _kind, oid, raw_path)) = acdd_core::git::parse_ls_tree_z_record(record) {
            let path_raw = String::from_utf8_lossy(raw_path);
            if normalize_rel_path(&path_raw).as_deref() == Some(norm.as_str()) {
                return Ok(Some((mode, oid)));
            }
        }
    }
    Ok(None)
}

/// Read the Git blob OID of `rel_path` at `tree_or_commit` (or `None` if absent).
pub fn blob_oid_at(
    worktree: &Path,
    tree_or_commit: &str,
    rel_path: &str,
) -> Result<Option<String>, AcddError> {
    Ok(tree_entry_at(worktree, tree_or_commit, rel_path)?.map(|(_, oid)| oid))
}
