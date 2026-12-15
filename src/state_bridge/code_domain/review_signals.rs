//! Declarative `code.review_signals` context lens (`round_deltas`, `modified_existing_tests`, `foreign_scope_writes`).

use super::common::CodeDomainProvider;
use acdd_core::contracts::ids::TreeOid;
use acdd_core::file_roles::classify_path;
use acdd_core::format::estimate_json_bytes;
use acdd_core::git::ensure_git_repo;
use acdd_core::path_policy::normalize_rel_path;
use acdd_core::ports::{BudgetFactsReq, DomainContextReq};
use acdd_state::usecases::submit::{compute_scoped_prod_net_loc, git_diff_z, parse_numstat};
use anyhow::Result;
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
    pub(super) fn provide_review_signals(&self, req: &DomainContextReq) -> Result<Value> {
        let is_zero = |t: &TreeOid| t.as_str().bytes().all(|b| b == b'0');
        let (Some(cand), Some(base)) = (
            req.candidate_tree.as_ref().filter(|t| !is_zero(t)),
            req.baseline_ref.as_deref(),
        ) else {
            return Ok(empty_env());
        };
        let (alt, policy) = (req.candidate_object_dir.as_deref(), &req.path_policy);
        let wt = if alt.is_some() && !req.worktree.exists() {
            &req.workspace_root
        } else {
            &req.worktree
        };
        if ensure_git_repo(wt).is_err() {
            return Ok(empty_env());
        }
        let mut trees: Vec<_> = req
            .rejected_claim_trees
            .iter()
            .filter(|t| !is_zero(t))
            .collect();
        trees.push(cand);
        trees.dedup();
        let classifier =
            acdd_index::pipeline::workspace_file_role_classifier(wt, &self.config).ok();
        let facts_for = |from: &str, to: &TreeOid| {
            let facts_req = BudgetFactsReq {
                worktree: wt.to_path_buf(),
                baseline: from.to_owned(),
                candidate_tree: to.clone(),
                scope: req.admitted_scope.clone(),
                path_policy: policy.clone(),
                alt_object_dir: alt.map(std::path::Path::to_path_buf),
            };
            classifier
                .as_ref()
                .and_then(|classifier| Self::budget_facts_with(classifier, &facts_req))
        };
        let candidate_facts = facts_for(base, cand);
        let (mut deltas, mut prev) = (Vec::with_capacity(trees.len()), base);
        for (idx, to) in trees.into_iter().enumerate() {
            let round_facts = (prev != base || to != cand).then(|| facts_for(prev, to));
            let facts = round_facts
                .as_ref()
                .map_or(candidate_facts.as_ref(), Option::as_ref);
            let Ok(loc) =
                compute_scoped_prod_net_loc(wt, prev, to, &req.admitted_scope, policy, facts, alt)
            else {
                return Ok(empty_env());
            };
            deltas.push(json!({ "round": idx + 1, "net_loc": loc }));
            prev = to.as_str();
        }
        let mut deltas_om = deltas.len().saturating_sub(MAX_SIGNAL_ITEMS);
        deltas.drain(..deltas_om);

        let Ok(ns) = git_diff_z(wt, "--name-status", base, cand.as_str(), alt) else {
            return Ok(empty_env());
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
            let is_test = classifier.as_ref().map_or_else(
                || classify_path(&rel),
                |classifier| classifier.classify(&rel),
            );
            let is_test = is_test.is_test();
            if !st.starts_with(b"A") && is_test {
                test_entries.push((pb, disp.clone()));
            }
            for other in &req.reserved_task_scopes {
                if policy.is_scope_admitted(&rel, &other.scope) {
                    foreign_set.insert((disp.clone(), other.task_ref.clone()));
                }
            }
        }
        let mut foreign_om = foreign_set.len().saturating_sub(MAX_SIGNAL_ITEMS);
        let mut foreign: Vec<_> = foreign_set
            .into_iter()
            .take(MAX_SIGNAL_ITEMS)
            .map(|(p, t)| json!({ "path": p, "task_ref": t }))
            .collect();

        let numstat = if test_entries.is_empty() {
            Vec::new()
        } else if let Ok(out) = git_diff_z(wt, "--numstat", base, cand.as_str(), alt) {
            out
        } else {
            return Ok(empty_env());
        };
        let clamp = |n: i64| u32::try_from(n.max(0)).unwrap_or(u32::MAX);
        let map: BTreeMap<_, _> = parse_numstat(&numstat)
            .map(|(a, d, p)| (p, (clamp(a), clamp(d))))
            .collect();
        test_entries.sort_by(|a, b| a.1.cmp(&b.1));
        let mut tests_om = test_entries.len().saturating_sub(MAX_SIGNAL_ITEMS);
        let mut tests: Vec<_> = test_entries
            .into_iter()
            .take(MAX_SIGNAL_ITEMS)
            .map(|(raw, p)| {
                let (a, r) = map.get(raw).copied().unwrap_or((0, 0));
                json!({ "path": p, "added": a, "removed": r })
            })
            .collect();

        loop {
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
            if estimate_json_bytes(&val) <= req.max_bytes {
                return Ok(val);
            }
            if tests.pop().is_some() {
                tests_om += 1;
            } else if foreign.pop().is_some() {
                foreign_om += 1;
            } else if deltas.len() > 1 {
                deltas.remove(0);
                deltas_om += 1;
            } else {
                return Ok(
                    json!({ "kind": "review_signals", "items": [], "total": 1, "truncated": true }),
                );
            }
        }
    }
}
