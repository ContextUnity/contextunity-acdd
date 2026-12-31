use crate::lint_contract::{BuiltinRuleId, LintCategory, LintSeverity};
use crate::spectrum::lint::types::{LintScope, LintViolation};
use crate::spectrum::traversal::cycles::collect_import_cycle_components;
use crate::store::lattice::LintLattice;
use anyhow::Result;
use std::collections::BTreeSet;

pub(crate) fn collect_cycle_violations(
    conn: &dyn crate::store::lattice::LintLattice,
    scope: &LintScope,
    violations: &mut Vec<LintViolation>,
) -> Result<()> {
    let components = collect_import_cycle_components(conn, scope.exact_prefix())?;
    if components.is_empty() {
        return Ok(());
    }
    let all_hashes: Vec<i64> = components
        .iter()
        .flat_map(|c| c.iter().copied())
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect();
    let info_by_hash = <dyn LintLattice>::node_locations(conn, &all_hashes)?;
    for comp in components {
        let mut nodes_in_scc: Vec<(String, String, usize)> = comp
            .iter()
            .filter_map(|h| {
                info_by_hash.get(h).map(|(id, path, line)| {
                    (id.clone(), path.clone(), crate::models::sql_usize(*line, 1))
                })
            })
            .collect();
        if nodes_in_scc.is_empty() {
            continue;
        }
        nodes_in_scc.sort_by(|a, b| {
            a.1.cmp(&b.1)
                .then_with(|| a.2.cmp(&b.2))
                .then_with(|| a.0.cmp(&b.0))
        });
        if !nodes_in_scc.iter().any(|(_, p, _)| scope.in_scope(p)) {
            continue;
        }
        let (rep_id, rep_path, rep_line) = &nodes_in_scc[0];
        violations.push(LintViolation {
            category: LintCategory::Cycles,
            rule_id: LintViolation::static_rule_id(BuiltinRuleId::CyclesScc.as_str()),
            severity: LintSeverity::Warn,
            path: rep_path.clone(),
            line: Some(*rep_line),
            column: None,
            message: format!(
                "dependency cycle of {} nodes (representative: {})",
                comp.len(),
                rep_id
            ),
            invariant: None,
            rule_source: None,
            symbol: Some(rep_id.clone()),
            target: None,
            suggestion: Some(
                "Use code_map_query with operation 'slice' to inspect cycle boundaries.".to_owned(),
            ),
            fix: None,
            escalated: false,
            ..Default::default()
        });
    }
    Ok(())
}
