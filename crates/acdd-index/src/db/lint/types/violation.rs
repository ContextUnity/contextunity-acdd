//! Lint diagnostic records shared across rule lanes.

use acdd_lint::{
    AllowStatus, ArchitectureConfig, BuiltinRuleId, LintCategory, LintSeverity, RuleSource,
    ScoreAxisId,
};
use serde::{Deserialize, Serialize};

/// Structured diagnostic emitted by [`crate::db::lint::run_lint_with_diff`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LintViolation {
    pub category: LintCategory,
    pub rule_id: acdd_core::contracts::ids::RuleId,
    pub severity: LintSeverity,
    pub path: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub line: Option<usize>,
    /// 1-based column telling apart findings of one rule on the same line.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub column: Option<usize>,
    pub message: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub invariant: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rule_source: Option<RuleSource>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub symbol: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub target: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub suggestion: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fix: Option<String>,
    /// Rule-specific escalation of a built-in finding: keeps its severity when the rule's settings are applied.
    #[serde(skip)]
    pub escalated: bool,
    /// Canonical duplicated LOC from `DuplicateGroup.duplicated_lines` when emitted by the duplicates lane.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub duplicated_lines: Option<usize>,
    /// Qualname of the enclosing callable (loop owner) the finding was raised in.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub caller: Option<String>,
    /// Intermediate helper a one-hop finding reaches its target through.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub via: Option<String>,
    /// Score axis charged for the finding.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub axis: Option<ScoreAxisId>,
    /// How the allow baseline accepted the finding, when it did.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub allow_status: Option<AllowStatus>,
    /// A higher-ranked finding on the same `(path, symbol)` already reports this one.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub suppressed_by_dominance: bool,
}

impl LintViolation {
    /// Canonical typed conversion for static built-in rule identifier literals.
    ///
    /// Built-in IDs are statically declared in `acdd_lint::BuiltinRuleId` and always match `RuleId`.
    pub(in crate::db::lint) fn static_rule_id(
        id: &'static str,
    ) -> acdd_core::contracts::ids::RuleId {
        acdd_core::contracts::ids::RuleId::new(id).expect("static rule_id must be valid")
    }

    /// Records the suppression pipeline's classification: the rule's score axis and the enclosing callable (a finding that
    /// already names its `caller` keeps it).
    pub(in crate::db::lint) fn classify(&mut self, axis: ScoreAxisId, caller: Option<String>) {
        self.axis = Some(axis);
        self.caller = caller.or(self.caller.take());
    }

    /// Marks the finding as already reported by a higher-ranked finding on the same symbol.
    pub(in crate::db::lint) fn set_dominated(&mut self, dominated: bool) {
        self.suppressed_by_dominance = dominated;
    }

    /// The finding with its built-in rule's resolved severity (a rule-specific escalation keeps its own) and
    /// invariant; `None` when that rule is disabled. A finding of another rule is kept as it is.
    pub(in crate::db::lint) fn with_rule_settings(
        mut self,
        arch: &ArchitectureConfig,
    ) -> Option<Self> {
        let Ok(id) = self.rule_id.as_str().parse::<BuiltinRuleId>() else {
            return Some(self);
        };
        let rule = arch.settings.rule(id);
        if !self.escalated {
            self.severity = rule.severity();
        }
        if let Some(invariant) = rule.invariant() {
            self.invariant = Some(invariant.to_owned());
        }
        rule.enabled().then_some(self)
    }
}

/// Base for struct update: every optional field unset; the caller sets the category, rule, severity, path, message.
impl Default for LintViolation {
    fn default() -> Self {
        Self {
            category: LintCategory::Syntax,
            rule_id: Self::static_rule_id("unset"),
            severity: LintSeverity::Warn,
            path: String::new(),
            line: None,
            column: None,
            message: String::new(),
            invariant: None,
            rule_source: None,
            symbol: None,
            target: None,
            suggestion: None,
            fix: None,
            escalated: false,
            duplicated_lines: None,
            caller: None,
            via: None,
            axis: None,
            allow_status: None,
            suppressed_by_dominance: false,
        }
    }
}
