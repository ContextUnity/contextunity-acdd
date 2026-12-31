use crate::lint_contract::{BuiltinRuleId, LintCategory, LintSeverity};
use crate::models::tags::NodeKind;
use crate::spectrum::lint::types::{AnalysisGapIndex, LintScope, LintViolation};
use crate::spectrum::traversal::dead_tails::DeadTailsNode;
use std::collections::{HashMap, HashSet};

pub(crate) struct ModuleExport {
    pub(crate) module_hash: i64,
    pub(crate) module_qualname: String,
    pub(crate) mod_path: String,
    pub(crate) name: String,
    pub(crate) target_expr: String,
    pub(crate) star: bool,
    pub(crate) line: usize,
    pub(crate) target_paths: HashSet<String>,
    pub(crate) target_hashes: HashSet<i64>,
}

fn push_violation(
    violations: &mut Vec<LintViolation>,
    path: String,
    line: usize,
    message: String,
    symbol: String,
    suggestion: &str,
) {
    violations.push(LintViolation {
        category: LintCategory::DeadTails,
        rule_id: LintViolation::static_rule_id(BuiltinRuleId::DeadTailsUnusedPublicApi.as_str()),
        severity: LintSeverity::Error,
        path,
        line: Some(line),
        column: None,
        message,
        invariant: None,
        rule_source: None,
        symbol: Some(symbol),
        target: None,
        suggestion: Some(suggestion.to_owned()),
        fix: None,
        escalated: false,
        ..Default::default()
    });
}

pub(crate) fn emit_export_violations(
    scope: &LintScope,
    gaps: &AnalysisGapIndex,
    exports: &[ModuleExport],
    live_exports: &[bool],
    violations: &mut Vec<LintViolation>,
) {
    for (idx, exp) in exports.iter().enumerate() {
        if live_exports[idx]
            || !scope.in_scope(&exp.mod_path)
            || gaps.is_poisoned(&exp.mod_path, exp.line, exp.line)
        {
            continue;
        }
        let msg = if exp.star {
            format!(
                "unused or test-only glob `pub use {}` in '{}'",
                exp.target_expr, exp.module_qualname
            )
        } else {
            format!(
                "unused or test-only `pub use` re-export '{}' in '{}'",
                exp.name, exp.module_qualname
            )
        };
        push_violation(
            violations,
            exp.mod_path.clone(),
            exp.line,
            msg,
            format!("{}.{}", exp.module_qualname, exp.name),
            "Remove unused `pub use` or narrow visibility to `pub(crate)` / `#[cfg(test)]`.",
        );
    }
}

pub(crate) fn emit_item_violations(
    scope: &LintScope,
    nodes: &HashMap<i64, DeadTailsNode>,
    enum_qualnames: &HashSet<&str>,
    live_nodes: &HashSet<i64>,
    should_track: impl Fn(&DeadTailsNode) -> bool,
    violations: &mut Vec<LintViolation>,
) {
    let mut live_qualnames: HashSet<&str> = live_nodes
        .iter()
        .filter_map(|h| nodes.get(h).map(|n| n.qualname.as_str()))
        .collect();
    for h in live_nodes {
        if let Some(node) = nodes
            .get(h)
            .filter(|n| n.kind == NodeKind::Constant.as_str())
        {
            if let Some((parent_qn, _)) = node.qualname.rsplit_once('.') {
                if enum_qualnames.contains(parent_qn) {
                    live_qualnames.insert(parent_qn);
                }
            }
        }
    }
    for node in nodes.values() {
        if !should_track(node)
            || live_nodes.contains(&node.hash)
            || live_qualnames.contains(node.qualname.as_str())
            || !scope.in_scope(&node.path)
        {
            continue;
        }
        push_violation(
            violations,
            node.path.clone(),
            crate::models::sql_usize(node.line, 1),
            format!(
                "public {} '{}' lacks non-test cross-module production callers",
                node.kind, node.qualname
            ),
            node.qualname.clone(),
            "Narrow to private/`pub(crate)`/`#[cfg(test)]` or delete unused compatibility item.",
        );
    }
}
