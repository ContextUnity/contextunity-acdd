use crate::db::lint::types::{LintScope, LintViolation};
use crate::db::reader::selectors as reader;
use acdd_core::lint::{BuiltinRuleId, LintCategory, LintSeverity};
use anyhow::Result;
use rusqlite::Connection;
use std::collections::HashSet;
use std::path::Path;

mod graph;
mod reachability;
mod types;

use graph::load_dead_tails_graph;
use reachability::{collect_dangling_calls, collect_test_reachability, compute_prod_live};
pub(crate) use types::{DeadTailsNode, DeadTailsReport};

pub(crate) fn collect_dead_tails(conn: &Connection, scope: &str) -> Result<DeadTailsReport> {
    collect_dead_tails_with_root(conn, scope, None)
}

pub(crate) fn collect_dead_tails_with_root(
    conn: &Connection,
    scope: &str,
    workspace_root: Option<&Path>,
) -> Result<DeadTailsReport> {
    let (lower, upper) = reader::path_bounds(scope);
    let graph = load_dead_tails_graph(conn, workspace_root)?;
    let prod_live = compute_prod_live(&graph);
    let dead: HashSet<i64> = graph
        .candidates
        .iter()
        .copied()
        .filter(|nh| !prod_live.contains(nh))
        .collect();
    let test_callers = collect_test_reachability(&graph, &dead);

    let in_scope = |p: &str| -> bool {
        scope.is_empty() || p == scope || (p >= lower.as_str() && p < upper.as_str())
    };

    let mut phantom_nodes: Vec<(i64, i64)> = Vec::new();
    let mut dead_tail_nodes: Vec<(i64, i64)> = Vec::new();

    for &nh in &dead {
        let Some(node) = graph.nodes.get(&nh) else {
            continue;
        };
        if !in_scope(&node.path) {
            continue;
        }
        let lines = (node.end_line - node.line + 1).max(1);
        if test_callers.contains_key(&nh) {
            phantom_nodes.push((nh, lines));
        } else {
            dead_tail_nodes.push((nh, lines));
        }
    }

    let sort_nodes = |a: &(i64, i64), b: &(i64, i64)| {
        let na = &graph.nodes[&a.0];
        let nb = &graph.nodes[&b.0];
        b.1.cmp(&a.1)
            .then_with(|| na.path.cmp(&nb.path))
            .then_with(|| na.line.cmp(&nb.line))
            .then_with(|| na.id.cmp(&nb.id))
    };
    phantom_nodes.sort_by(sort_nodes);
    dead_tail_nodes.sort_by(sort_nodes);

    let dangling = collect_dangling_calls(conn, scope, &lower, &upper, &graph)?;

    Ok(DeadTailsReport {
        nodes: graph.nodes,
        fwd: graph.fwd,
        dead,
        test_callers,
        phantom_nodes,
        dead_tail_nodes,
        dangling,
    })
}

pub(in crate::db::lint) fn collect_dead_tails_violations(
    conn: &Connection,
    scope: &LintScope,
    workspace_root: Option<&std::path::Path>,
    include_unused_public_api: bool,
    deferred_public_seams: &[String],
    violations: &mut Vec<LintViolation>,
) -> Result<()> {
    let sql_scope = scope.exact_prefix().unwrap_or("");
    let report = collect_dead_tails_with_root(conn, sql_scope, workspace_root)?;

    for (rule_id, label, items) in [
        (
            BuiltinRuleId::DeadTailsPhantomTested,
            "phantom_tested production callable (reachable only from tests)",
            &report.phantom_nodes,
        ),
        (
            BuiltinRuleId::DeadTailsUnreachable,
            "dead_tail unreachable production callable",
            &report.dead_tail_nodes,
        ),
    ] {
        for (nh, lines) in items {
            let node = &report.nodes[nh];
            if !scope.in_scope(&node.path) {
                continue;
            }
            violations.push(LintViolation {
                category: LintCategory::DeadTails,
                rule_id: rule_id.to_string(),
                severity: LintSeverity::Warn,
                path: node.path.clone(),
                line: Some(node.line.max(1) as usize),
                column: None,
                message: format!("{label} '{}' ({lines} lines)", node.qualname),
                invariant: None,
                rule_source: None,
                symbol: Some(node.qualname.clone()),
                ..Default::default()
            });
        }
    }

    for d in report.dangling {
        if !scope.in_scope(&d.path) {
            continue;
        }
        violations.push(LintViolation {
            category: LintCategory::DeadTails,
            rule_id: BuiltinRuleId::DeadTailsDanglingCall.to_string(),
            severity: LintSeverity::Error,
            path: d.path,
            line: None,
            column: None,
            message: format!("unresolved internal reference '{}'", d.symbol),
            invariant: None,
            rule_source: None,
            symbol: Some(d.symbol),
            ..Default::default()
        });
    }

    if include_unused_public_api {
        super::unused_public_api::collect_unused_public_api_violations(
            conn,
            scope,
            workspace_root,
            &report.nodes,
            deferred_public_seams,
            violations,
        )?;
    }

    Ok(())
}
