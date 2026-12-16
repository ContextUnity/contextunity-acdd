//! Canonical `run_tombstones.cleanup_manifest` construction (`INV-SINGLE-OWNER`).

use crate::git_ops::worktree::canonicalize_macos_var;
use crate::types::ArchiveCleanupEntry;
use acdd_core::config::WORKTREES_DIR;
use acdd_core::fs::checked_child;
use std::collections::BTreeSet;
use std::path::Path;

/// Input fields for building a canonical `run_tombstones.cleanup_manifest`.
pub(super) struct CleanupManifestInput<'a> {
    pub spec_path: Option<&'a str>,
    pub run_worktree: Option<&'a str>,
    pub run_branch: Option<&'a str>,
    pub task_worktrees_and_branches: &'a [(Option<&'a str>, Option<&'a str>)],
}

fn is_managed_worktree_entry(
    primary: &Path,
    wt: &str,
    run_name: Option<&str>,
    is_run_worktree: bool,
) -> bool {
    let canon_primary = canonicalize_macos_var(primary);
    let canon_wt = canonicalize_macos_var(Path::new(wt));
    if canon_wt == canon_primary {
        return false;
    }
    let managed_root = canonicalize_macos_var(&primary.join(WORKTREES_DIR));
    if canon_wt.parent() != Some(managed_root.as_path()) {
        return false;
    }
    let Some(name) = canon_wt.file_name().and_then(|n| n.to_str()) else {
        return false;
    };
    match (run_name, is_run_worktree) {
        (Some(rn), true) => name == rn,
        (Some(rn), false) => name.starts_with(&format!("{rn}-")),
        (None, _) => !name.is_empty(),
    }
}

fn is_managed_task_branch_entry(
    br: &str,
    run_branch: Option<&str>,
    run_name: Option<&str>,
) -> bool {
    if run_branch == Some(br) {
        return false;
    }
    match run_name {
        Some(rn) => br.starts_with(&format!("task/{rn}-")),
        None => br.starts_with("task/"),
    }
}

/// Build the canonical `run_tombstones.cleanup_manifest` (`INV-SINGLE-OWNER`).
///
/// Includes `spec_file` (when present under `primary`), managed task worktrees/branches, and any
/// managed run worktree distinct from `primary`. Never includes `run.branch`
/// or manual `--worktree` checkouts/branches.
pub(super) fn build_tombstone_cleanup_manifest(
    input: &CleanupManifestInput<'_>,
    primary: &Path,
) -> Vec<ArchiveCleanupEntry> {
    build_tombstone_cleanup_manifest_with_policy(input, primary, true, None)
}

fn push_unique_cleanup(
    entries: &mut Vec<ArchiveCleanupEntry>,
    seen: &mut BTreeSet<String>,
    kind: &str,
    path_or_ref: &str,
) {
    if seen.insert(path_or_ref.to_owned()) {
        entries.push(ArchiveCleanupEntry {
            kind: kind.to_owned(),
            path_or_ref: path_or_ref.to_owned(),
            workspace: None,
            force: false,
        });
    }
}

pub(super) fn build_tombstone_cleanup_manifest_with_policy(
    input: &CleanupManifestInput<'_>,
    primary: &Path,
    worktrees_managed: bool,
    run_name: Option<&str>,
) -> Vec<ArchiveCleanupEntry> {
    let mut entries = Vec::new();
    if let Some(sp) = input
        .spec_path
        .filter(|sp| checked_child(primary, Path::new(sp)).is_ok_and(|p| p.exists()))
    {
        entries.push(ArchiveCleanupEntry {
            kind: "spec_file".to_owned(),
            path_or_ref: sp.to_owned(),
            workspace: None,
            force: false,
        });
    }
    if !worktrees_managed {
        return entries;
    }

    let mut seen_wt = BTreeSet::new();
    let mut seen_br = BTreeSet::new();
    for &(wt_opt, br_opt) in input.task_worktrees_and_branches {
        if let Some(wt) =
            wt_opt.filter(|wt| is_managed_worktree_entry(primary, wt, run_name, false))
        {
            push_unique_cleanup(&mut entries, &mut seen_wt, "worktree", wt);
        }
        if let Some(br) =
            br_opt.filter(|br| is_managed_task_branch_entry(br, input.run_branch, run_name))
        {
            push_unique_cleanup(&mut entries, &mut seen_br, "branch", br);
        }
    }
    if let Some(run_wt) = input
        .run_worktree
        .filter(|wt| is_managed_worktree_entry(primary, wt, run_name, true))
    {
        push_unique_cleanup(&mut entries, &mut seen_wt, "worktree", run_wt);
    }
    entries
}
