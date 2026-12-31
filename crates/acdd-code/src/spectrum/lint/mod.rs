//! Unified language-agnostic architectural, graph hygiene, syntax, and documentation lint engine.
#![forbid(unsafe_code)]

pub mod allow;
pub(crate) mod arch;
pub(crate) mod ast_pattern;
pub(crate) mod catalog;
pub(crate) mod hygiene;

pub(crate) mod design_depth;
pub(crate) mod docs;

pub(crate) mod registry;
mod runner;
pub(crate) mod syntax;
pub(crate) mod types;

#[cfg(test)]
use crate::lint_contract::LintCategory;
use crate::store::lattice::LintLattice;
use anyhow::Result;

pub use crate::reader::edit_pulse::EditPulseRequest;
#[cfg(any(test, feature = "test-support"))]
pub use crate::reader::eval::{eval_rules, RuleEvalRequest};
pub use catalog::rules::{
    collect_unmatched_rule_selector_warnings, enforced_invariant_ids, rule_catalog,
};
pub(crate) use catalog::rules::{
    load_validated_architecture_and_rules, selector_matches_file, ValidatedArchitectureRules,
};
pub(crate) use design_depth::directory_entry_counts;
pub use docs::catalog::collect_doc_catalog_errors;
pub(crate) use docs::document_diagnostics_paged;
pub(crate) use hygiene::parallel_helpers as duplicates;
use runner::{build_lint_response, evaluate_lint_uncached, is_full_superset};
pub use runner::{LintReportCache, ReportReuse};
pub use syntax::syntax_paged;
pub(crate) use types::SkippedRule;
pub use types::{LintDiffContext, LintReport, LintRequest};

/// Evaluates the request once without the reader cache and returns one page (direct-connection callers and tests).
pub fn run_lint_with_diff(
    conn: &dyn LintLattice,
    request: &LintRequest<'_>,
    diff: Option<&LintDiffContext<'_>>,
) -> Result<acdd_core::ports::code_client::LintPageView> {
    evaluate_lint_uncached(conn, request, diff)?.page(request, diff)
}

/// Evaluates `request`, routing through `cache` when provided (so score and lint share one
/// in-memory + persisted superset owner), or evaluating directly otherwise.
pub(crate) fn evaluate_lint(
    conn: &dyn LintLattice,
    request: &LintRequest<'_>,
    diff: Option<&LintDiffContext<'_>>,
    cache: Option<&LintReportCache>,
) -> Result<LintReport> {
    if let Some(cache) = cache {
        let report = cache.report(conn, request, diff, ReportReuse::Persisted)?;
        return Ok(LintReport::clone(report.as_ref()));
    }
    evaluate_lint_uncached(conn, request, diff)
}

impl LintReport {
    /// One response page; the allow baseline is read live and never mutated.
    pub fn page(
        &self,
        request: &LintRequest<'_>,
        diff: Option<&LintDiffContext<'_>>,
    ) -> Result<acdd_core::ports::code_client::LintPageView> {
        Ok(build_lint_response(
            self,
            request,
            &self.partition(request, diff)?,
        ))
    }

    /// The report split by the suppression pipeline; stale allow entries are only reported on a full run.
    pub fn partition(
        &self,
        request: &LintRequest<'_>,
        diff: Option<&LintDiffContext<'_>>,
    ) -> Result<allow::Partitioned> {
        let (allow, path) = allow::load_for(request.workspace_root, diff)?;
        let full = is_full_superset(request, &self.categories, diff);
        let partial_ids: std::collections::HashSet<&str> = self
            .partial_rules
            .iter()
            .map(|r| r.rule_id.as_str())
            .collect();
        Ok(allow::partition(
            &self.violations,
            allow.as_ref(),
            full.then_some(path.as_str()),
            &partial_ids,
        ))
    }
}
