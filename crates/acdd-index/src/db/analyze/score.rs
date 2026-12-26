//! Deterministic 7-axis Architecture Cleanliness / AI-Slop Index scoring over indexed facts.

mod axes;
mod collect;
pub mod delta;
pub mod model;

pub use delta::{compute_score_delta, ScoreDelta};
pub use model::Scorecard;

use super::common::resolve_indexed_scope;
use crate::{
    db::{
        paging::{self, QueryBudget},
        test_scope::{prod_max_end_by_path, FileRoles},
    },
    lint_config::LintConfig,
};
use acdd_core::response::QueryOptions;
use anyhow::Result;
use axes::{aggregate_overall, build_axis_scores};
use collect::{collect_signals, load_file_centrality, rank_hotspots, ScoreCollector, ScoreInputs};
use model::{round_to, DenominatorStats, ScoreGrade};
use rusqlite::Connection;
use serde_json::Value;
use std::path::Path;

pub(super) fn analyze_score(
    conn: &Connection,
    mode_name: &str,
    target: &str,
    page: &QueryOptions,
    root: Option<&Path>,
    lint: Option<&LintConfig>,
    budget: &QueryBudget<'_>,
) -> Result<Value> {
    Ok(serde_json::to_value(analyze_score_card(
        conn, mode_name, target, page, root, lint, budget,
    )?)?)
}

pub(super) fn analyze_score_card(
    conn: &Connection,
    mode_name: &str,
    target: &str,
    page: &QueryOptions,
    root: Option<&Path>,
    lint: Option<&LintConfig>,
    budget: &QueryBudget<'_>,
) -> Result<Scorecard> {
    let scope = resolve_indexed_scope(conn, target)?;
    let gen_page = if page.limit == 0 {
        QueryOptions {
            limit: 1,
            ..page.clone()
        }
    } else {
        page.clone()
    };
    let generation = paging::generation(conn, &gen_page)?;
    let roles = FileRoles::load(conn)?;
    let prod_ends = prod_max_end_by_path(conn, &[scope.as_str()])?;
    let mut denoms = DenominatorStats::default();
    denoms.load_files(conn, &scope, &roles, budget)?;
    denoms.load_nodes(conn, &scope, &roles, &prod_ends, budget)?;
    let mut partial_reasons = Vec::new();
    let centrality = load_file_centrality(conn, &scope, budget, &mut partial_reasons)?;
    let mut collector = ScoreCollector::default();
    let inputs = ScoreInputs {
        conn,
        scope: &scope,
        page: &gen_page,
        root,
        lint,
        roles: &roles,
        #[cfg(not(feature = "lint"))]
        prod_ends: &prod_ends,
        budget,
    };
    collect_signals(&inputs, &mut denoms, &mut collector, &mut partial_reasons)?;
    let axes = build_axis_scores(&denoms, &collector.buckets);
    let (overall_score, coverage) = aggregate_overall(&axes);
    let hotspots = rank_hotspots(collector.hotspots, &centrality, page.limit);
    partial_reasons.sort();
    partial_reasons.dedup();
    Ok(Scorecard {
        mode: mode_name.to_owned(),
        generation,
        overall_score,
        ai_slop_index: round_to(100.0 - overall_score, 100.0),
        grade: ScoreGrade::from_score(overall_score),
        coverage,
        partial_reasons,
        denominators: denoms,
        axes,
        hotspots,
    })
}
