//! Declarative `code.review_signals` context lens (`round_deltas`, `modified_existing_tests`, `foreign_scope_writes`).

use super::super::common::resolve_worktree_adapter;
use super::common::CodeDomainProvider;
use acdd_core::contracts::ids::TreeOid;
use acdd_core::file_roles::{FileRoleClassifier, FileRoleConfig};
use acdd_core::format::json::estimate_json_bytes;
use acdd_core::git::ensure_git_repo;
use acdd_core::path_policy::normalize_rel_path;
use acdd_core::ports::code_client::BudgetFactsRoundWire;
use acdd_core::ports::DomainContextReq;
use acdd_state::usecases::submit::{compute_scoped_prod_net_loc, git_diff_z, parse_numstat};
use serde_json::{json, Map, Value};
use std::collections::{BTreeMap, BTreeSet};

const MAX_SIGNAL_ITEMS: usize = 8;

fn empty_env() -> Value {
    json!({ "kind": "review_signals", "items": [], "total": 0, "truncated": false })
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

impl CodeDomainProvider {
    pub(super) fn provide_review_signals(&self, req: &DomainContextReq) -> Value {
        let is_zero = |t: &TreeOid| t.as_str().bytes().all(|b| b == b'0');
        let (Some(cand), Some(base)) = (
            req.candidate_tree.as_ref().filter(|t| !is_zero(t)),
            req.baseline_ref.as_deref(),
        ) else {
            return empty_env();
        };
        let (alt, policy) = (req.candidate_object_dir.as_deref(), &req.path_policy);
        let wt = if alt.is_some() && !req.worktree.exists() {
            &req.workspace_root
        } else {
            &req.worktree
        };
        if ensure_git_repo(wt).is_err() {
            return empty_env();
        }
        let Ok(effective_adapter) = resolve_worktree_adapter(&self.root, wt, &self.config) else {
            return empty_env();
        };
        let role_classifier =
            FileRoleClassifier::new(FileRoleConfig::from_adapter(&effective_adapter));

        let mut trees: Vec<_> = req
            .rejected_claim_trees
            .iter()
            .filter(|t| !is_zero(t))
            .collect();
        trees.push(cand);
        trees.dedup();

        // Batch `(base, cand)` plus every distinct `(prev, to)` round in ONE `BudgetFacts` RPC.
        let mut round_pairs: Vec<(String, TreeOid)> = Vec::with_capacity(trees.len() + 1);
        let mut pair_index: BTreeMap<(String, String), usize> = BTreeMap::new();
        let mut enqueue = |from: &str, to: &TreeOid| -> usize {
            let key = (from.to_owned(), to.as_str().to_owned());
            if let Some(&idx) = pair_index.get(&key) {
                return idx;
            }
            let idx = round_pairs.len();
            round_pairs.push((from.to_owned(), to.clone()));
            pair_index.insert(key, idx);
            idx
        };
        let cand_idx = enqueue(base, cand);
        let mut prev = base;
        let round_indices: Vec<(String, &TreeOid, usize)> = trees
            .into_iter()
            .map(|to| {
                let idx = enqueue(prev, to);
                let from = prev.to_owned();
                prev = to.as_str();
                (from, to, idx)
            })
            .collect();
        let rounds = round_pairs
            .into_iter()
            .map(|(baseline, candidate_tree)| BudgetFactsRoundWire {
                baseline,
                candidate_tree,
            })
            .collect();
        let batch = self.budget_test_facts_batch(
            wt,
            rounds,
            &req.admitted_scope,
            policy,
            alt,
            &effective_adapter,
        );
        let candidate_facts = batch.get(cand_idx).and_then(Option::as_ref);

        let mut deltas = Vec::with_capacity(round_indices.len());
        for (idx, (from, to, batch_idx)) in round_indices.into_iter().enumerate() {
            let facts = batch.get(batch_idx).and_then(Option::as_ref);
            let Ok(loc) =
                compute_scoped_prod_net_loc(wt, &from, to, &req.admitted_scope, policy, facts, alt)
            else {
                return empty_env();
            };
            deltas.push(json!({ "round": idx + 1, "net_loc": loc }));
        }
        let deltas_om = deltas.len().saturating_sub(MAX_SIGNAL_ITEMS);
        deltas.drain(..deltas_om);

        let Ok(ns) = git_diff_z(wt, "--name-status", base, cand.as_str(), alt) else {
            return empty_env();
        };
        let (mut test_entries, mut foreign_set) = (Vec::new(), BTreeSet::new());
        let mut fields = ns.split(|&b| b == 0).filter(|s| !s.is_empty());
        while let (Some(st), Some(pb)) = (fields.next(), fields.next()) {
            let Some(rel) = normalize_rel_path(&String::from_utf8_lossy(pb))
                .filter(|r| policy.is_candidate_included(r))
            else {
                continue;
            };
            let disp = display_git_path(pb);
            let is_test = candidate_facts.is_some_and(|f| f.test_files.contains(&rel))
                || role_classifier.classify(&rel).is_test();
            if !st.starts_with(b"A") && is_test {
                test_entries.push((pb, disp.clone()));
            }
            for other in &req.reserved_task_scopes {
                if policy.is_scope_admitted(&rel, &other.scope) {
                    foreign_set.insert((disp.clone(), other.task_ref.clone()));
                }
            }
        }
        let foreign_om = foreign_set.len().saturating_sub(MAX_SIGNAL_ITEMS);
        let foreign: Vec<_> = foreign_set
            .into_iter()
            .take(MAX_SIGNAL_ITEMS)
            .map(|(p, t)| json!({ "path": p, "task_ref": t }))
            .collect();

        let numstat = if test_entries.is_empty() {
            Vec::new()
        } else if let Ok(out) = git_diff_z(wt, "--numstat", base, cand.as_str(), alt) {
            out
        } else {
            return empty_env();
        };
        let clamp = |n: i64| u32::try_from(n.max(0)).unwrap_or(u32::MAX);
        let map: BTreeMap<_, _> = parse_numstat(&numstat)
            .map(|(a, d, p)| (p, (clamp(a), clamp(d))))
            .collect();
        test_entries.sort_by(|a, b| a.1.cmp(&b.1));
        let tests_om = test_entries.len().saturating_sub(MAX_SIGNAL_ITEMS);
        let tests: Vec<_> = test_entries
            .into_iter()
            .take(MAX_SIGNAL_ITEMS)
            .map(|(raw, p)| {
                let (a, r) = map.get(raw).copied().unwrap_or((0, 0));
                json!({ "path": p, "added": a, "removed": r })
            })
            .collect();

        pack_review_signals_bounded(
            (deltas, deltas_om),
            (tests, tests_om),
            (foreign, foreign_om),
            req.max_bytes,
        )
    }
}

/// Remediation for writes inside another open task's reserved scope (extend-scope never admits them).
const FOREIGN_SCOPE_HINT: &str = "revert these writes or escalate the task boundary on acdd_blackboard (topic: blockers); extend-scope cannot admit another open task's scope";

fn pack_review_signals_bounded(
    (mut deltas, mut deltas_om): (Vec<Value>, usize),
    (mut tests, mut tests_om): (Vec<Value>, usize),
    (mut foreign, mut foreign_om): (Vec<Value>, usize),
    max_bytes: usize,
) -> Value {
    let foreign_writes = !foreign.is_empty() || foreign_om > 0;
    let mut val = loop {
        let mut map = Map::new();
        for (k, v, o) in [
            ("round_deltas", &deltas, deltas_om),
            ("modified_existing_tests", &tests, tests_om),
            ("foreign_scope_writes", &foreign, foreign_om),
        ] {
            if !v.is_empty() {
                map.insert(k.to_owned(), Value::Array(v.clone()));
            }
            if o > 0 {
                map.insert(format!("{k}_omitted"), json!(o));
            }
        }
        let val = Value::Object(map);
        if estimate_json_bytes(&val) <= max_bytes {
            break val;
        }
        if tests.pop().is_some() {
            tests_om += 1;
        } else if foreign.pop().is_some() {
            foreign_om += 1;
        } else if deltas.len() > 1 {
            deltas.remove(0);
            deltas_om += 1;
        } else {
            return json!({ "kind": "review_signals", "items": [], "total": 1, "truncated": true });
        }
    };
    // The advisory hint rides along only when it still fits, so it never evicts a signal.
    if foreign_writes {
        val["foreign_scope_writes_hint"] = json!(FOREIGN_SCOPE_HINT);
        if estimate_json_bytes(&val) > max_bytes {
            val.as_object_mut()
                .map(|m| m.remove("foreign_scope_writes_hint"));
        }
    }
    val
}
