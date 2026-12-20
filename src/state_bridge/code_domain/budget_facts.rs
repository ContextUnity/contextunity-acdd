//! Content-bound test facts for the submit `max_net_loc` budget and `code.review_signals` round deltas.

use super::common::CodeDomainProvider;
use acdd_core::file_roles::FileRoleClassifier;
use acdd_core::path_policy::normalize_rel_path;
use acdd_core::ports::{BudgetFactsReq, BudgetSpansProvider, BudgetTestFacts};
use acdd_state::usecases::submit::{git_blobs_at_paths, git_diff_z};
use std::path::Path;

impl CodeDomainProvider {
    /// Test facts of the scoped files changed between `req.baseline` and `req.candidate_tree`, read from the exact
    /// Git blobs of both sides (never from a persisted code map) with `classifier` deciding test-role files.
    pub(super) fn budget_facts_with(
        classifier: &FileRoleClassifier,
        req: &BudgetFactsReq,
    ) -> Option<BudgetTestFacts> {
        let (wt, alt) = (req.worktree.as_path(), req.alt_object_dir.as_deref());
        let tree = req.candidate_tree.as_str();
        let names = git_diff_z(wt, "--name-only", &req.baseline, tree, alt).ok()?; // allow-discard: caller falls back when git diff unavailable
        let mut facts = BudgetTestFacts {
            candidate_tree: req.candidate_tree.clone(),
            baseline_spans: Default::default(),
            candidate_spans: Default::default(),
            test_files: Default::default(),
        };
        let mut sources = Vec::new();
        for raw in names.split(|&b| b == 0).filter(|name| !name.is_empty()) {
            let policy = &req.path_policy;
            let Some(rel) = normalize_rel_path(&String::from_utf8_lossy(raw)).filter(|rel| {
                policy.is_candidate_included(rel)
                    && (req.scope.is_empty() || policy.is_scope_admitted(rel, &req.scope))
            }) else {
                continue;
            };
            if classifier.classify(&rel).is_test() {
                facts.test_files.insert(rel);
            } else if let Some(lang) = acdd_index::languages::for_path(Path::new(&rel)) {
                sources.push((rel, lang.id()));
            }
        }
        // One `cat-file --batch` read of both sides of every source file, outside the repo lock.
        let specs: Vec<(&str, &str)> = sources
            .iter()
            .flat_map(|(rel, _)| [(req.baseline.as_str(), rel.as_str()), (tree, rel.as_str())])
            .collect();
        let mut blobs = git_blobs_at_paths(wt, &specs, alt).ok()?.into_iter(); // allow-discard: caller falls back when git blobs unavailable
        for (rel, lang) in &sources {
            for spans in [&mut facts.baseline_spans, &mut facts.candidate_spans] {
                let found = blobs
                    .next()
                    .and_then(|blob| blob.ok().flatten())
                    .and_then(|src| {
                        // allow-discard: unparseable file contributes no test spans
                        acdd_index::db::test_scope::source_test_spans(rel, lang, &src).ok()
                    })
                    .filter(|found| !found.is_empty());
                if let Some(found) = found {
                    spans.insert(rel.clone(), found);
                }
            }
        }
        Some(facts)
    }
}

impl BudgetSpansProvider for CodeDomainProvider {
    fn budget_test_facts(&self, req: &BudgetFactsReq) -> Option<BudgetTestFacts> {
        let classifier =
            acdd_index::pipeline::workspace_file_role_classifier(&req.worktree, &self.config) // allow-discard: fall back when role classifier unavailable
                .ok()?;
        Self::budget_facts_with(&classifier, req)
    }
}
