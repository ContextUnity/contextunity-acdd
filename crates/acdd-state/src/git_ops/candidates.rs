//! Candidate path enumeration and admission guards for scoped snapshot trees and commits.

use super::exec::{git_z_path_list, run_git_checked};
use super::temp_index::snapshot_path_error;
use acdd_core::errors::{AcddError, ErrorCode};
use acdd_core::fs::confined_io::{checked_child, open_confined};
use acdd_core::path_policy::{normalize_rel_path, WorkspacePathPolicy};
use std::collections::BTreeMap;
use std::fs::{self, OpenOptions};
use std::io::Read;
use std::path::Path;

pub(super) const BINARY_SNIFF_BYTES: usize = 8192;

pub(super) fn list_stage_entries(
    worktree: &Path,
    index_file: Option<&Path>,
) -> Result<BTreeMap<String, (String, String)>, AcddError> {
    let out = run_git_checked(
        worktree,
        &["ls-files", "--cached", "--stage", "-z"],
        index_file,
        None,
        ErrorCode::ExternalGitDrift,
    )?;
    let mut entries = BTreeMap::new();
    for record in out.stdout.split(|b| *b == 0).filter(|r| !r.is_empty()) {
        let Some((mode, oid, _stage, raw_path)) = acdd_core::git::parse_ls_tree_z_record(record)
        else {
            continue;
        };
        let path_raw = String::from_utf8_lossy(raw_path);
        if let Some(norm) = normalize_rel_path(&path_raw) {
            entries.insert(norm, (mode, oid));
        }
    }
    Ok(entries)
}

pub(super) fn list_untracked_entries(worktree: &Path) -> Result<Vec<String>, AcddError> {
    git_z_path_list(
        worktree,
        &["ls-files", "--others", "--exclude-standard", "-z"],
    )
}

pub(super) fn candidate_drift(path: &str, reason: &str) -> AcddError {
    AcddError::new(
        ErrorCode::ExternalGitDrift,
        format!("candidate '{path}': {reason}"),
    )
}

pub(super) fn check_blob_size(
    path: &str,
    size: u64,
    policy: &WorkspacePathPolicy,
) -> Result<(), AcddError> {
    if let Some(limit) = policy.max_snapshot_file_bytes.filter(|&l| size > l) {
        return Err(candidate_drift(
            path,
            &format!("file exceeds {limit} byte snapshot/commit limit"),
        ));
    }
    Ok(())
}

pub(super) fn guard_candidate_path(
    worktree: &Path,
    rel_path: &str,
    index_mode: Option<&str>,
    path_policy: &WorkspacePathPolicy,
) -> Result<(), AcddError> {
    let relative = Path::new(rel_path);
    let invalid = |msg| candidate_drift(rel_path, msg);
    if index_mode == Some("160000") {
        return Err(invalid("submodule gitlink is not permitted"));
    }
    let metadata = match worktree.join(relative).symlink_metadata() {
        Ok(meta) => Some(meta),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => None,
        Err(err) => return Err(snapshot_path_error(rel_path, err)),
    };
    let skip_leaf = !metadata.as_ref().is_some_and(fs::Metadata::is_dir);
    for prefix in relative
        .ancestors()
        .skip(usize::from(skip_leaf))
        .take_while(|p| !p.as_os_str().is_empty())
    {
        match worktree.join(prefix).join(".git").symlink_metadata() {
            Ok(_) => return Err(invalid("nested git repository/submodule is not permitted")),
            Err(err)
                if matches!(
                    err.kind(),
                    std::io::ErrorKind::NotFound | std::io::ErrorKind::NotADirectory
                ) => {}
            Err(err) => return Err(snapshot_path_error(rel_path, err)),
        }
    }
    let Some(metadata) = metadata.filter(fs::Metadata::is_file) else {
        return Ok(());
    };
    checked_child(worktree, relative).map_err(|err| snapshot_path_error(rel_path, err))?;
    check_blob_size(rel_path, metadata.len(), path_policy)?;
    if !path_policy.is_binary_extension_allowed(rel_path) {
        let mut file = open_confined(worktree, relative, OpenOptions::new().read(true))
            .map_err(|err| snapshot_path_error(rel_path, err))?;
        let mut buf = [0; BINARY_SNIFF_BYTES];
        let size = file
            .read(&mut buf)
            .map_err(|err| snapshot_path_error(rel_path, err))?;
        if buf[..size].contains(&0) {
            return Err(invalid("binary file contains NUL bytes"));
        }
    }
    Ok(())
}

pub(super) fn collect_literal_scope_paths(
    worktree: &Path,
    scope: &[String],
    candidates: &mut BTreeMap<String, Option<String>>,
) {
    for pattern in scope {
        if pattern.contains('*') || pattern.contains('?') {
            continue;
        }
        let Some(norm) = normalize_rel_path(pattern) else {
            continue;
        };
        if !candidates.contains_key(&norm) && fs::symlink_metadata(worktree.join(&norm)).is_ok() {
            candidates.entry(norm).or_insert(None);
        }
    }
}
