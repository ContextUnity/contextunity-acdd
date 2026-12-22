//! Shared constants and exclusions for design-depth lint evaluators.

use super::super::types::{IndexedEdge, IndexedNode, LintIndexData, LintViolation};
use acdd_lint::{ArchitectureConfig, BuiltinRuleId};
use anyhow::Result;
use rusqlite::Connection;
use std::collections::HashMap;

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
        ..Default::default()
    });
    &mut violations[pushed]
}

/// Persisted signature and control-flow facts of one callable.
pub(in crate::db::lint) struct CallableSigInfo {
    pub(in crate::db::lint) cognitive_complexity: usize,
    pub(in crate::db::lint) has_loop: bool,
    pub(super) params: Vec<String>,
    /// Identifiers the parameters bind, from the profile's AST binding owner; empty when it publishes none.
    pub(super) param_bindings: Vec<String>,
}

/// Callables whose shape repeats by convention rather than by copied design: anonymous closures, standalone CLI
/// `main` entrypoints, and short low-entropy guard loops (5–7 lines, cognitive complexity 1–3).
pub(in crate::db::lint) fn is_conventional_callable(
    node: &IndexedNode,
    info: Option<&CallableSigInfo>,
) -> bool {
    let span = node.end_line.saturating_sub(node.line) + 1;
    let guard_loop = |i: &CallableSigInfo| i.has_loop && (1..=3).contains(&i.cognitive_complexity);
    node.name.starts_with("anonymous@")
        || (node.name == "main" && node.kind == "function")
        || ((5..=7).contains(&span) && info.is_some_and(guard_loop))
}

/// Loads the graph facts once per run, then runs `collect` over edges passing the shared confidence gate.
pub(super) fn with_graph(
    conn: &Connection,
    index: &mut LintIndexData,
    collect: impl FnOnce(&LintIndexData, &HashMap<i64, IndexedNode>, &[IndexedEdge]),
) -> Result<()> {
    index.ensure_nodes(conn)?;
    index.ensure_edges(conn)?;
    let nodes = index.nodes.as_ref().expect("nodes initialized");
    let edges = index.edges.as_deref().expect("edges initialized");
    let confident: Vec<IndexedEdge> = edges.iter().filter(|e| e.is_confident()).cloned().collect();
    collect(index, nodes, &confident);
    Ok(())
}

pub(super) fn edge_nodes<'a>(
    index: &LintIndexData,
    nodes: &'a HashMap<i64, IndexedNode>,
    edge: &IndexedEdge,
) -> Option<(&'a IndexedNode, &'a IndexedNode)> {
    let (src, dst) = (nodes.get(&edge.src_hash)?, nodes.get(&edge.dst_hash)?);
    if is_node_excluded(index, src) || is_node_excluded(index, dst) {
        return None;
    }
    Some((src, dst))
}
