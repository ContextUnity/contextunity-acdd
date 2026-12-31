//! Content-bound test facts adapter delegating to `acdd-code` over [`SubprocessCodeProvider`].

use super::super::common::{code_provider_for, resolve_worktree_adapter};
use super::common::CodeDomainProvider;
use acdd_core::ports::code_client::{
    BudgetFactsRoundWire, BudgetFactsWireReq, CodeProviderClient, CodeRequest, CodeResponse,
    EffectiveAdapterWire,
};
use acdd_core::ports::{BudgetFactsReq, BudgetSpansProvider, BudgetTestFacts};

impl CodeDomainProvider {
    pub(super) fn budget_test_facts_batch(
        &self,
        worktree: &std::path::Path,
        rounds: Vec<BudgetFactsRoundWire>,
        scope: &[String],
        path_policy: &acdd_core::path_policy::WorkspacePathPolicy,
        alt_object_dir: Option<&std::path::Path>,
        effective_adapter: &acdd_core::config::Adapter,
    ) -> Vec<Option<BudgetTestFacts>> {
        if rounds.is_empty() {
            return Vec::new();
        }
        let client = code_provider_for(&self.root, worktree, self.code_db.as_deref());
        let wire_req = BudgetFactsWireReq {
            worktree: worktree.to_path_buf(),
            rounds,
            scope: scope.to_vec(),
            path_policy: path_policy.clone(),
            alt_object_dir: alt_object_dir.map(std::path::Path::to_path_buf),
            adapter: EffectiveAdapterWire::from_adapter(effective_adapter),
        };
        // allow-discard: optional budget test facts fallback when provider unavailable
        let Ok(resp) = client.call(&CodeRequest::BudgetFacts { req: wire_req }) else {
            return Vec::new();
        };
        match resp {
            CodeResponse::BudgetFacts { facts } => facts
                .into_iter()
                .map(|opt| {
                    opt.map(|f| BudgetTestFacts {
                        candidate_tree: f.candidate_tree,
                        baseline_spans: f.baseline_spans,
                        candidate_spans: f.candidate_spans,
                        test_files: f.test_files,
                    })
                })
                .collect(),
            _ => Vec::new(),
        }
    }
}

impl BudgetSpansProvider for CodeDomainProvider {
    fn budget_test_facts(&self, req: &BudgetFactsReq) -> Option<BudgetTestFacts> {
        // allow-discard: optional budget test facts fallback when worktree adapter is invalid
        let adapter = resolve_worktree_adapter(&self.root, &req.worktree, &self.config).ok()?;
        self.budget_test_facts_batch(
            &req.worktree,
            vec![BudgetFactsRoundWire {
                baseline: req.baseline.clone(),
                candidate_tree: req.candidate_tree.clone(),
            }],
            &req.scope,
            &req.path_policy,
            req.alt_object_dir.as_deref(),
            &adapter,
        )
        .into_iter()
        .next()
        .flatten()
    }
}
