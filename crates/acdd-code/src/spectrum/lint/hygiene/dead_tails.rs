use super::unused_public_api::SurfaceRules;
use crate::lint_contract::{BuiltinRuleId, LintCategory, LintSeverity};
use crate::spectrum::lint::types::{LintIndexData, LintViolation};
use crate::spectrum::traversal::dead_tails::collect_dead_tails_lists;
use crate::store::lattice::LintLattice;
use anyhow::Result;

pub(crate) fn collect_dead_tails_violations(
    conn: &dyn LintLattice,
    index: &LintIndexData,
    surface: Option<SurfaceRules>,
    deferred_public_seams: &[String],
    violations: &mut Vec<LintViolation>,
) -> Result<()> {
    let scope = &index.scope;
    let sql_scope = scope.exact_prefix().unwrap_or("");
    let liveness = index.liveness(conn)?;
    let gaps = index.analysis_gaps(conn)?;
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
            let start = crate::models::sql_usize(node.line, 1);
            let end = crate::models::sql_usize(node.end_line, 1).max(start);
            if !scope.in_scope(&node.path) || gaps.is_poisoned(&node.path, start, end) {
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
        if !scope.in_scope(&d.path)
            || (!d.lines.is_empty() && d.lines.iter().all(|&l| gaps.is_poisoned(&d.path, l, l)))
        {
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
            index.dependency_registry(conn),
            liveness,
            gaps,
            (rules, deferred_public_seams),
            violations,
        )?;
    }

    Ok(())
}
