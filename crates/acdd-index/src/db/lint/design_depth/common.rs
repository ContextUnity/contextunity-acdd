//! Shared constants and exclusions for design-depth lint evaluators.

use super::super::types::{IndexedNode, LintIndexData, LintViolation};
use acdd_core::lint::{DesignDepthConfig, LintCategory};

pub(crate) const RULE_TANGLE: &str = "arch.design_depth.tangle";
pub(crate) const RULE_SHALLOW_MODULE: &str = "arch.design_depth.shallow_module";
pub(crate) const RULE_WIDE_DIRECTORY: &str = "arch.design_depth.wide_directory";
pub(crate) const RULE_FIELD_LEAK: &str = "arch.design_depth.field_leak";
pub(crate) const RULE_PASS_THROUGH: &str = "arch.design_depth.pass_through";
pub(crate) const RULE_TEST_ONLY_PARAM: &str = "arch.design_depth.test_only_param";
/// Default invariant for the design-depth catalog entries when `design_depth.invariant` is unset.
pub(crate) const DEFAULT_INVARIANT: &str = "INV-DESIGN-DEPTH-LINTS";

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

pub(super) fn push_violation(
    violations: &mut Vec<LintViolation>,
    cfg: &DesignDepthConfig,
    rule_id: &str,
    loc: (String, Option<usize>, Option<String>, Option<String>),
    message: String,
    suggestion: &str,
) {
    let (path, line, symbol, target) = loc;
    violations.push(LintViolation {
        category: LintCategory::Arch,
        rule_id: rule_id.to_owned(),
        severity: cfg.severity,
        path,
        line,
        message,
        invariant: cfg.invariant.clone(),
        rule_source: None,
        symbol,
        target,
        suggestion: Some(suggestion.to_owned()),
        fix: Some(suggestion.to_owned()),
    });
}
