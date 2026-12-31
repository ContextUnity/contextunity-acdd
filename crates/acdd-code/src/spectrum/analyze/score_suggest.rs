//! Deterministic candidate `.acdd/lint/` rule and built-in `settings:` proposals derived from a [`Scorecard`].

use super::score::Scorecard;
use crate::lint_contract::{
    ArchRuleKind, ArchRuleSpec, ArchitectureConfig, BuiltinRuleId, CommonSettings, LintSeverity,
    OptionValue, RuleOverride, RuleSettings, ScoreAxisId,
};
use anyhow::Result;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

/// Minimum recurring occurrences before proposing a regression-locking rule or setting.
const MIN_RECURRING_COUNT: usize = 2;

/// Enforcing built-in `settings:` override draft targeting a canonical [`BuiltinRuleId`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SettingProposal {
    pub id: String,
    pub enabled: bool,
    pub severity: LintSeverity,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub options: BTreeMap<String, OptionValue>,
}

fn threshold_options_for_builtin(_builtin: BuiltinRuleId) -> BTreeMap<String, OptionValue> {
    // Lock rules at their calibrated built-in defaults rather than loosening `min_*` thresholds.
    BTreeMap::new()
}

/// Read-only draft lint proposal (either an enforcing `settings:` override or an enforceable `rules:` entry).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RuleSuggestion {
    pub id: String,
    pub kind: String,
    pub axis: ScoreAxisId,
    pub signal: String,
    pub count: usize,
    pub rationale: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub setting: Option<SettingProposal>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rule: Option<ArchRuleSpec>,
}

impl RuleSuggestion {
    /// Converts this draft proposal into the typed wire [`acdd_core::ports::code_client::RuleSuggestionView`] without JSON round-tripping.
    pub fn into_view(self) -> acdd_core::ports::code_client::RuleSuggestionView {
        use acdd_core::ports::code_client::score::{
            ProposalOptionValueView, RuleProposalView, RuleSuggestionView, SettingProposalView,
        };
        RuleSuggestionView {
            id: self.id,
            kind: self.kind,
            axis: self.axis,
            signal: self.signal,
            count: self.count as u64,
            rationale: self.rationale,
            setting: self.setting.map(|s| SettingProposalView {
                id: s.id,
                enabled: s.enabled,
                severity: s.severity.as_str().to_owned(),
                options: s
                    .options
                    .into_iter()
                    .filter_map(|(k, v)| match v {
                        OptionValue::Count(n) => {
                            Some((k, ProposalOptionValueView::Count(n as u64)))
                        }
                        OptionValue::Names(list) => Some((k, ProposalOptionValueView::List(list))),
                        OptionValue::Invalid => None,
                    })
                    .collect(),
            }),
            rule: self.rule.map(|r| RuleProposalView {
                id: r.id,
                enabled: r.common.enabled,
                severity: r.common.severity.map(|s| s.as_str().to_owned()),
                kind: r.kind.as_str().to_owned(),
                include_tests: r.include_tests,
                message: r.message,
                fix: r.fix,
            }),
        }
    }
}

fn build_enforceable_rule(
    id: &str,
    kind: ArchRuleKind,
    severity: LintSeverity,
    message: String,
    fix: String,
) -> ArchRuleSpec {
    ArchRuleSpec {
        id: id.to_owned(),
        common: CommonSettings {
            enabled: Some(true),
            severity: Some(severity),
            ..Default::default()
        },
        kind,
        from: None,
        to: None,
        owner_paths: Vec::new(),
        entrypoints: Vec::new(),
        zones: Vec::new(),
        depth: None,
        edge_kinds: Vec::new(),
        confidences: Vec::new(),
        in_loop: None,
        consistent_param_types: false,
        forbid_external_symbols: Vec::new(),
        include_tests: false,
        ast_pattern: None,
        message: Some(message),
        fix: Some(fix),
        examples: None,
    }
}

fn rule_id_suffix(signal: &str) -> String {
    signal
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() {
                c.to_ascii_uppercase()
            } else {
                '-'
            }
        })
        .collect::<String>()
        .trim_matches('-')
        .to_owned()
}

fn propose_for_signal(
    axis_id: ScoreAxisId,
    axis_label: &str,
    density: f64,
    signal: &str,
    count: usize,
    settings_map: &mut BTreeMap<BuiltinRuleId, RuleOverride>,
    draft_rules: &mut Vec<ArchRuleSpec>,
) -> Result<Option<RuleSuggestion>> {
    let severity = if count >= 5 {
        LintSeverity::Error
    } else {
        LintSeverity::Warn
    };
    let rationale =
        format!("{count} recurring '{signal}' finding(s) in '{axis_label}' (density {density:.2})");
    if let Ok(builtin) = signal.parse::<BuiltinRuleId>() {
        let id = builtin.as_str().to_owned();
        let options = threshold_options_for_builtin(builtin);
        let tightened_severity = LintSeverity::Error;
        settings_map.insert(
            builtin,
            RuleOverride {
                common: CommonSettings {
                    enabled: Some(true),
                    severity: Some(tightened_severity),
                    ..Default::default()
                },
                options: options.clone(),
                source: "score_suggest".to_owned(),
                ..Default::default()
            },
        );
        return Ok(Some(RuleSuggestion {
            id: id.clone(),
            kind: "settings".to_owned(),
            axis: axis_id,
            signal: signal.to_owned(),
            count,
            rationale,
            setting: Some(SettingProposal {
                id,
                enabled: true,
                severity: tightened_severity,
                options,
            }),
            rule: None,
        }));
    }
    let (kind, fix) = match signal {
        "cycles" | "arch.design_depth.tangle" => (
            ArchRuleKind::ForbidCycles,
            "Break dependency cycles along domain boundaries before landing remediation.",
        ),
        s if s.starts_with("docs.") => (
            ArchRuleKind::DocIntegrity,
            "Repair stale documentation citations and reconcile claims with live code.",
        ),
        _ => return Ok(None),
    };
    let id = format!("DEBLOAT-{}", rule_id_suffix(signal));
    let rule = build_enforceable_rule(&id, kind, severity, rationale.clone(), fix.to_owned());
    rule.validate(None)?;
    draft_rules.push(rule.clone());
    Ok(Some(RuleSuggestion {
        id,
        kind: "rule".to_owned(),
        axis: axis_id,
        signal: signal.to_owned(),
        count,
        rationale,
        setting: None,
        rule: Some(rule),
    }))
}

/// Synthesizes deterministic, `acdd validate`-clean, enforcing lint proposals from `scorecard`.
///
/// Emits `settings:` overrides for canonical [`BuiltinRuleId`] signals and enforceable `rules:`
/// (`forbid_cycles`, `doc_integrity`) for recurring graph/doc signals (`count >= 2`). Never emits
/// non-enforcing `kind: builtin` repository rules and never writes to `.acdd/lint/`.
/// Validates every proposal via `ArchRuleSpec::validate`, `RuleSettings::validate`, and
/// `ArchitectureConfig::validate`.
pub fn suggest_rules(scorecard: &Scorecard) -> Result<Vec<RuleSuggestion>> {
    let mut suggestions = Vec::new();
    let mut seen_ids = BTreeSet::new();
    let mut draft_rules = Vec::new();
    let mut settings_map: BTreeMap<BuiltinRuleId, RuleOverride> = BTreeMap::new();

    for axis in &scorecard.axes {
        let mut ranked: Vec<(&String, usize)> = axis
            .signals
            .iter()
            .filter(|(_, &count)| count >= MIN_RECURRING_COUNT)
            .map(|(sig, &count)| (sig, count))
            .collect();
        ranked.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(b.0)));

        for (signal, count) in ranked {
            if let Some(item) = propose_for_signal(
                axis.id,
                &axis.label,
                axis.density,
                signal,
                count,
                &mut settings_map,
                &mut draft_rules,
            )? {
                if seen_ids.insert(item.id.clone()) {
                    suggestions.push(item);
                }
            }
        }
    }

    let settings = RuleSettings::from(settings_map);
    settings.validate()?;
    if !draft_rules.is_empty() || !settings.is_empty() {
        let cfg = ArchitectureConfig {
            rules: draft_rules,
            settings,
            ..Default::default()
        };
        cfg.validate()?;
    }
    Ok(suggestions)
}
