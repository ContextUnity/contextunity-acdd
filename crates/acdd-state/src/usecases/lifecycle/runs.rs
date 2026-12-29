//! Active run loading/resolution, tombstone cleanup manifests, run ID generation, and integration checks.

use super::io::list_all_runs;
use super::repo_lock::resolve_repo_layout_optional;
use super::specs::{parse_profile_from_run, to_machine_profile};
use super::workspace::{build_path_policy, primary_workspace_root};
use crate::git_ops::integrate::{verify_tasks_integrated, TaskIntegrationCheckInput};
use crate::git_ops::worktree::canonicalize_macos_var;
use crate::machine::{container_scope, MachineProfileInput};
use crate::store::traits::StateReader;
use crate::types::{
    GateNodeRecord, IsolationMode, NodeStatus, RunGraphSnapshot, RunRecord, RunStatus,
};
use crate::usecases::config::StateEngineConfig;
use crate::workflow::ResolvedWorkflow;
use acdd_core::contracts::ids::TaskRef;
use acdd_core::errors::{AcddError, ErrorCode};
use acdd_core::path_policy::WorkspacePathPolicy;
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

/// Active run graph snapshot paired with its parsed resolved and machine profiles.
pub struct LoadedRunGraph {
    /// Loaded run record and full graph snapshot (`nodes`, `dependencies`, `subtasks`, `claims`, `traces`, `artifacts`).
    pub snapshot: RunGraphSnapshot,
    /// Parsed resolved gate profile from `runs.profile_json`.
    pub profile: ResolvedWorkflow,
    /// Pure state-machine representation of `profile`.
    pub machine_profile: MachineProfileInput,
}

impl LoadedRunGraph {
    /// Resolve a checkout-scoped [`WorkspacePathPolicy`] for `target_worktree` using
    /// the already-loaded run record.
    pub fn path_policy(
        &self,
        config: &StateEngineConfig,
        reader: &dyn StateReader,
        target_worktree: Option<&Path>,
    ) -> Result<WorkspacePathPolicy, AcddError> {
        build_path_policy(
            config,
            reader,
            &[],
            Some(&self.snapshot.run),
            target_worktree,
        )
    }

    /// Replace the snapshot with a fresh read of the same run; the run profile is immutable per run.
    pub(crate) fn reload_snapshot(&mut self, reader: &dyn StateReader) -> Result<(), AcddError> {
        self.snapshot = reader
            .load_run_graph(&self.snapshot.run.run_id)?
            .ok_or_else(|| {
                AcddError::new(
                    ErrorCode::BackendConflict,
                    format!(
                        "run '{}' disappeared while reloading its graph snapshot",
                        self.snapshot.run.run_id
                    ),
                )
            })?;
        Ok(())
    }
}

/// Resolve an active run, load its graph snapshot, and parse its resolved and machine profiles.
pub fn load_active_run_graph(
    config: &StateEngineConfig,
    reader: &dyn StateReader,
    run_selector: Option<&str>,
    worktree_override: Option<&Path>,
) -> Result<LoadedRunGraph, AcddError> {
    let run = resolve_active_run(config, reader, run_selector, worktree_override)?;
    let snapshot = reader
        .load_run_graph(&run.run_id)?
        .ok_or_else(|| AcddError::new(ErrorCode::RunSelectorAmbiguous, "run graph missing"))?;
    let profile = parse_profile_from_run(&snapshot.run)?;
    let spec_cols = acdd_core::spec::effective_spec_collections(&config.spec_collections);
    let machine_profile = to_machine_profile(&profile, Some(&spec_cols))?;
    Ok(LoadedRunGraph {
        snapshot,
        profile,
        machine_profile,
    })
}

/// Resolve an active `RunRecord` using `--run <id|name>` -> worktree -> single active run in primary worktree.
pub fn resolve_active_run(
    config: &StateEngineConfig,
    reader: &dyn StateReader,
    run_selector: Option<&str>,
    worktree_override: Option<&Path>,
) -> Result<RunRecord, AcddError> {
    resolve_run_optional(config, reader, run_selector, worktree_override, true)?.ok_or_else(|| {
        AcddError::new(
            ErrorCode::RunSelectorAmbiguous,
            "no active run found for this workspace or worktree",
        )
        .with_hint("pass --run <run_id|run_name> or start a run with 'acdd start'")
    })
}

/// Resolve a `RunRecord` without failing when the workspace has zero active runs (unless selector is ambiguous/missing).
pub fn resolve_run_optional(
    config: &StateEngineConfig,
    reader: &dyn StateReader,
    run_selector: Option<&str>,
    worktree_override: Option<&Path>,
    active_only: bool,
) -> Result<Option<RunRecord>, AcddError> {
    if let Some(sel) = run_selector {
        let trimmed = sel.trim();
        if trimmed.is_empty() {
            return Err(AcddError::new(
                ErrorCode::RunSelectorAmbiguous,
                "run selector cannot be empty",
            ));
        }
        let all = list_all_runs(
            reader,
            if active_only {
                Some(RunStatus::Active)
            } else {
                None
            },
        )?;
        let matches: Vec<RunRecord> = all
            .into_iter()
            .filter(|r| r.run_id.as_str() == trimmed || r.run_name.as_str() == trimmed)
            .collect();
        return match matches.len() {
            0 => Err(AcddError::new(
                ErrorCode::RunSelectorAmbiguous,
                format!("no run matching '{trimmed}'"),
            )),
            1 => Ok(Some(matches.into_iter().next().expect("checked len == 1"))),
            _ => Err(AcddError::new(
                ErrorCode::RunSelectorAmbiguous,
                format!("multiple runs match selector '{trimmed}'"),
            )),
        };
    }

    let target_wt = worktree_override.unwrap_or(&config.worktree);
    let wt_str = target_wt.to_string_lossy();
    if let Some(run) = reader.resolve_active_run_by_worktree(&wt_str)? {
        return Ok(Some(run));
    }
    let canon_wt = canonicalize_macos_var(target_wt);
    let canon_str = canon_wt.to_string_lossy();
    if canon_str != wt_str {
        if let Some(run) = reader.resolve_active_run_by_worktree(&canon_str)? {
            return Ok(Some(run));
        }
    }

    let active = list_all_runs(reader, Some(RunStatus::Active))?;
    let is_primary = canon_wt == primary_workspace_root(config);
    match active.len() {
        0 => Ok(None),
        1 if is_primary => Ok(Some(active.into_iter().next().expect("checked len == 1"))),
        1 => Err(AcddError::new(
            ErrorCode::RunSelectorAmbiguous,
            format!(
                "active run exists, but worktree '{}' is not bound to it",
                target_wt.display()
            ),
        )
        .with_hint("specify --run <run_id|run_name> or --worktree <path>")),
        _ => Err(AcddError::new(
            ErrorCode::RunSelectorAmbiguous,
            format!(
                "{} active runs exist and current worktree '{}' does not uniquely select one",
                active.len(),
                target_wt.display()
            ),
        )
        .with_hint("specify --run <run_id|run_name> or --worktree <path>")),
    }
}

/// Compute `unintegrated_tasks` against `run_worktree` when `Worktree` isolation and all tasks are completed.
pub fn compute_unintegrated_tasks(
    config: &StateEngineConfig,
    snapshot: &RunGraphSnapshot,
) -> Result<Vec<TaskRef>, AcddError> {
    if snapshot.run.isolation != IsolationMode::Worktree
        || !crate::machine::schedule::all_non_cancelled_tasks_completed(snapshot)
    {
        return Ok(Vec::new());
    }
    let primary = primary_workspace_root(config);
    let run_wt = snapshot
        .run
        .worktree
        .as_deref()
        .map(PathBuf::from)
        .unwrap_or(primary);
    if resolve_repo_layout_optional(&run_wt)?.is_none() {
        return Ok(Vec::new());
    }
    let inputs = collect_integration_inputs(snapshot);
    verify_tasks_integrated(&snapshot.run.run_id, &run_wt, &inputs)
}

/// Collect `TaskIntegrationCheckInput` descriptors for all completed tasks in `snapshot`.
pub fn collect_integration_inputs(snapshot: &RunGraphSnapshot) -> Vec<TaskIntegrationCheckInput> {
    let completed_tasks: BTreeMap<&TaskRef, &GateNodeRecord> = snapshot
        .nodes
        .iter()
        .filter(|n| n.is_shard_root() && n.status == NodeStatus::Completed)
        .filter_map(|n| n.task_ref.as_ref().map(|tr| (tr, n)))
        .collect();

    let mut out = Vec::new();
    for (tref, task_node) in &completed_tasks {
        let Some(initial_claim_tree) =
            crate::types::CandidateTree::from_tree_oid(task_node.claim_tree.as_ref())
                .as_tree_oid()
                .cloned()
        else {
            continue;
        };
        let Some(accepted_tree) =
            crate::types::CandidateTree::from_tree_oid(task_node.accepted_tree.as_ref())
                .as_tree_oid()
                .cloned()
        else {
            continue;
        };
        let mut downstream = Vec::new();
        for other_ref in completed_tasks.keys() {
            if other_ref != tref && is_transitively_dependent(snapshot, other_ref, tref) {
                downstream.push((*other_ref).clone());
            }
        }
        out.push(TaskIntegrationCheckInput {
            task_ref: (*tref).clone(),
            initial_claim_tree: initial_claim_tree.clone(),
            accepted_tree: accepted_tree.clone(),
            admitted_scope: container_scope(snapshot, task_node),
            downstream_tasks: downstream,
        });
    }
    out
}

fn is_transitively_dependent<'a>(
    snapshot: &'a RunGraphSnapshot,
    candidate_downstream: &'a TaskRef,
    ancestor: &'a TaskRef,
) -> bool {
    let mut visited: BTreeSet<&TaskRef> = BTreeSet::new();
    let mut stack = vec![candidate_downstream];
    while let Some(cur) = stack.pop() {
        if !visited.insert(cur) {
            continue;
        }
        for dep in &snapshot.dependencies {
            if dep.task_ref == *cur && dep.depends_on_run_id == snapshot.run.run_id {
                if let Some(tref) = dep.depends_on_ref.task_ref() {
                    if tref == ancestor {
                        return true;
                    }
                    stack.push(tref);
                }
            }
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;
    use acdd_core::contracts::ids::{RunId, TreeOid};

    #[test]
    fn collect_integration_inputs_skips_zero_claim_and_accepted_trees() {
        let run_id = RunId::new("run-zero-tree").expect("run_id");
        let zero = TreeOid::new("0".repeat(40)).expect("zero tree");
        let real = TreeOid::new("a".repeat(40)).expect("real tree");
        for (claim, accepted, expected_len) in [
            (zero.clone(), real.clone(), 0),
            (real.clone(), zero, 0),
            (real.clone(), real, 1),
        ] {
            let mut snap = crate::types::sample_snapshot(&run_id);
            let root = snap
                .nodes
                .iter_mut()
                .find(|n| n.is_shard_root())
                .expect("shard root");
            root.status = NodeStatus::Completed;
            root.claim_tree = Some(claim.clone());
            root.accepted_tree = Some(accepted.clone());
            let inputs = collect_integration_inputs(&snap);
            assert_eq!(inputs.len(), expected_len);
            if expected_len == 1 {
                assert_eq!(inputs[0].initial_claim_tree, claim);
                assert_eq!(inputs[0].accepted_tree, accepted);
            }
        }
    }
}
