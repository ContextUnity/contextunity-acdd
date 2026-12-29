//! Wave-boundary branch integration and post-task root gate unblocking for `acdd run`.

use crate::git_ops::commit::{current_branch_name, is_protected_main_branch};
use crate::git_ops::integrate::{
    abort_in_progress_git_ops, integrate_task_branch, verify_tasks_integrated, IntegrateTaskReq,
};
use crate::git_ops::worktree::canonicalize_macos_var;
use crate::machine::graph::{build_preconditions, is_post_task_root_node};
use crate::machine::schedule::all_non_cancelled_tasks_completed;
use crate::store::traits::{exec_tx_with, StateBackend};
use crate::types::{GateNodeRecord, NodeStatus, RunGraphSnapshot, TransitionPlan};
use crate::usecases::config::StateEngineConfig;
use crate::usecases::lifecycle::{collect_integration_inputs, with_repo_lock_and_maintenance};
use acdd_core::contracts::ids::{RunId, TaskRef};
use acdd_core::errors::{AcddError, ErrorCode};
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

pub(super) fn land_completed_task_branches(
    config: &StateEngineConfig,
    backend: &dyn StateBackend,
    run_id: &RunId,
    allow_main: bool,
    already_integrated: &mut BTreeSet<TaskRef>,
) -> Result<Vec<TaskRef>, AcddError> {
    with_repo_lock_and_maintenance(config, backend, |primary, _layout| {
        land_completed_task_branches_locked(
            backend,
            primary,
            run_id,
            allow_main,
            already_integrated,
        )
    })
}

fn land_completed_task_branches_locked(
    backend: &dyn StateBackend,
    primary: &Path,
    run_id: &RunId,
    allow_main: bool,
    already_integrated: &mut BTreeSet<TaskRef>,
) -> Result<Vec<TaskRef>, AcddError> {
    let snapshot = backend
        .load_run_graph(run_id)?
        .ok_or_else(|| AcddError::new(ErrorCode::RunSelectorAmbiguous, "run missing"))?;
    let run_worktree = snapshot
        .run
        .worktree
        .as_deref()
        .map(|p| canonicalize_macos_var(Path::new(p)))
        .unwrap_or_else(|| primary.to_path_buf());
    abort_in_progress_git_ops(&run_worktree)?;

    let run_branch = current_branch_name(&run_worktree)?;
    if is_protected_main_branch(run_branch.as_deref()) && !allow_main {
        return Err(AcddError::new(
            ErrorCode::MainBranchProtected,
            format!(
                "refusing wave integration onto protected branch '{}' without --allow-main",
                run_branch.as_deref().unwrap_or("main")
            ),
        ));
    }

    let mut completed_tasks: Vec<&GateNodeRecord> = snapshot
        .nodes
        .iter()
        .filter(|n| n.is_shard_root() && n.status == NodeStatus::Completed)
        .collect();
    completed_tasks.sort_by_key(|n| n.seq_order);

    let mut landed = Vec::new();
    for task_node in completed_tasks {
        let Some(ref tref) = task_node.task_ref else {
            continue;
        };
        if already_integrated.contains(tref) {
            continue;
        }
        let Some(accepted_tree) = task_node
            .accepted_tree
            .as_ref()
            .filter(|t| !t.as_str().bytes().all(|b| b == b'0'))
        else {
            continue;
        };
        let Some(ref source_branch) = task_node.branch else {
            continue;
        };
        if run_branch.as_deref() == Some(source_branch.as_str()) {
            continue;
        }
        let source_wt = task_node.worktree.as_deref().map(PathBuf::from);
        if let Some(swt) = source_wt.as_ref().filter(|p| p.exists()) {
            abort_in_progress_git_ops(swt)?;
        }

        let resp = integrate_task_branch(&IntegrateTaskReq {
            target_worktree: run_worktree.clone(),
            source_worktree: source_wt,
            source_branch: source_branch.clone(),
            run_id: snapshot.run.run_id.clone(),
            task_ref: tref.clone(),
            accepted_tree: accepted_tree.clone(),
            allow_main,
        })?;
        if resp.integrated_commit.is_some() {
            already_integrated.insert(tref.clone());
            landed.push(tref.clone());
        }
    }

    if all_non_cancelled_tasks_completed(&snapshot) {
        maybe_unblock_first_post_task_node(backend, &snapshot, &run_worktree)?;
    }
    Ok(landed)
}

fn maybe_unblock_first_post_task_node(
    backend: &dyn StateBackend,
    snapshot: &RunGraphSnapshot,
    run_worktree: &Path,
) -> Result<(), AcddError> {
    let inputs = collect_integration_inputs(snapshot);
    if !verify_tasks_integrated(&snapshot.run.run_id, run_worktree, &inputs)?.is_empty() {
        return Ok(());
    }
    let Some(first_post) = snapshot
        .nodes
        .iter()
        .filter(|n| is_post_task_root_node(snapshot, n))
        .min_by_key(|n| n.seq_order)
        .filter(|n| n.status == NodeStatus::Pending)
    else {
        return Ok(());
    };
    let mut plan = TransitionPlan::new(build_preconditions(
        snapshot,
        &[first_post.node_id.as_str()],
        None,
    ));
    plan.set_node_status(first_post.node_id.as_str(), NodeStatus::Ready);
    exec_tx_with(backend, |tx| {
        tx.apply_transition_plan(&snapshot.run.run_id, &plan)
    })
}
