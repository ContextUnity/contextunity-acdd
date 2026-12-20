//! Shared constants and exclusions for design-depth lint evaluators.

use super::super::types::{IndexedNode, LintIndexData, LintViolation};
use acdd_lint::{ArchitectureConfig, BuiltinRuleId};

pub(in crate::db::lint) fn is_source_language(lang: &str) -> bool {
    crate::languages::by_id(lang).is_some_and(|profile| {
        !profile
            .flags()
            .has(crate::languages::profile::language_profile::ProfileFlags::CONFIG_DATA)
    })
}

pub(in crate::db::lint) fn is_node_excluded(index: &LintIndexData, node: &IndexedNode) -> bool {
    node.is_test
        || node.generated
        || index.is_test_location(&node.path, node.line)
        || index.scope.is_excluded_linked_workspace(&node.path)
}

/// Pushes a finding of built-in rule `rule_id` at its declared category and resolved severity and invariant,
/// returning it for rule-specific fields such as its column.
pub(in crate::db::lint) fn push_violation<'v>(
    violations: &'v mut Vec<LintViolation>,
    cfg: &ArchitectureConfig,
    rule_id: BuiltinRuleId,
    loc: (String, Option<usize>, Option<String>, Option<String>),
    message: String,
    suggestion: &str,
) -> &'v mut LintViolation {
    let (path, line, symbol, target) = loc;
    let rule = cfg.settings.rule(rule_id);
    let pushed = violations.len();
    violations.push(LintViolation {
        category: rule.decl.category,
        rule_id: LintViolation::static_rule_id(rule_id.as_str()),
        severity: rule.severity(),
        path,
        line,
        column: None,
        message,
        invariant: rule.invariant().map(str::to_owned),
        rule_source: None,
        symbol,
        target,
        suggestion: Some(suggestion.to_owned()),
        fix: Some(suggestion.to_owned()),
        escalated: false,
        duplicated_lines: None,
    });
    &mut violations[pushed]
}
