//! Canonical `run_tombstones.cleanup_manifest` construction (`INV-SINGLE-OWNER`) and tombstone cleanup recovery.

use super::io::{list_all_tombstones, prune_old_run_trace_dirs};
use super::repo_lock::resolve_repo_layout_optional;
use super::specs::parse_profile_from_run;
use super::workspace::primary_workspace_root;
use crate::git_ops::ref_cleanup::cleanup_run_refs;
use crate::git_ops::worktree::{
    canonicalize_macos_var, is_branch_merged_into_ref, remove_worktree_and_branch,
    RepoWorktreeLayout,
};
use crate::store::traits::{exec_tx_with, StateBackend};
use crate::types::{
    ArchiveCleanupEntry, RunGraphSnapshot, RunTombstoneRecord, TerminalStatus, WorktreeLifecycle,
};
use crate::usecases::config::StateEngineConfig;
use acdd_core::config::WORKTREES_DIR;
use acdd_core::errors::AcddError;
use acdd_core::fs::confined_io::checked_child;
use std::collections::BTreeSet;
use std::fs;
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

/// Adapter building the canonical cleanup manifest from a [`RunGraphSnapshot`].
pub(crate) fn build_tombstone_cleanup_manifest_from_snapshot(
    snapshot: &RunGraphSnapshot,
    primary: &Path,
) -> Vec<ArchiveCleanupEntry> {
    let worktrees_managed = parse_profile_from_run(&snapshot.run)
        .is_ok_and(|p| p.git.worktrees == WorktreeLifecycle::Managed);
    let task_wt_br: Vec<(Option<&str>, Option<&str>)> = snapshot
        .nodes
        .iter()
        .filter(|n| n.is_shard_root())
        .map(|n| (n.worktree.as_deref(), n.branch.as_deref()))
        .collect();
    build_tombstone_cleanup_manifest_with_policy(
        &CleanupManifestInput {
            spec_path: snapshot.run.spec_path.as_deref(),
            run_worktree: snapshot.run.worktree.as_deref(),
            run_branch: snapshot.run.branch.as_deref(),
            task_worktrees_and_branches: &task_wt_br,
        },
        primary,
        worktrees_managed,
        Some(snapshot.run.run_name.as_str()),
    )
}

pub(crate) fn resume_pending_tombstone_cleanups_dyn(
    config: &StateEngineConfig,
    backend: &dyn StateBackend,
    layout: Option<&RepoWorktreeLayout>,
) -> Result<Vec<String>, AcddError> {
    let pending: Vec<_> = list_all_tombstones(backend)?
        .into_iter()
        .filter(|t| t.cleanup_pending)
        .collect();
    if pending.is_empty() {
        return Ok(Vec::new());
    }
    let primary = primary_workspace_root(config);
    let mut cleaned = Vec::new();
    let mut cleaned_ids = Vec::new();
    for tomb in &pending {
        let (items, all_ok) = cleanup_tombstone_resources(config, &primary, tomb, layout)?;
        cleaned.extend(items);
        if all_ok {
            cleaned_ids.push(tomb.run_id.clone());
        }
    }
    #[expect(clippy::let_underscore_must_use, reason = "pruning reruns later")]
    let _ = prune_old_run_trace_dirs(&primary, backend, config.retain_traces, None, None); // allow-discard: trace pruning retried on next cleanup
    if !cleaned_ids.is_empty() {
        exec_tx_with(backend, |tx| tx.mark_tombstones_cleaned(&cleaned_ids))?;
    }
    Ok(cleaned)
}

pub(in crate::usecases) fn cleanup_tombstone(
    config: &StateEngineConfig,
    backend: &dyn StateBackend,
    tomb: &RunTombstoneRecord,
    locked: Option<&RepoWorktreeLayout>,
) -> Result<Vec<String>, AcddError> {
    let primary = primary_workspace_root(config);
    let (cleaned, all_ok) = cleanup_tombstone_resources(config, &primary, tomb, locked)?;
    #[expect(clippy::let_underscore_must_use, reason = "pruning reruns later")]
    let _ = prune_old_run_trace_dirs(&primary, backend, config.retain_traces, None, None); // allow-discard: trace pruning retried on next cleanup
    if all_ok {
        exec_tx_with(backend, |tx| tx.mark_tombstone_cleaned(&tomb.run_id))?;
    }
    Ok(cleaned)
}

fn cleanup_tombstone_resources(
    config: &StateEngineConfig,
    primary: &Path,
    tomb: &RunTombstoneRecord,
    locked: Option<&RepoWorktreeLayout>,
) -> Result<(Vec<String>, bool), AcddError> {
    let mut workspaces = config
        .linked_workspaces
        .values()
        .map(|ws| canonicalize_macos_var(ws))
        .collect::<BTreeSet<_>>();
    if locked.is_none() && resolve_repo_layout_optional(primary)?.is_some() {
        workspaces.insert(primary.to_path_buf());
    }
    let mut cleaned = Vec::new();
    let mut all_ok = true;
    for entry in &tomb.cleanup_manifest {
        let path = Path::new(&entry.path_or_ref);
        let workspace = entry.workspace.as_deref().map(Path::new);
        if let Some(ws) = workspace
            .filter(|ws| !matches!(entry.kind.as_str(), "spec_file" | "worktree") && ws.exists())
        {
            workspaces.insert(canonicalize_macos_var(ws));
        }
        let result = match entry.kind.as_str() {
            "spec_file" => match checked_child(workspace.unwrap_or(primary), path) {
                Ok(target) if !target.exists() => continue,
                Ok(target) => fs::remove_file(target).is_ok(),
                Err(_) => false,
            },
            "worktree" => {
                remove_worktree_and_branch(primary, Some(path), None, entry.force).is_ok()
            }
            "branch" => {
                let force = entry.force
                    || (tomb.terminal_status == TerminalStatus::Completed
                        && tomb.closed_commit.as_ref().is_some_and(|closed| {
                            is_branch_merged_into_ref(primary, &entry.path_or_ref, closed.as_str()) // allow-discard: failed merge probe does not force-delete
                                .unwrap_or(false)
                        }));
                remove_worktree_and_branch(primary, None, Some(&entry.path_or_ref), force).is_ok()
            }
            _ => continue,
        };
        if result {
            cleaned.push(entry.path_or_ref.clone());
        }
        all_ok &= result;
    }
    match cleanup_run_refs(locked, &workspaces, &tomb.run_id) {
        Ok(refs) => cleaned.extend(refs),
        Err(_) => all_ok = false,
    }
    Ok((cleaned, all_ok))
}
