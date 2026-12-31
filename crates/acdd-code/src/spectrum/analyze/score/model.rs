//! Public scorecard data model shared by the axis, collection, and delta modules.

use acdd_core::contracts::facts::ScoreAxisId;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// Letter grade derived from the 0–100 overall cleanliness score.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "UPPERCASE")]
pub enum ScoreGrade {
    A,
    B,
    C,
    D,
    F,
}

impl ScoreGrade {
    pub const fn from_score(score: f64) -> Self {
        if score >= 90.0 {
            Self::A
        } else if score >= 80.0 {
            Self::B
        } else if score >= 70.0 {
            Self::C
        } else if score >= 60.0 {
            Self::D
        } else {
            Self::F
        }
    }
}

/// Explicit coverage status so unavailable lint-backed signals never fabricate clean scores.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AxisCoverage {
    Full,
    Partial,
    Unavailable,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AxisScore {
    pub id: ScoreAxisId,
    pub label: String,
    pub score: f64,
    pub weight: f64,
    pub coverage: AxisCoverage,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub coverage_note: Option<String>,
    pub raw_findings: usize,
    pub denominator_label: String,
    pub denominator: usize,
    pub density: f64,
    pub signals: BTreeMap<String, usize>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct DenominatorStats {
    pub prod_files: usize,
    pub prod_loc: usize,
    pub prod_symbols: usize,
    pub prod_public_symbols: usize,
    pub prod_callables: usize,
    pub test_callables: usize,
    pub doc_files: usize,
    pub allow_entries: usize,
    pub lint_rules_evaluated: usize,
    pub lint_rules_skipped: usize,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct HotspotItem {
    pub path: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub symbol: Option<String>,
    pub centrality: f64,
    pub finding_count: usize,
    pub weighted_impact: f64,
    pub axes: Vec<ScoreAxisId>,
    pub top_signals: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Scorecard {
    pub mode: String,
    pub generation: String,
    pub overall_score: f64,
    pub ai_slop_index: f64,
    pub grade: ScoreGrade,
    pub coverage: AxisCoverage,
    pub partial_reasons: Vec<String>,
    pub denominators: DenominatorStats,
    pub axes: Vec<AxisScore>,
    pub hotspots: Vec<HotspotItem>,
}

pub(super) fn round_to(v: f64, scale: f64) -> f64 {
    (v * scale).round() / scale
}
