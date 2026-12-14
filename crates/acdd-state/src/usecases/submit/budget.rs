//! Blueprint `max_net_loc` enforcement and container budget override checks.

use crate::store::traits::StateBackend;
use crate::types::{
    BlackboardStatus, BlackboardTopic, GateNodeRecord, RunGraphSnapshot, ValidatedObservations,
};
use crate::usecases::config::StateEngineConfig;
use acdd_core::contracts::ids::TreeOid;
use acdd_core::errors::{AcddError, ErrorCode};
use acdd_core::file_roles::{classify_path, is_test_line};
use acdd_core::git::{read_git_blobs_at_paths_batch, run_git_raw};
use acdd_core::path_policy::{normalize_rel_path, WorkspacePathPolicy};
use acdd_core::ports::{BudgetFactsReq, BudgetTestFacts, CompositeDomainProvider};
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use super::freshness::SubmitPreflight;
use super::post_save::list_all_blackboard_items;

/// `GIT_ALTERNATE_OBJECT_DIRECTORIES` environment entry that lets Git read an unpublished candidate's objects.
fn alternate_objects_env(alt_object_dir: Option<&Path>) -> Option<(&'static str, String)> {
    let format = crate::git_ops::snapshot::format_git_alternate_object_dir;
    alt_object_dir.map(|dir| ("GIT_ALTERNATE_OBJECT_DIRECTORIES", format(dir)))
}

/// Blobs at `(rev, path)` pairs read in one `git cat-file --batch`, also resolving `alt_object_dir` objects.
pub fn git_blobs_at_paths(
    wt: &Path,
    specs: &[(&str, &str)],
    alt_object_dir: Option<&Path>,
) -> anyhow::Result<Vec<anyhow::Result<Option<String>>>> {
    let alt = alternate_objects_env(alt_object_dir);
    let env: Vec<_> = alt.iter().map(|(key, dir)| (*key, dir.as_str())).collect();
    read_git_blobs_at_paths_batch(wt, specs, &env)
}

/// Run `git -c core.quotePath=false -c diff.noprefix=false <args>` (stable `a/` `b/` diff headers whatever the
/// user config) with optional alternate objects and return stdout.
fn git_stdout(
    wt: &Path,
    args: &[&str],
    alt_object_dir: Option<&Path>,
) -> Result<Vec<u8>, AcddError> {
    let mut full = vec!["-c", "core.quotePath=false", "-c", "diff.noprefix=false"];
    full.extend_from_slice(args);
    let alt = alternate_objects_env(alt_object_dir);
    let env: Vec<_> = alt.iter().map(|(key, dir)| (*key, dir.as_str())).collect();
    let out = run_git_raw(wt, &full, None, &env, None)
        .map_err(|e| AcddError::new(ErrorCode::ExternalGitDrift, e.to_string()))?;
    if !out.status.success() {
        return Err(AcddError::new(
            ErrorCode::ExternalGitDrift,
            String::from_utf8_lossy(&out.stderr).trim().to_owned(),
        ));
    }
    Ok(out.stdout)
}

/// Run `git diff --no-ext-diff --no-renames -z <sub> <from> <to>` with optional alternate objects.
pub fn git_diff_z(
    wt: &Path,
    sub: &str,
    from: &str,
    to: &str,
    alt_object_dir: Option<&Path>,
) -> Result<Vec<u8>, AcddError> {
    let args = ["diff", "--no-ext-diff", "--no-renames", "-z", sub, from, to];
    git_stdout(wt, &args, alt_object_dir)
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

/// Compute scoped production net LOC (`added - deleted`) between `baseline` and `current`, excluding test-role
/// files and inline test lines. Inline lines are judged by `facts` (baseline spans for deleted lines, candidate
/// spans for added lines); facts bound to another tree are discarded and the built-in file-role classifier
/// decides test files with no inline exclusion.
pub fn compute_scoped_prod_net_loc(
    wt: &Path,
    baseline: &str,
    current: &TreeOid,
    scope: &[String],
    policy: &WorkspacePathPolicy,
    facts: Option<&BudgetTestFacts>,
    alt_object_dir: Option<&Path>,
) -> Result<i64, AcddError> {
    let facts = facts.filter(|f| f.candidate_tree == *current);
    let counted = |pb: &[u8]| {
        let rel = normalize_rel_path(&String::from_utf8_lossy(pb))?;
        let in_scope = scope.is_empty() || policy.is_scope_admitted(&rel, scope);
        let is_test = facts.map_or_else(
            || classify_path(&rel).is_test(),
            |f| f.test_files.contains(&rel),
        );
        (policy.is_candidate_included(&rel) && in_scope && !is_test).then_some(())
    };
    let raw = git_diff_z(wt, "--numstat", baseline, current.as_str(), alt_object_dir)?;
    let mut net: i64 = parse_numstat(&raw)
        .filter(|&(_, _, pb)| counted(pb).is_some())
        .map(|(add, del, _)| add - del)
        .sum();
    if let Some(facts) = facts {
        let patch = git_diff_z(wt, "-U0", baseline, current.as_str(), alt_object_dir)?;
        net -= inline_test_net(&patch, facts)
            .into_iter()
            .filter(|(path, _)| counted(path.as_bytes()).is_some())
            .map(|(_, test_net)| test_net)
            .sum::<i64>();
    }
    Ok(net)
}

/// Per-path `added - deleted` lines inside inline test spans, read from `-U0` hunks: added lines are judged by the
/// candidate spans and deleted lines by the baseline spans.
fn inline_test_net(patch: &[u8], facts: &BudgetTestFacts) -> BTreeMap<String, i64> {
    let range = |text: &str| {
        let token = text.split(' ').next().unwrap_or("");
        let (start, len) = token.split_once(',').unwrap_or((token, "1"));
        (
            start.parse::<usize>().unwrap_or(0),
            len.parse::<usize>().unwrap_or(0),
        )
    };
    let (mut path, mut per_path) = (String::new(), BTreeMap::<String, i64>::new());
    for line in String::from_utf8_lossy(patch).lines() {
        if let Some(file) = line
            .strip_prefix("--- a/")
            .or_else(|| line.strip_prefix("+++ b/"))
        {
            path = file.trim_end_matches('\t').to_owned();
        } else if let Some((old, new)) = line.strip_prefix("@@ -").and_then(|h| h.split_once(" +"))
        {
            let inside = |spans: &acdd_core::file_roles::TestLineSpans,
                          (start, len): (usize, usize)| {
                let file_spans = spans.get(&path).map_or(&[][..], Vec::as_slice);
                (start..start + len)
                    .filter(|&n| is_test_line(file_spans, false, n))
                    .count() as i64
            };
            *per_path.entry(path.clone()).or_default() +=
                inside(&facts.candidate_spans, range(new))
                    - inside(&facts.baseline_spans, range(old));
        }
    }
    per_path
}

/// The blueprint `max_net_loc` of the task `node` belongs to; `None` when no budget is enforced for it.
fn blueprint_max_net_loc(snapshot: &RunGraphSnapshot, node: &GateNodeRecord) -> Option<i64> {
    if snapshot.run.is_ephemeral {
        return None;
    }
    let task_ref = node.task_ref.as_ref()?;
    crate::context::slices::extract_pre_task_slice(snapshot, task_ref.as_str())?
        .get("max_net_loc")?
        .as_i64()
}

/// Content-bound budget facts for a preflighted submit, computed before `repo.lock` is taken; `None` when no
/// budget applies to the node or the host cannot supply the facts.
pub(super) fn collect_budget_test_facts(
    provider: &CompositeDomainProvider,
    pf: &SubmitPreflight,
) -> Option<BudgetTestFacts> {
    blueprint_max_net_loc(&pf.snapshot, &pf.node)?;
    if pf.current_tree.as_str().bytes().all(|b| b == b'0') {
        return None;
    }
    let baseline = pf
        .node
        .baseline_commit
        .clone()
        .or_else(|| crate::git_ops::commit::current_head_commit(&pf.target_worktree).ok())?;
    provider.budget_test_facts(&BudgetFactsReq {
        worktree: pf.target_worktree.clone(),
        baseline: baseline.to_string(),
        candidate_tree: pf.current_tree.clone(),
        scope: pf.admitted_scope.clone(),
        path_policy: pf.policy.clone(),
        alt_object_dir: None,
    })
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
    if machine_gate.save == crate::workflow::SavePolicy::None {
        return Ok(());
    }
    let (Some(task_ref), Some(max_net_loc)) =
        (&node.task_ref, blueprint_max_net_loc(snapshot, node))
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
    let admitted_scope = crate::machine::container_scope(snapshot, node);
    let net_loc = compute_scoped_prod_net_loc(
        target_worktree,
        baseline_commit.as_str(),
        current_tree,
        &admitted_scope,
        policy,
        observations.budget_test_facts.as_ref(),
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
