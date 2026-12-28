//! Blueprint `max_net_loc` enforcement and container budget override checks.

use crate::context::BudgetStatus;
use crate::machine::{MachineGateDef, MachineProfileInput};
use crate::store::traits::StateBackend;
use crate::types::{
    BlackboardStatus, BlackboardTopic, GateNodeRecord, NodeKind, RunGraphSnapshot,
    ValidatedObservations,
};
use crate::usecases::config::StateEngineConfig;
use acdd_core::contracts::ids::{CommitOid, TreeOid};
use acdd_core::errors::{AcddError, ErrorCode};
use acdd_core::file_roles::{classify_path, is_test_line};
use acdd_core::git::{read_git_blobs_at_paths_batch, run_git_raw};
use acdd_core::path_policy::{normalize_rel_path, WorkspacePathPolicy};
use acdd_core::ports::{BudgetFactsReq, BudgetTestFacts, CompositeDomainProvider};
use std::collections::BTreeMap;
use std::path::Path;

use super::freshness::SubmitPreflight;
use super::post_save::list_all_blackboard_items;

/// `GIT_ALTERNATE_OBJECT_DIRECTORIES` environment entry (when set) that lets Git read an unpublished candidate's objects.
fn alternate_objects_env(alt_dir: Option<&str>) -> Vec<(&'static str, &str)> {
    alt_dir
        .map(|dir| ("GIT_ALTERNATE_OBJECT_DIRECTORIES", dir))
        .into_iter()
        .collect()
}

/// Blobs at `(rev, path)` pairs read in one `git cat-file --batch`, also resolving `alt_object_dir` objects.
pub fn git_blobs_at_paths(
    wt: &Path,
    specs: &[(&str, &str)],
    alt_object_dir: Option<&Path>,
) -> Result<Vec<Result<Option<String>, acdd_core::git::GitError>>, acdd_core::git::GitError> {
    let alt_dir = alt_object_dir.map(crate::git_ops::temp_index::format_git_alternate_object_dir);
    let env = alternate_objects_env(alt_dir.as_deref());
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
    let alt_dir = alt_object_dir.map(crate::git_ops::temp_index::format_git_alternate_object_dir);
    let env = alternate_objects_env(alt_dir.as_deref());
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
                i64::try_from(
                    (start..start + len)
                        .filter(|&n| is_test_line(file_spans, false, n))
                        .count(),
                )
                .unwrap_or(i64::MAX)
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

/// One task gate's candidate tree whose scoped production net LOC is measured.
pub(crate) struct BudgetTarget<'a> {
    pub(crate) snapshot: &'a RunGraphSnapshot,
    pub(crate) node: &'a GateNodeRecord,
    pub(crate) worktree: &'a Path,
    pub(crate) tree: &'a TreeOid,
    pub(crate) policy: &'a WorkspacePathPolicy,
}

impl BudgetTarget<'_> {
    /// The node's claim baseline, else the worktree `HEAD`; `None` for an unobserved (all-zero) tree.
    fn baseline(&self) -> Option<CommitOid> {
        (!self.tree.as_str().bytes().all(|b| b == b'0')).then_some(())?;
        (self.node.baseline_commit.clone())
            // allow-discard: unborn HEAD yields no baseline for budget display
            .or_else(|| crate::git_ops::commit::current_head_commit(self.worktree).ok())
    }

    /// Content-bound budget facts for the tree over `scope`; `None` when the host cannot supply them.
    fn facts(
        &self,
        provider: &CompositeDomainProvider,
        scope: &[String],
    ) -> Option<BudgetTestFacts> {
        provider.budget_test_facts(&BudgetFactsReq {
            worktree: self.worktree.to_path_buf(),
            baseline: self.baseline()?.to_string(),
            candidate_tree: self.tree.clone(),
            scope: scope.to_vec(),
            path_policy: self.policy.clone(),
            alt_object_dir: None,
        })
    }

    /// The sole [`BudgetStatus`] derivation (blueprint `max_net_loc`, latest numeric approval, scoped net LOC) with
    /// the approval author; `None` when neither a blueprint budget nor an approval applies or the tree is unobserved.
    fn status(
        &self,
        (config, backend): (&StateEngineConfig, &dyn StateBackend),
        scope: &[String],
        facts: Option<&BudgetTestFacts>,
    ) -> Result<Option<(BudgetStatus, Option<String>)>, AcddError> {
        let (snapshot, node) = (self.snapshot, self.node);
        let max_net_loc = blueprint_max_net_loc(snapshot, node);
        let approval = latest_container_budget_approval(config, backend, snapshot, node)?;
        let applies = max_net_loc.is_some() || approval.is_some();
        let Some(baseline) = self.baseline().filter(|_| applies) else {
            return Ok(None);
        };
        let wt = self.worktree;
        let net_loc = compute_scoped_prod_net_loc(
            wt,
            baseline.as_str(),
            self.tree,
            scope,
            self.policy,
            facts,
            None,
        )?;
        let (author, approved) = approval.unzip();
        let remaining = approved
            .or(max_net_loc)
            .map(|budget| budget.saturating_sub(net_loc));
        Ok(Some((
            BudgetStatus {
                max_net_loc,
                approved,
                net_loc,
                remaining,
            },
            author,
        )))
    }
}

/// Content-bound budget facts for a preflighted submit, computed before `repo.lock` is taken; `None` when no
/// budget applies to the node or the host cannot supply the facts.
pub(super) fn collect_budget_test_facts(
    provider: &CompositeDomainProvider,
    pf: &SubmitPreflight,
) -> Option<BudgetTestFacts> {
    blueprint_max_net_loc(pf.snapshot, pf.node)?;
    let worktree = pf.target_worktree.as_path();
    let (snapshot, node, tree, policy) = (pf.snapshot, pf.node, &pf.current_tree, &pf.policy);
    let target = BudgetTarget {
        snapshot,
        node,
        worktree,
        tree,
        policy,
    };
    target.facts(provider, &pf.admitted_scope)
}

/// Live budget of a budget-enforced task gate for claim and verify responses (best effort).
pub(crate) fn live_budget_status(
    (config, backend): (&StateEngineConfig, &dyn StateBackend),
    provider: &CompositeDomainProvider,
    profile: &MachineProfileInput,
    target: &BudgetTarget<'_>,
) -> Option<BudgetStatus> {
    let (snapshot, node) = (target.snapshot, target.node);
    let gate = crate::usecases::verify::find_machine_gate(snapshot, profile, node).ok()?; // allow-discard: best-effort live budget display returns None
    let enforced = is_budget_enforced_gate(profile, snapshot, node, gate).ok()?; // allow-discard: best-effort live budget display returns None
    enforced.then_some(())?;
    let scope = crate::machine::container_scope(snapshot, node);
    let facts = target.facts(provider, &scope);
    let status = target.status((config, backend), &scope, facts.as_ref());
    status.ok().flatten().map(|(status, _)| status)
}

/// Fail a budget-enforced gate's submit whose production net LOC exceeds the blueprint budget without a covering approval.
pub(super) fn enforce_blueprint_max_net_loc(
    pf: &SubmitPreflight,
    profile: &MachineProfileInput,
    observations: &ValidatedObservations,
) -> Result<(), AcddError> {
    let (config, backend, snapshot, node, machine_gate) =
        (pf.config, pf.backend, pf.snapshot, pf.node, pf.machine_gate);
    if !is_budget_enforced_gate(profile, snapshot, node, machine_gate)? {
        return Ok(());
    }
    let (Some(task_ref), Some(_)) = (&node.task_ref, blueprint_max_net_loc(snapshot, node)) else {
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
    let worktree = pf.target_worktree.as_path();
    let target = BudgetTarget {
        snapshot,
        node,
        worktree,
        tree: current_tree,
        policy,
    };
    let facts = observations.budget_test_facts.as_ref();
    let Some((status, author)) = target.status((config, backend), &pf.admitted_scope, facts)?
    else {
        return Ok(());
    };
    let (Some(max_net_loc), net_loc) = (status.max_net_loc, status.net_loc) else {
        return Ok(());
    };
    if net_loc <= max_net_loc {
        return Ok(());
    }

    let required = format!(
        "escalate (`submit --action escalate`) for a numeric `{{\"approved_max_net_loc\": N}}` decision (N >= {net_loc}) from architect/coordinator/operator in `acdd_blackboard` (topic: decisions); free-text `BUDGET_OVERRIDE` lines never lift the budget"
    );
    let fail = |message: String| Err(AcddError::new(ErrorCode::GateVerificationFailed, message));
    match (author, status.approved) {
        (Some(author), _) if is_self_author(snapshot, node, machine_gate.agent.as_deref(), &author) => {
            fail(format!(
                "budget approval for task '{task_ref}' (+{net_loc} net LOC) cannot be self-approved by implementer '{author}'; {required}"
            ))
        }
        (Some(author), Some(approved)) if approved < net_loc => fail(format!(
            "latest budget approval for task '{task_ref}' (approved_max_net_loc={approved} by '{author}') does not cover the production net LOC delta (+{net_loc}); the latest approval governs, so {required}"
        )),
        (Some(_), Some(_)) => Ok(()),
        _ => fail(format!(
            "task '{task_ref}' production net LOC delta (+{net_loc}) exceeds blueprint budget max_net_loc={max_net_loc}; reuse existing canonical owners or simplify the implementation, or {required}"
        )),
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

/// Latest open numeric budget decision `(author, approved_max_net_loc)` posted on (or addressed to) the gate or its container.
fn latest_container_budget_approval(
    config: &StateEngineConfig,
    backend: &dyn StateBackend,
    snapshot: &RunGraphSnapshot,
    node: &GateNodeRecord,
) -> Result<Option<(String, i64)>, AcddError> {
    let latest = list_all_blackboard_items(config, backend, &snapshot.run.run_id)?
        .into_iter()
        .filter(|item| {
            item.status == BlackboardStatus::Open
                && item.topic == BlackboardTopic::Decisions
                && item
                    .node_id
                    .as_ref()
                    .or(item.recipient_node_id.as_ref())
                    .is_some_and(|nid| is_budget_target_of(node, nid.as_str()))
        })
        .filter_map(|item| {
            let approved =
                crate::types::BlackboardRecord::parse_numeric_budget_approval(&item.payload)?;
            Some(((item.created_at, item.id), item.author, approved))
        })
        .max_by(|a, b| a.0.cmp(&b.0))
        .map(|(_, author, approved)| (author, approved));
    Ok(latest)
}

/// Whether a decision targeting `target` binds the budget of `gate_node`: the gate itself or its own container.
fn is_budget_target_of(gate_node: &GateNodeRecord, target: &str) -> bool {
    gate_node.node_id.as_str() == target
        || gate_node.parent_id.as_ref().map(|p| p.as_str()) == Some(target)
}

/// Recursively check whether any gate in `gates` resets context to `target_id` via `fail:` or `on_exhausted:`.
fn gates_reset_target(gates: &[MachineGateDef], target_id: &str) -> bool {
    gates.iter().any(|g| {
        g.fail.as_ref().is_some_and(|f| f.resets_target(target_id))
            || g.on_exhausted.as_deref() == Some(target_id)
            || gates_reset_target(&g.children, target_id)
            || g.swarm
                .as_ref()
                .is_some_and(|sw| gates_reset_target(&sw.gates, target_id))
    })
}

/// Whether submitting `node` through `gate` enforces the blueprint budget (a mutable task implementation gate).
fn is_budget_enforced_gate(
    profile: &MachineProfileInput,
    snapshot: &RunGraphSnapshot,
    node: &GateNodeRecord,
    gate: &MachineGateDef,
) -> Result<bool, AcddError> {
    let is_reset_context_target = gates_reset_target(&profile.gates, gate.id.as_str());
    Ok(node.kind == NodeKind::Gate
        && node.task_ref.is_some()
        && gate.save != crate::workflow::SavePolicy::None
        && !gate.save.immutable()
        && !profile.gate_closes_container(snapshot, node, gate)?
        && gate.independent_from.is_empty()
        && gate.need.is_empty()
        && !is_reset_context_target)
}

/// Whether `payload` is a numeric budget approval whose `target` is neither a budget-enforced gate with a blueprint
/// `max_net_loc` nor its container.
pub(crate) fn is_unbound_budget_approval(
    snapshot: &RunGraphSnapshot,
    profile: &MachineProfileInput,
    payload: &str,
    target: Option<&str>,
) -> Result<bool, AcddError> {
    if crate::types::BlackboardRecord::parse_numeric_budget_approval(payload).is_none() {
        return Ok(false);
    }
    let Some(target) = target else {
        return Ok(true);
    };
    for node in &snapshot.nodes {
        if node.kind == NodeKind::Gate
            && is_budget_target_of(node, target)
            && blueprint_max_net_loc(snapshot, node).is_some()
        {
            let gate = crate::usecases::verify::find_machine_gate(snapshot, profile, node)?;
            if is_budget_enforced_gate(profile, snapshot, node, gate)? {
                return Ok(false);
            }
        }
    }
    Ok(true)
}
