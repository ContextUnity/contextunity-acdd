//! Shared constants and exclusions for design-depth lint evaluators.

use super::super::types::{IndexedNode, LintIndexData, LintViolation};
use acdd_core::lint::ArchitectureConfig;

pub(crate) const RULE_TANGLE: &str = "arch.design_depth.tangle";
pub(crate) const RULE_SHALLOW_MODULE: &str = "arch.design_depth.shallow_module";
pub(crate) const RULE_WIDE_DIRECTORY: &str = "arch.design_depth.wide_directory";
pub(crate) const RULE_FIELD_LEAK: &str = "arch.design_depth.field_leak";
pub(crate) const RULE_PASS_THROUGH: &str = "arch.design_depth.pass_through";
pub(crate) const RULE_TEST_ONLY_PARAM: &str = "arch.design_depth.test_only_param";

pub(super) fn is_source_language(lang: &str) -> bool {
    !matches!(
        lang,
        "markdown" | "toml" | "yaml" | "json" | "text" | "plaintext"
    )
}

pub(super) fn is_node_excluded(index: &LintIndexData, node: &IndexedNode) -> bool {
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
    rule_id: &str,
    loc: (String, Option<usize>, Option<String>, Option<String>),
    message: String,
    suggestion: &str,
) -> &'v mut LintViolation {
    let (path, line, symbol, target) = loc;
    let rule = cfg.settings.rule(rule_id);
    let pushed = violations.len();
    violations.push(LintViolation {
        category: rule.decl.category,
        rule_id: rule_id.to_owned(),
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
    });
    &mut violations[pushed]
}
