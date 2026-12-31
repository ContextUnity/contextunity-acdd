//! Lossless wire DTOs for `Scorecard` and `score_suggest` proposals (zero `lint_contract` coupling).

use crate::contracts::facts::ScoreAxisId;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// Axis score view matching `spectrum::analyze::score::model::AxisScore`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ScoreAxisView {
    pub id: ScoreAxisId,
    pub label: String,
    pub score: f64,
    pub weight: f64,
    pub coverage: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub coverage_note: Option<String>,
    pub raw_findings: u64,
    pub denominator_label: String,
    pub denominator: u64,
    pub density: f64,
    pub signals: BTreeMap<String, u64>,
}

/// Denominator statistics matching `spectrum::analyze::score::model::DenominatorStats`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ScoreDenominatorsView {
    pub prod_files: u64,
    pub prod_loc: u64,
    pub prod_symbols: u64,
    pub prod_public_symbols: u64,
    pub prod_callables: u64,
    pub test_callables: u64,
    pub doc_files: u64,
    pub allow_entries: u64,
    pub lint_rules_evaluated: u64,
    pub lint_rules_skipped: u64,
}

/// Hotspot item matching `spectrum::analyze::score::model::HotspotItem`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ScoreHotspotView {
    pub path: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub symbol: Option<String>,
    pub centrality: f64,
    pub finding_count: u64,
    pub weighted_impact: f64,
    pub axes: Vec<ScoreAxisId>,
    pub top_signals: Vec<String>,
}

/// Canonical `Scorecard` wire view matching `spectrum::analyze::score::Scorecard`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ScorecardView {
    pub mode: String,
    pub generation: String,
    pub overall_score: f64,
    pub ai_slop_index: f64,
    pub grade: String,
    pub coverage: String,
    pub partial_reasons: Vec<String>,
    pub denominators: ScoreDenominatorsView,
    pub axes: Vec<ScoreAxisView>,
    pub hotspots: Vec<ScoreHotspotView>,
}

/// Closed scalar option value for `SettingProposalView` (mirrors `lint_contract::OptionValue`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(untagged)]
pub enum ProposalOptionValueView {
    Bool(bool),
    Count(u64),
    Text(String),
    List(Vec<String>),
}

/// Draft built-in `settings:` override proposal matching `score_suggest::SettingProposal`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SettingProposalView {
    pub id: String,
    pub enabled: bool,
    pub severity: String,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub options: BTreeMap<String, ProposalOptionValueView>,
}

/// Draft enforceable `rules:` proposal matching `score_suggest::ArchRuleSpec`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RuleProposalView {
    pub id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub enabled: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub severity: Option<String>,
    pub kind: String,
    #[serde(default)]
    pub include_tests: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fix: Option<String>,
}

/// Draft rule/setting proposal matching `score_suggest::RuleSuggestion`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RuleSuggestionView {
    pub id: String,
    pub kind: String,
    pub axis: ScoreAxisId,
    pub signal: String,
    pub count: u64,
    pub rationale: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub setting: Option<SettingProposalView>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rule: Option<RuleProposalView>,
}

/// Typed response payload for `CodeRequest::Score`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ScoreResultView {
    pub scorecard: ScorecardView,
    pub suggestions: Vec<RuleSuggestionView>,
}
