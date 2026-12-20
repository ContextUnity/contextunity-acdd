//! Reachable-stub and always-true-equality rules over persisted facts and the dead-tails reachability owner.

use super::integrity_rules::report;
use crate::ast::visitor::integrity_facts::{ParamReadFact, StubFact, StubKind};
use crate::db::lint::types::{LintScope, LintViolation};
use crate::db::traversal::dead_tails::{collect_dead_tails_with_root, DeadTailsReport};
use acdd_lint::BuiltinRuleId;
use anyhow::Result;
use rusqlite::Connection;
use std::collections::HashSet;
use std::path::Path;

struct FactRow {
    node_hash: i64,
    path: String,
    qualname: String,
    line: usize,
    stub: Option<StubFact>,
    param_read: Option<ParamReadFact>,
}

fn load_fact_rows(conn: &Connection) -> Result<Vec<FactRow>> {
    let mut stmt = conn.prepare(
        "SELECT n.node_hash, p.path, n.qualname, n.line,
                json_extract(n.details, '$.stub_kind'),
                json_extract(n.details, '$.param_reads')
         FROM nodes n
         JOIN path_dictionary p ON p.path_id = n.path_id
         WHERE json_extract(n.details, '$.stub_kind') IS NOT NULL
            OR json_extract(n.details, '$.param_reads') IS NOT NULL",
    )?;
    let mapped = stmt.query_map([], |row| {
        let stub_raw: Option<String> = row.get(4)?;
        let param_raw: Option<String> = row.get(5)?;
        Ok(FactRow {
            node_hash: row.get(0)?,
            path: row.get(1)?,
            qualname: row.get(2)?,
            line: crate::models::sql_usize(row.get::<_, i64>(3)?, 1),
            stub: stub_raw.and_then(|s| serde_json::from_str(&s).ok()),
            param_read: param_raw.and_then(|s| serde_json::from_str(&s).ok()),
        })
    })?;
    mapped.collect::<rusqlite::Result<_>>().map_err(Into::into)
}

fn format_witness(report_dt: &DeadTailsReport, target: i64) -> String {
    let mut parts: Vec<&str> = report_dt
        .witness_path(target)
        .unwrap_or_default()
        .into_iter()
        .filter_map(|h| report_dt.nodes.get(&h).map(|n| n.qualname.as_str()))
        .collect();
    parts.dedup();
    parts.join(" -> ")
}

fn check_reachable_stub(
    row: &FactRow,
    report_dt: &DeadTailsReport,
    seen: &mut HashSet<i64>,
    violations: &mut Vec<LintViolation>,
) {
    let Some(stub) = &row.stub else { return };
    let is_test = report_dt
        .nodes
        .get(&row.node_hash)
        .is_some_and(|n| n.is_test_ctx);
    if stub.feature_gated || is_test || !report_dt.entry_live.contains(&row.node_hash) {
        return;
    }
    if !seen.insert(row.node_hash) {
        return;
    }
    let witness = format_witness(report_dt, row.node_hash);
    let msg = format!(
        "reachable {} stub '{}' ({}) via entrypoint path: {witness}",
        stub.kind.as_str(),
        row.qualname,
        stub.detail
    );
    let id = (row.path.clone(), row.qualname.clone());
    report(
        violations,
        BuiltinRuleId::SyntaxReachableStub,
        (&id, row.line),
        msg,
    );
}

fn check_always_true_equality(
    row: &FactRow,
    seen: &mut HashSet<i64>,
    violations: &mut Vec<LintViolation>,
) {
    let Some(pr) = &row.param_read else { return };
    let const_body = row
        .stub
        .as_ref()
        .is_some_and(|s| s.kind == StubKind::ConstantBody);
    if (pr.read && !const_body) || !seen.insert(row.node_hash) {
        return;
    }
    let why = if const_body {
        "returns a constant literal".to_owned()
    } else {
        format!("never reads parameter '{}'", pr.param)
    };
    let msg = format!("equality method '{}' {why}", row.qualname);
    let id = (row.path.clone(), row.qualname.clone());
    report(
        violations,
        BuiltinRuleId::SyntaxAlwaysTrueEquality,
        (&id, row.line),
        msg,
    );
}

/// Reports reachable stubs (reusing the dead-tails BFS witness path) and always-true equality methods.
pub(in crate::db::lint) fn collect_stub_and_equality_violations(
    conn: &Connection,
    scope: &LintScope,
    workspace_root: Option<&Path>,
    enabled: &[BuiltinRuleId],
    violations: &mut Vec<LintViolation>,
) -> Result<()> {
    let want_stub = enabled.contains(&BuiltinRuleId::SyntaxReachableStub);
    let want_eq = enabled.contains(&BuiltinRuleId::SyntaxAlwaysTrueEquality);
    if !want_stub && !want_eq {
        return Ok(());
    }
    let rows = load_fact_rows(conn)?;
    let reach = if want_stub && rows.iter().any(|r| r.stub.is_some()) {
        Some(collect_dead_tails_with_root(conn, "", workspace_root)?)
    } else {
        None
    };
    let (mut seen_stubs, mut seen_eq) = (HashSet::new(), HashSet::new());
    for row in rows.iter().filter(|r| scope.in_scope(&r.path)) {
        if let Some(report_dt) = &reach {
            check_reachable_stub(row, report_dt, &mut seen_stubs, violations);
        }
        if want_eq {
            check_always_true_equality(row, &mut seen_eq, violations);
        }
    }
    Ok(())
}
