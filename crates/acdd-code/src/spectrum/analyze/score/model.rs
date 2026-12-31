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
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::A => "A",
            Self::B => "B",
            Self::C => "C",
            Self::D => "D",
            Self::F => "F",
        }
    }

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

impl AxisCoverage {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Full => "full",
            Self::Partial => "partial",
            Self::Unavailable => "unavailable",
        }
    }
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

impl Scorecard {
    /// Converts this domain scorecard into the typed wire [`acdd_core::ports::code_client::ScorecardView`] without JSON round-tripping.
    pub fn into_view(self) -> acdd_core::ports::code_client::ScorecardView {
        use acdd_core::ports::code_client::score::{
            ScoreAxisView, ScoreDenominatorsView, ScoreHotspotView, ScorecardView,
        };
        ScorecardView {
            mode: self.mode,
            generation: self.generation,
            overall_score: self.overall_score,
            ai_slop_index: self.ai_slop_index,
            grade: self.grade.as_str().to_owned(),
            coverage: self.coverage.as_str().to_owned(),
            partial_reasons: self.partial_reasons,
            denominators: ScoreDenominatorsView {
                prod_files: self.denominators.prod_files as u64,
                prod_loc: self.denominators.prod_loc as u64,
                prod_symbols: self.denominators.prod_symbols as u64,
                prod_public_symbols: self.denominators.prod_public_symbols as u64,
                prod_callables: self.denominators.prod_callables as u64,
                test_callables: self.denominators.test_callables as u64,
                doc_files: self.denominators.doc_files as u64,
                allow_entries: self.denominators.allow_entries as u64,
                lint_rules_evaluated: self.denominators.lint_rules_evaluated as u64,
                lint_rules_skipped: self.denominators.lint_rules_skipped as u64,
            },
            axes: self
                .axes
                .into_iter()
                .map(|a| ScoreAxisView {
                    id: a.id,
                    label: a.label,
                    score: a.score,
                    weight: a.weight,
                    coverage: a.coverage.as_str().to_owned(),
                    coverage_note: a.coverage_note,
                    raw_findings: a.raw_findings as u64,
                    denominator_label: a.denominator_label,
                    denominator: a.denominator as u64,
                    density: a.density,
                    signals: a.signals.into_iter().map(|(k, v)| (k, v as u64)).collect(),
                })
                .collect(),
            hotspots: self
                .hotspots
                .into_iter()
                .map(|h| ScoreHotspotView {
                    path: h.path,
                    symbol: h.symbol,
                    centrality: h.centrality,
                    finding_count: h.finding_count as u64,
                    weighted_impact: h.weighted_impact,
                    axes: h.axes,
                    top_signals: h.top_signals,
                })
                .collect(),
        }
    }
}

pub(super) fn round_to(v: f64, scale: f64) -> f64 {
    (v * scale).round() / scale
}
