//! Tier 1 review signals (`round_deltas`, `modified_existing_tests`, `foreign_scope_writes`).

use super::types::*;
use crate::machine::schedule::{contended_task_nodes, ScopeContention::Reserved};
use crate::machine::{container_scope, graph::find_shard_root};
use crate::types::{ClaimOutcome, GateNodeRecord, RunGraphSnapshot};
use crate::workflow::{GateDef, ProofDef, ProofKind};
use acdd_core::{errors::*, git::*, ids::TreeOid, path_policy::*};
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

pub(crate) const MAX_SIGNAL_ITEMS: usize = 8;

fn git_diff_z(wt: &Path, sub: &str, from: &str, to: &str) -> Result<Vec<u8>, AcddError> {
    let mut args = vec!["-c", "core.quotePath=false", "diff", "--no-ext-diff"];
    args.extend(["--no-renames", "-z", sub, from, to]);
    let out = git_command(wt, &args)
        .map_err(|e| AcddError::new(ErrorCode::ExternalGitDrift, e.to_string()))?;
    if out.status.success() {
        return Ok(out.stdout);
    }
    let msg = String::from_utf8_lossy(&out.stderr).trim().to_owned();
    Err(AcddError::new(ErrorCode::ExternalGitDrift, msg))
}

fn parse_numstat(numstat: &[u8]) -> impl Iterator<Item = (i64, i64, &[u8])> {
    numstat.split(|&b| b == 0).filter_map(|rec| {
        let mut p = rec.splitn(3, |&b| b == b'\t');
        let (a, d, path) = (p.next()?, p.next()?, p.next()?);
        let col = |b: &[u8]| match b {
            b"-" => Some(0),
            _ => std::str::from_utf8(b).ok()?.parse::<i64>().ok(),
        };
        Some((col(a)?, col(d)?, path))
    })
}

/// Compute scoped production net LOC (`added - deleted`, excluding test paths) between `baseline` and `current`.
pub(crate) fn compute_scoped_prod_net_loc(
    wt: &Path,
    baseline: &str,
    current: &TreeOid,
    scope: &[String],
    policy: &WorkspacePathPolicy,
) -> Result<i64, AcddError> {
    let raw = git_diff_z(wt, "--numstat", baseline, current.as_str())?;
    Ok(parse_numstat(&raw)
        .filter_map(|(add, del, path_b)| {
            let rel = normalize_rel_path(&String::from_utf8_lossy(path_b))?;
            let in_scope = scope.is_empty() || policy.is_scope_admitted(&rel, scope);
            (policy.is_candidate_included(&rel) && in_scope && !is_test_path(&rel))
                .then_some(add - del)
        })
        .sum())
}

/// Return `true` when `rel` follows a known repository test path convention.
pub(crate) fn is_test_path(rel: &str) -> bool {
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

/// Render raw Git path bytes unambiguously while preserving literal whitespace and valid UTF-8.
pub(super) fn display_git_path(raw: &[u8]) -> String {
    let mut out = String::with_capacity(raw.len());
    for chunk in raw.utf8_chunks() {
        out.push_str(&chunk.valid().replace('\\', "\\\\"));
        for &b in chunk.invalid() {
            out.push_str(&format!("\\x{b:02x}"));
        }
    }
    out
}

/// Compute Tier 1 [`ReviewSignals`] for a task-scoped `proof: review` claim, or `None` when inapplicable.
pub(crate) fn compute_review_signals(
    snapshot: &RunGraphSnapshot,
    node: &GateNodeRecord,
    gate: &GateDef,
    wt: &Path,
    cand_tree: &TreeOid,
    policy: &WorkspacePathPolicy,
) -> Option<ReviewSignals> {
    let is_zero = |t: &TreeOid| t.as_str().bytes().all(|b| b == b'0');
    if node.task_ref.is_none()
        || !matches!(gate.proof, ProofDef::Kind(ProofKind::Review))
        || is_zero(cand_tree)
        || ensure_git_repo(wt).is_err()
    {
        return None;
    }
    let root = find_shard_root(snapshot, node)?;
    let base = baseline_ref_for_node(root).or_else(|| baseline_ref_for_node(node))?;
    let nid = &node.node_id;
    let mut rej: Vec<_> = snapshot
        .claims
        .iter()
        .filter(|c| {
            c.node_id == *nid && c.outcome == ClaimOutcome::Rejected && !is_zero(&c.claim_tree)
        })
        .collect();
    rej.sort_by_key(|c| (&c.claimed_at, c.claim_revision));
    let mut trees: Vec<_> = rej.iter().map(|c| &c.claim_tree).collect();
    trees.push(cand_tree);
    trees.dedup();

    let (scope, cand) = (container_scope(snapshot, node), cand_tree.as_str());
    let (mut deltas, mut prev) = (Vec::with_capacity(trees.len()), base.as_str());
    for (idx, to) in trees.into_iter().enumerate() {
        let net_loc = compute_scoped_prod_net_loc(wt, prev, to, &scope, policy).ok()?;
        deltas.push(RoundLocDelta {
            round: idx as u32 + 1,
            net_loc,
        });
        prev = to.as_str();
    }
    let deltas_om = deltas.len().saturating_sub(MAX_SIGNAL_ITEMS);
    deltas.drain(..deltas_om);

    let ns = git_diff_z(wt, "--name-status", &base, cand).ok()?;
    let others: Vec<_> = contended_task_nodes(snapshot, None, &root.node_id, None, Reserved)
        .filter_map(|o| Some((o.task_ref.as_ref()?, container_scope(snapshot, o))))
        .collect();
    let (mut test_entries, mut foreign_set) = (Vec::new(), BTreeSet::new());
    let mut fields = ns.split(|&b| b == 0).filter(|s| !s.is_empty());
    while let (Some(st), Some(pb)) = (fields.next(), fields.next()) {
        if let Some(rel) = normalize_rel_path(&String::from_utf8_lossy(pb))
            .filter(|r| policy.is_candidate_included(r))
        {
            let disp = display_git_path(pb);
            if !st.starts_with(b"A") && is_test_path(&rel) {
                test_entries.push((pb, disp.clone()));
            }
            for (task_ref, sc) in &others {
                if policy.is_scope_admitted(&rel, sc) {
                    foreign_set.insert((disp.clone(), (*task_ref).clone()));
                }
            }
        }
    }
    let foreign_om = foreign_set.len().saturating_sub(MAX_SIGNAL_ITEMS);
    let foreign = foreign_set
        .into_iter()
        .take(MAX_SIGNAL_ITEMS)
        .map(|(path, task_ref)| ForeignScopeWrite { path, task_ref })
        .collect();

    let mut tests = Vec::new();
    if !test_entries.is_empty() {
        let numstat = git_diff_z(wt, "--numstat", &base, cand).ok()?;
        let clamp = |n: i64| n.clamp(0, u32::MAX as i64) as u32;
        let map: BTreeMap<_, _> = parse_numstat(&numstat)
            .map(|(a, d, p)| (p, (clamp(a), clamp(d))))
            .collect();
        for (raw, path) in test_entries {
            let (added, removed) = map.get(raw).copied().unwrap_or((0, 0));
            tests.push(ModifiedExistingTest {
                path,
                added,
                removed,
            });
        }
        tests.sort_by(|a, b| (&a.path, a.added, a.removed).cmp(&(&b.path, b.added, b.removed)));
    }
    let tests_om = tests.len().saturating_sub(MAX_SIGNAL_ITEMS);
    tests.truncate(MAX_SIGNAL_ITEMS);

    Some(ReviewSignals {
        round_deltas: deltas,
        round_deltas_omitted: deltas_om,
        modified_existing_tests: tests,
        modified_existing_tests_omitted: tests_om,
        foreign_scope_writes: foreign,
        foreign_scope_writes_omitted: foreign_om,
    })
}
