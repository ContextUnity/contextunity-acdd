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
use acdd_core::{path_policy::WorkspacePathPolicy, response::QueryOptions};
use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{fmt, path::Path, str::FromStr};

/// Closed analysis mode enum dispatched by [`analyze_with_mode`].
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AnalyzeMode {
    #[default]
    Summary,
    Hotspots,
    Boundary,
    Path,
    Entrypoints,
    DiffImpact,
    Cochange,
    FileDomains,
    Score,
    WorktreeDiff,
}

impl AnalyzeMode {
    pub const ALL: &'static [Self] = &[
        Self::Summary,
        Self::Hotspots,
        Self::Boundary,
        Self::Path,
        Self::Entrypoints,
        Self::DiffImpact,
        Self::Cochange,
        Self::FileDomains,
        Self::Score,
        Self::WorktreeDiff,
    ];

    pub const fn as_str(&self) -> &'static str {
        match self {
            Self::Summary => "summary",
            Self::Hotspots => "hotspots",
            Self::Boundary => "boundary",
            Self::Path => "path",
            Self::Entrypoints => "entrypoints",
            Self::DiffImpact => "diff_impact",
            Self::Cochange => "cochange",
            Self::FileDomains => "file_domains",
            Self::Score => "score",
            Self::WorktreeDiff => "worktree_diff",
        }
    }
}

impl FromStr for AnalyzeMode {
    type Err = anyhow::Error;
    fn from_str(value: &str) -> Result<Self> {
        let lower = value.trim().to_ascii_lowercase();
        Self::ALL
            .iter()
            .copied()
            .find(|mode| mode.as_str() == lower)
            .ok_or_else(|| {
                let all: Vec<&str> = Self::ALL.iter().map(Self::as_str).collect();
                anyhow::anyhow!(
                    "unsupported analyze mode '{lower}'; expected one of: {}",
                    all.join(", ")
                )
            })
    }
}

impl fmt::Display for AnalyzeMode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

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
pub fn analyze_with_mode(conn: &dyn AnalyzeLattice, req: &AnalyzeRequest<'_>) -> Result<Value> {
    analyze_with_mode_and_cache(conn, req, None)
}

/// Dispatches analysis with an explicit [`crate::spectrum::lint::LintReportCache`] for `Score` mode.
pub(crate) fn analyze_with_mode_and_cache(
    conn: &dyn AnalyzeLattice,
    req: &AnalyzeRequest<'_>,
    lint_cache: Option<&crate::spectrum::lint::LintReportCache>,
) -> Result<Value> {
    let mut out = None;
    let run = |budget: &crate::store::lattice::view::BudgetCheck<'_>| -> Result<()> {
        budget()?;
        let result = match req.mode {
            AnalyzeMode::Summary => conn.analyze_summary(req.target, req.include_cycles, req.page),
            AnalyzeMode::Hotspots => {
                let cfg = hotspots::PageRankConfig::default();
                let pr = hotspots::pagerank_centrality(conn, &cfg)?;
                hotspots::analyze_hotspots(conn, req.target, &cfg, &pr, req.page, budget)
            }
            AnalyzeMode::Boundary => boundary::analyze_boundary(conn, req.target, req.page, budget),
            AnalyzeMode::Path => path::analyze_path(conn, req.target, req.to, req.page, budget),
            AnalyzeMode::Entrypoints => {
                entrypoints::analyze_entrypoints(conn, req.target, req.page, budget)
            }
            AnalyzeMode::DiffImpact => {
                let root = req
                    .root
                    .context("diff_impact mode requires a workspace root")?;
                diff_impact_with_options(
                    conn, root, req.target, req.base, req.policy, req.page, budget,
                )
            }
            AnalyzeMode::Cochange => {
                let root = req
                    .root
                    .context("cochange mode requires a workspace root")?;
                cochange::analyze_cochange(
                    conn, root, req.target, req.base, req.policy, req.page, budget,
                )
            }
            AnalyzeMode::FileDomains => {
                file_domains::analyze_file_domains(conn, req.target, req.page, budget, req.lint)
            }
            AnalyzeMode::Score => score::analyze_score(conn, req, lint_cache, budget),
            AnalyzeMode::WorktreeDiff => {
                let root = req
                    .root
                    .context("worktree_diff mode requires a workspace root")?;
                worktree_diff::analyze_worktree_diff(conn, root, req.target, req.page, budget)
            }
        }?;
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
