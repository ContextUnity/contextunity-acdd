use super::unused_public_api::SurfaceRules;
use crate::db::lint::types::{LintIndexData, LintViolation};
use crate::db::traversal::dead_tails::collect_dead_tails_lists;
use acdd_lint::{BuiltinRuleId, LintCategory, LintSeverity};
use anyhow::Result;
use rusqlite::Connection;

pub(in crate::db::lint) fn collect_dead_tails_violations(
    conn: &Connection,
    index: &LintIndexData,
    workspace_root: Option<&std::path::Path>,
    surface: Option<SurfaceRules>,
    deferred_public_seams: &[String],
    violations: &mut Vec<LintViolation>,
) -> Result<()> {
    let scope = &index.scope;
    let sql_scope = scope.exact_prefix().unwrap_or("");
    let liveness = index.liveness(conn, workspace_root)?;
    let report = collect_dead_tails_lists(conn, sql_scope, liveness)?;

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
            let node = &liveness.nodes()[nh];
            if !scope.in_scope(&node.path) {
                continue;
            }
            violations.push(LintViolation {
                category: LintCategory::DeadTails,
                rule_id: LintViolation::static_rule_id(rule_id.as_str()),
                severity: LintSeverity::Warn,
                path: node.path.clone(),
                line: Some(crate::models::sql_usize(node.line, 1)),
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
            rule_id: LintViolation::static_rule_id(BuiltinRuleId::DeadTailsDanglingCall.as_str()),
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

    if let Some(rules) = surface {
        super::unused_public_api::collect_public_surface_violations(
            conn,
            scope,
            workspace_root,
            liveness,
            (rules, deferred_public_seams),
            violations,
        )?;
    }

    Ok(())
}
