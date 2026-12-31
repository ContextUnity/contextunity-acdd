//! Pure read-only graph, PageRank, diff-impact, and Git co-change analyzers over `code-map.sqlite`.

mod boundary;
mod cochange;
pub use cochange::collect_untouched_cochange_siblings;
mod common;
mod entrypoints;
pub(crate) mod file_domains;
pub mod hotspots;
mod path;
pub mod score;
pub mod score_suggest;
mod worktree_diff;

use crate::{
    spectrum::traversal::change_impact::diff_impact_with_options, store::lattice::AnalyzeLattice,
};
pub use acdd_core::contracts::facts::AnalyzeMode;
use acdd_core::{path_policy::WorkspacePathPolicy, response::QueryOptions};
use anyhow::{Context, Result};
use std::path::Path;

/// Request parameters for [`analyze_with_mode`].
#[derive(Debug, Clone, Copy)]
pub struct AnalyzeRequest<'a> {
    pub mode: AnalyzeMode,
    pub target: &'a str,
    pub to: Option<&'a str>,
    pub include_cycles: Option<bool>,
    pub page: &'a QueryOptions,
    pub root: Option<&'a Path>,
    pub base: Option<&'a str>,
    pub policy: Option<&'a WorkspacePathPolicy>,
    /// Caller lint configuration for file-domain analysis; absent means no zone governance.
    pub lint: Option<&'a crate::lint_contract::ArchitectureConfig>,
}

/// Computes the typed [`score::Scorecard`] directly without serializing through `serde_json::Value`.
pub(crate) fn analyze_score_card(
    conn: &dyn AnalyzeLattice,
    req: &AnalyzeRequest<'_>,
    lint_cache: Option<&crate::spectrum::lint::LintReportCache>,
) -> Result<score::Scorecard> {
    let mut out = None;
    conn.with_budget_class(
        acdd_core::contracts::limits::QueryBudgetClass::WorkspaceScan,
        &mut |budget| {
            out = Some(score::analyze_score_card(conn, req, lint_cache, budget)?);
            Ok(())
        },
    )?;
    out.context("scorecard missing")
}

/// Dispatches any read-only code-map analysis mode over already-indexed facts.
pub fn analyze_with_mode(
    conn: &dyn AnalyzeLattice,
    req: &AnalyzeRequest<'_>,
) -> Result<acdd_core::ports::code_client::AnalyzeResultView> {
    analyze_with_mode_and_cache(conn, req, None)
}

/// Dispatches analysis with an explicit [`crate::spectrum::lint::LintReportCache`] for `Score` mode.
pub(crate) fn analyze_with_mode_and_cache(
    conn: &dyn AnalyzeLattice,
    req: &AnalyzeRequest<'_>,
    lint_cache: Option<&crate::spectrum::lint::LintReportCache>,
) -> Result<acdd_core::ports::code_client::AnalyzeResultView> {
    use acdd_core::ports::code_client::{AnalyzePayload, AnalyzeResultView};
    let mut out = None;
    let run = |budget: &crate::store::lattice::view::BudgetCheck<'_>| -> Result<()> {
        budget()?;
        let result = match req.mode {
            AnalyzeMode::Summary => {
                let v = conn.analyze_summary(req.target, req.include_cycles, req.page)?;
                AnalyzeResultView {
                    generation: v.generation.clone(),
                    payload: AnalyzePayload::Summary(v),
                }
            }
            AnalyzeMode::Hotspots => {
                let cfg = hotspots::PageRankConfig::default();
                let pr = hotspots::pagerank_centrality(conn, &cfg)?;
                let v = hotspots::analyze_hotspots(conn, req.target, &cfg, &pr, req.page, budget)?;
                AnalyzeResultView {
                    generation: v.generation.clone(),
                    payload: AnalyzePayload::Hotspots(v),
                }
            }
            AnalyzeMode::Boundary => {
                let v = boundary::analyze_boundary(conn, req.target, req.page, budget)?;
                AnalyzeResultView {
                    generation: v.generation.clone(),
                    payload: AnalyzePayload::Boundary(v),
                }
            }
            AnalyzeMode::Path => {
                let v = path::analyze_path(conn, req.target, req.to, req.page, budget)?;
                AnalyzeResultView {
                    generation: v.generation.clone(),
                    payload: AnalyzePayload::Path(v),
                }
            }
            AnalyzeMode::Entrypoints => {
                let v = entrypoints::analyze_entrypoints(conn, req.target, req.page, budget)?;
                AnalyzeResultView {
                    generation: v.generation.clone(),
                    payload: AnalyzePayload::Entrypoints(v),
                }
            }
            AnalyzeMode::DiffImpact => {
                let root = req
                    .root
                    .context("diff_impact mode requires a workspace root")?;
                let v = diff_impact_with_options(
                    conn, root, req.target, req.base, req.policy, req.page, budget,
                )?;
                AnalyzeResultView {
                    generation: v.generation.clone(),
                    payload: AnalyzePayload::DiffImpact(v),
                }
            }
            AnalyzeMode::Cochange => {
                let root = req
                    .root
                    .context("cochange mode requires a workspace root")?;
                let v = cochange::analyze_cochange(
                    conn, root, req.target, req.base, req.policy, req.page, budget,
                )?;
                AnalyzeResultView {
                    generation: v.generation.clone(),
                    payload: AnalyzePayload::Cochange(v),
                }
            }
            AnalyzeMode::FileDomains => {
                let v = file_domains::analyze_file_domains(
                    conn, req.target, req.page, budget, req.lint,
                )?;
                AnalyzeResultView {
                    generation: v.generation.clone(),
                    payload: AnalyzePayload::FileDomains(v),
                }
            }
            AnalyzeMode::Score => {
                let v = score::analyze_score(conn, req, lint_cache, budget)?;
                AnalyzeResultView {
                    generation: v.generation.clone(),
                    payload: AnalyzePayload::Score(v),
                }
            }
            AnalyzeMode::WorktreeDiff => {
                let root = req
                    .root
                    .context("worktree_diff mode requires a workspace root")?;
                let v =
                    worktree_diff::analyze_worktree_diff(conn, root, req.target, req.page, budget)?;
                AnalyzeResultView {
                    generation: String::new(),
                    payload: AnalyzePayload::WorktreeDiff(v),
                }
            }
        };
        budget()?;
        out = Some(result);
        Ok(())
    };
    let mut scoped = run;
    if req.mode == AnalyzeMode::Score {
        conn.with_budget_class(
            acdd_core::contracts::limits::QueryBudgetClass::WorkspaceScan,
            &mut scoped,
        )?;
    } else {
        conn.with_budget(
            acdd_core::contracts::limits::QueryBudgetClass::Interactive,
            &mut scoped,
        )?;
    }
    out.context("analysis result missing")
}
