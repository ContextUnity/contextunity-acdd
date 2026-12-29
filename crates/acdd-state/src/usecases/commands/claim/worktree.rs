//! Worktree planning and run-spec digest verification for `claim` commands.

use crate::git_ops::commit::current_branch_name;
use crate::git_ops::worktree::{canonicalize_macos_var, CreateWorktreeReq, RepoWorktreeLayout};
use crate::types::{
    GateNodeRecord, IsolationMode, NodeKind, RunGraphSnapshot, RunRecord, WorktreeLifecycle,
};
use crate::usecases::commands::common::ensure_no_managed_worktree_collision;
use crate::usecases::config::StateEngineConfig;
use crate::usecases::lifecycle::{read_confined_utf8, resolve_node_worktree, LoadedRunGraph};
use crate::usecases::queries::find_profile_gate_def_for_node;
use crate::workflow::ResolvedWorkflow;
use acdd_core::config::WORKTREES_DIR;
use acdd_core::errors::{AcddError, ErrorCode};
use acdd_core::format::hash::sha256_hex;
use std::path::{Path, PathBuf};

/// Primary checkout facts shared by `claim_with_loaded` and `plan_claim_worktree` on both claim paths.
#[derive(Clone, Copy)]
pub(super) struct ClaimRepo<'a> {
    pub(super) primary: &'a Path,
    /// Held repository layout on the locked path; `None` on the lock-free path.
    pub(super) layout: Option<&'a RepoWorktreeLayout>,
    pub(super) has_git: bool,
}

/// Resolved target worktree, branch, and optional managed-worktree creation request.
pub(super) struct PlannedWorktree {
    pub(super) worktree: PathBuf,
    pub(super) branch: Option<String>,
    pub(super) create_req: Option<CreateWorktreeReq>,
}

/// Fail closed when the run spec present in the claimed worktree differs from the run's
/// `spec_digest` (a manual worktree without the spec file has no divergent copy to reject).
pub(super) fn ensure_claimed_spec_matches_run(
    run: &RunRecord,
    worktree: &Path,
) -> Result<(), AcddError> {
    let Some(rel) = run.spec_path.as_deref().filter(|_| !run.is_ephemeral) else {
        return Ok(());
    };
    // Only a genuinely absent path is skipped; symlinks and non-files fail closed below.
    if std::fs::symlink_metadata(worktree.join(rel))
        .is_err_and(|e| e.kind() == std::io::ErrorKind::NotFound)
    {
        return Ok(());
    }
    let raw = read_confined_utf8(worktree, rel)?;
    if sha256_hex(raw.as_bytes()) == run.spec_digest {
        return Ok(());
    }
    Err(AcddError::new(
        ErrorCode::SpecSchemaInvalid,
        format!(
            "spec '{rel}' in claimed worktree '{}' does not match the run spec digest",
            worktree.display()
        ),
    )
    .with_hint("rebase the task branch onto the run branch (which carries the synced spec), or amend the spec in the run worktree and run `acdd sync`"))
}

pub(super) fn plan_claim_worktree(
    config: &StateEngineConfig,
    repo: ClaimRepo<'_>,
    loaded: &LoadedRunGraph,
    node: &GateNodeRecord,
    override_wt: Option<&Path>,
) -> Result<PlannedWorktree, AcddError> {
    let snapshot = &loaded.snapshot;
    let profile = &loaded.profile;
    if let Some(wt) = override_wt {
        return plan_override_worktree(repo, snapshot, profile, node, wt);
    }
    if let Some(ref wt) = node.worktree {
        return Ok(PlannedWorktree {
            worktree: canonicalize_macos_var(Path::new(wt)),
            branch: node.branch.clone(),
            create_req: None,
        });
    }
    if let Some(planned) = plan_task_gate_worktree(repo, snapshot, profile, node) {
        return Ok(planned);
    }
    let worktree = resolve_node_worktree(config, &snapshot.run, node, None);
    let branch = if repo.has_git && worktree.exists() {
        current_branch_name(&worktree)?
    } else {
        snapshot.run.branch.clone()
    };
    Ok(PlannedWorktree {
        worktree,
        branch,
        create_req: None,
    })
}

fn plan_override_worktree(
    repo: ClaimRepo<'_>,
    snapshot: &RunGraphSnapshot,
    profile: &ResolvedWorkflow,
    node: &GateNodeRecord,
    wt: &Path,
) -> Result<PlannedWorktree, AcddError> {
    let canon = canonicalize_macos_var(wt);
    let branch = if repo.has_git && canon.exists() {
        current_branch_name(&canon)?
    } else {
        node.branch.clone()
    };
    if profile.git.worktrees == WorktreeLifecycle::Managed {
        let parent_wt = node.parent_id.as_ref().and_then(|pid| {
            snapshot
                .nodes
                .iter()
                .find(|n| n.node_id == *pid)
                .and_then(|p| p.worktree.as_deref())
        });
        let existing = node
            .worktree
            .as_deref()
            .or(parent_wt)
            .or(snapshot.run.worktree.as_deref());
        ensure_no_managed_worktree_collision(
            repo.primary,
            snapshot.run.run_name.as_str(),
            &canon,
            branch.as_deref(),
            existing,
        )?;
    }
    Ok(PlannedWorktree {
        worktree: canon,
        branch,
        create_req: None,
    })
}

fn plan_task_gate_worktree(
    repo: ClaimRepo<'_>,
    snapshot: &RunGraphSnapshot,
    profile: &ResolvedWorkflow,
    node: &GateNodeRecord,
) -> Option<PlannedWorktree> {
    if node.kind != NodeKind::Gate || node.task_ref.is_none() {
        return None;
    }
    let parent_task = crate::machine::graph::find_shard_root(snapshot, node)?;
    if let Some(ref pwt) = parent_task.worktree {
        return Some(PlannedWorktree {
            worktree: canonicalize_macos_var(Path::new(pwt)),
            branch: parent_task.branch.clone(),
            create_req: None,
        });
    }
    let is_mutating_gate = find_profile_gate_def_for_node(snapshot, profile, node)
        .is_some_and(|g| g.save != crate::workflow::SavePolicy::None);
    if !repo.has_git
        || !is_mutating_gate
        || snapshot.run.isolation != IsolationMode::Worktree
        || profile.git.worktrees != WorktreeLifecycle::Managed
    {
        return None;
    }
    let tref = parent_task.task_ref.as_ref()?;
    let wt_path = repo
        .primary
        .join(WORKTREES_DIR)
        .join(format!("{}-{tref}", snapshot.run.run_name));
    let canon_wt = canonicalize_macos_var(&wt_path);
    let branch_name = format!("task/{}-{tref}", snapshot.run.run_name);
    let base_ref = snapshot
        .run
        .branch
        .as_deref()
        .or(snapshot.run.target_base.as_deref())
        .unwrap_or("HEAD")
        .to_owned();
    let copy_paths: Vec<String> = snapshot.run.spec_path.iter().cloned().collect();
    Some(PlannedWorktree {
        worktree: canon_wt,
        branch: Some(branch_name.clone()),
        create_req: Some(CreateWorktreeReq {
            primary_worktree: repo.primary.to_path_buf(),
            worktree_path: wt_path,
            branch_name,
            base_ref,
            copy_uncommitted_paths: copy_paths,
        }),
    })
}
