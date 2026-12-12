//! Blueprint `max_net_loc` enforcement and container budget override checks.

use crate::store::traits::StateBackend;
use crate::types::{
    BlackboardStatus, BlackboardTopic, GateNodeRecord, RunGraphSnapshot, ValidatedObservations,
};
use crate::usecases::config::StateEngineConfig;
use acdd_core::contracts::ids::TreeOid;
use acdd_core::errors::{AcddError, ErrorCode};
use acdd_core::git::run_git_raw;
use acdd_core::path_policy::{normalize_rel_path, WorkspacePathPolicy};
use std::collections::BTreeSet;
use std::path::Path;

use super::post_save::list_all_blackboard_items;

/// Run `git diff --no-ext-diff --no-renames -z <sub> <from> <to>` with optional alternate objects.
pub fn git_diff_z(
    wt: &Path,
    sub: &str,
    from: &str,
    to: &str,
    alt_object_dir: Option<&Path>,
) -> Result<Vec<u8>, AcddError> {
    let args = [
        "-c",
        "core.quotePath=false",
        "diff",
        "--no-ext-diff",
        "--no-renames",
        "-z",
        sub,
        from,
        to,
    ];
    let alt = alt_object_dir.map(crate::git_ops::snapshot::format_git_alternate_object_dir);
    let env: Vec<_> = alt
        .as_deref()
        .map(|s| ("GIT_ALTERNATE_OBJECT_DIRECTORIES", s))
        .into_iter()
        .collect();
    let out = run_git_raw(wt, &args, None, &env, None)
        .map_err(|e| AcddError::new(ErrorCode::ExternalGitDrift, e.to_string()))?;
    if !out.status.success() {
        return Err(AcddError::new(
            ErrorCode::ExternalGitDrift,
            String::from_utf8_lossy(&out.stderr).trim().to_owned(),
        ));
    }
    Ok(out.stdout)
}

/// Parse NUL-delimited `git diff --numstat -z` records into `(added, removed, raw_path)` tuples.
pub fn parse_numstat(numstat: &[u8]) -> impl Iterator<Item = (i64, i64, &[u8])> {
    numstat.split(|&b| b == 0).filter_map(|rec| {
        let mut p = rec.splitn(3, |&b| b == b'\t');
        let (a, d, path) = (p.next()?, p.next()?, p.next()?);
        let col = |b: &[u8]| {
            if b == b"-" {
                Some(0)
            } else {
                std::str::from_utf8(b).ok()?.parse().ok()
            }
        };
        Some((col(a)?, col(d)?, path))
    })
}

/// Compute scoped production net LOC (`added - deleted`, excluding test paths) between `baseline` and `current`.
pub fn compute_scoped_prod_net_loc(
    wt: &Path,
    baseline: &str,
    current: &TreeOid,
    scope: &[String],
    policy: &WorkspacePathPolicy,
    alt_object_dir: Option<&Path>,
) -> Result<i64, AcddError> {
    let raw = git_diff_z(wt, "--numstat", baseline, current.as_str(), alt_object_dir)?;
    Ok(parse_numstat(&raw)
        .filter_map(|(add, del, pb)| {
            let rel = normalize_rel_path(&String::from_utf8_lossy(pb))?;
            let in_scope = scope.is_empty() || policy.is_scope_admitted(&rel, scope);
            (policy.is_candidate_included(&rel) && in_scope && !is_test_path(&rel))
                .then_some(add - del)
        })
        .sum())
}

/// Return `true` when `rel` follows a known repository test path convention.
pub fn is_test_path(rel: &str) -> bool {
    let low = rel.to_ascii_lowercase();
    let f = low.rsplit('/').next().unwrap_or(&low);
    low.split('/')
        .any(|s| matches!(s, "test" | "tests" | "__tests__"))
        || matches!(f, "tests.rs" | "test.rs")
        || f.starts_with("test_")
        || f.contains(".test.")
        || f.contains(".spec.")
        || "_test.rs,_tests.rs,_test.go,_test.py,_spec.rb"
            .split(',')
            .any(|s| f.ends_with(s))
}

pub(super) fn enforce_blueprint_max_net_loc(
    config: &StateEngineConfig,
    backend: &dyn StateBackend,
    snapshot: &RunGraphSnapshot,
    node: &GateNodeRecord,
    machine_gate: &crate::machine::MachineGateDef,
    target_worktree: &Path,
    observations: &ValidatedObservations,
) -> Result<(), AcddError> {
    if snapshot.run.is_ephemeral || machine_gate.save == crate::workflow::SavePolicy::None {
        return Ok(());
    }
    let Some(ref task_ref) = node.task_ref else {
        return Ok(());
    };
    let Some(max_net_loc) =
        crate::context::slices::extract_pre_task_slice(snapshot, task_ref.as_str())
            .and_then(|slice| slice.get("max_net_loc").and_then(serde_json::Value::as_i64))
    else {
        return Ok(());
    };
    let Some(baseline_commit) = node
        .baseline_commit
        .clone()
        .or_else(|| crate::git_ops::commit::current_head_commit(target_worktree).ok())
    else {
        return Ok(());
    };

    let current_tree = observations.current_tree.as_ref().ok_or_else(|| {
        AcddError::new(
            ErrorCode::BackendConflict,
            "submit observations are missing current_tree",
        )
    })?;
    let policy = observations.path_policy.as_ref().ok_or_else(|| {
        AcddError::new(
            ErrorCode::BackendConflict,
            "submit observations are missing path_policy",
        )
    })?;
    if current_tree.as_str().bytes().all(|b| b == b'0') {
        return Ok(());
    }
    let effective_tree = current_tree.clone();
    let admitted_scope = crate::machine::container_scope(snapshot, node);
    let net_loc = compute_scoped_prod_net_loc(
        target_worktree,
        baseline_commit.as_str(),
        &effective_tree,
        &admitted_scope,
        policy,
        None,
    )?;
    if net_loc <= max_net_loc {
        return Ok(());
    }

    let required = format!(
        "escalate (`submit --action escalate`) for a numeric `{{\"approved_max_net_loc\": N}}` decision (N >= {net_loc}) from architect/coordinator/operator in `acdd_blackboard` (topic: decisions); free-text `BUDGET_OVERRIDE` lines never lift the budget"
    );
    let fail = |message: String| Err(AcddError::new(ErrorCode::GateVerificationFailed, message));
    match latest_container_budget_approval(config, backend, snapshot, node)? {
        None => fail(format!(
            "task '{task_ref}' production net LOC delta (+{net_loc}) exceeds blueprint budget max_net_loc={max_net_loc}; reuse existing canonical owners or simplify the implementation, or {required}"
        )),
        Some((author, _)) if is_self_author(snapshot, node, machine_gate.agent.as_deref(), &author) => {
            fail(format!(
                "budget approval for task '{task_ref}' (+{net_loc} net LOC) cannot be self-approved by implementer '{author}'; {required}"
            ))
        }
        Some((author, approved)) if approved < net_loc => fail(format!(
            "latest budget approval for task '{task_ref}' (approved_max_net_loc={approved} by '{author}') does not cover the production net LOC delta (+{net_loc}); the latest approval governs, so {required}"
        )),
        Some(_) => Ok(()),
    }
}

/// Whether `author` is the claiming worker of `node` (any revision) or the gate role itself.
fn is_self_author(
    snapshot: &RunGraphSnapshot,
    node: &GateNodeRecord,
    gate_role: Option<&str>,
    author: &str,
) -> bool {
    let author = author.trim();
    gate_role.is_some_and(|role| author.eq_ignore_ascii_case(role))
        || node
            .worker_id
            .as_ref()
            .is_some_and(|w| w.as_str() == author)
        || snapshot
            .claims
            .iter()
            .any(|c| c.node_id == node.node_id && c.worker_id.as_str() == author)
}

/// Latest open numeric budget decision `(author, approved_max_net_loc)` posted on the task container.
fn latest_container_budget_approval(
    config: &StateEngineConfig,
    backend: &dyn StateBackend,
    snapshot: &RunGraphSnapshot,
    node: &GateNodeRecord,
) -> Result<Option<(String, i64)>, AcddError> {
    let container_id = node.parent_id.as_deref().unwrap_or(&node.node_id);
    let container_node_ids: BTreeSet<&str> = snapshot
        .nodes
        .iter()
        .filter(|n| n.node_id == container_id || n.parent_id.as_deref() == Some(container_id))
        .map(|n| n.node_id.as_str())
        .collect();
    let latest = list_all_blackboard_items(config, backend, &snapshot.run.run_id)?
        .into_iter()
        .filter(|item| {
            item.status == BlackboardStatus::Open
                && item.topic == BlackboardTopic::Decisions
                && item
                    .node_id
                    .as_deref()
                    .is_some_and(|nid| container_node_ids.contains(nid))
        })
        .filter_map(|item| {
            let approved = parse_numeric_budget_approval(&item.payload)?;
            Some(((item.created_at, item.id), item.author, approved))
        })
        .max_by(|a, b| a.0.cmp(&b.0))
        .map(|(_, author, approved)| (author, approved));
    Ok(latest)
}

/// Parse `{"approved_max_net_loc": N, ...}` or an `approved_budget: N` line; anything else is not an approval.
fn parse_numeric_budget_approval(payload: &str) -> Option<i64> {
    const TEXT_PREFIX: &str = "approved_budget:";
    let trimmed = payload.trim();
    if let Ok(val) = serde_json::from_str::<serde_json::Value>(trimmed) {
        return val
            .get("approved_max_net_loc")
            .and_then(serde_json::Value::as_i64);
    }
    trimmed.lines().find_map(|raw_line| {
        let line = raw_line.trim();
        line.get(..TEXT_PREFIX.len())
            .filter(|head| head.eq_ignore_ascii_case(TEXT_PREFIX))?;
        line[TEXT_PREFIX.len()..].trim().parse::<i64>().ok()
    })
}
