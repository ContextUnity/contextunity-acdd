//! Swallowed-error rule over persisted error-handling facts, `return_type` facts, and ADR 0017 occurrences.

use super::integrity_rules::report;
use crate::ast::visitor::integrity_facts::{ErrorDiscardKind, ErrorHandlingFacts};
use crate::db::lint::types::{
    decode_json_col, decode_json_opt, load_call_site_facts, CallSiteFacts, LintScope, LintViolation,
};
use crate::languages::{by_id, types::ErrorHandlingSpec};
use crate::models::tags::EdgeKind;
use crate::semantic::types::primitives::TypeExpr;
use acdd_lint::BuiltinRuleId;
use anyhow::Result;
use rusqlite::Connection;
use std::collections::{HashMap, HashSet};

#[derive(serde::Deserialize)]
struct ParamTypeEntry {
    #[serde(default)]
    expr: Option<TypeExpr>,
}

struct ErrorRow {
    node_hash: i64,
    path: String,
    qualname: String,
    language: String,
    param_types: HashMap<String, ParamTypeEntry>,
    facts: ErrorHandlingFacts,
}

struct CalleeInfo {
    name: String,
    return_type: Option<TypeExpr>,
}

fn load_error_rows(conn: &Connection) -> Result<Vec<ErrorRow>> {
    let mut stmt = conn.prepare(
        "SELECT n.node_hash, p.path, n.qualname, n.language,
                json_extract(n.details, '$.param_types'),
                json_extract(n.details, '$.error_handling_facts')
         FROM nodes n
         JOIN path_dictionary p ON p.path_id = n.path_id
         WHERE json_extract(n.details, '$.error_handling_facts') IS NOT NULL",
    )?;
    let rows = stmt.query_map([], |row| {
        let raw_facts: String = row.get(5)?;
        Ok(ErrorRow {
            node_hash: row.get(0)?,
            path: row.get(1)?,
            qualname: row.get(2)?,
            language: row.get(3)?,
            param_types: decode_json_opt(4, row.get(4)?)?,
            facts: decode_json_col(5, &raw_facts)?,
        })
    })?;
    rows.collect::<rusqlite::Result<_>>().map_err(Into::into)
}

fn load_line_callees(
    conn: &Connection,
    src_hashes: &[i64],
) -> Result<HashMap<(i64, usize), Vec<CalleeInfo>>> {
    if src_hashes.is_empty() {
        return Ok(HashMap::new());
    }
    let placeholders = std::iter::repeat_n("?", src_hashes.len())
        .collect::<Vec<_>>()
        .join(",");
    let sql = format!(
        "SELECT o.src_hash, o.line, dst.name,
                json_extract(dst.details, '$.return_type.expr')
         FROM edge_occurrences o
         JOIN nodes src ON src.node_hash = o.src_hash AND o.owner_id = src.path_id
         JOIN nodes dst ON dst.node_hash = o.dst_hash
         WHERE o.kind = '{}' AND o.src_hash IN ({placeholders})",
        EdgeKind::Calls.as_str(),
    );
    let mut stmt = conn.prepare(&sql)?;
    let mut map: HashMap<(i64, usize), Vec<CalleeInfo>> = HashMap::new();
    let mut rows = stmt.query(rusqlite::params_from_iter(src_hashes.iter()))?;
    while let Some(row) = rows.next()? {
        let src: i64 = row.get(0)?;
        let line = crate::models::sql_usize(row.get::<_, i64>(1)?, 1);
        let raw_expr: Option<String> = row.get(3)?;
        let return_type = raw_expr
            .map(|s| decode_json_col::<TypeExpr>(3, &s))
            .transpose()?;
        map.entry((src, line)).or_default().push(CalleeInfo {
            name: row.get(2)?,
            return_type,
        });
    }
    Ok(map)
}

fn is_fallible_return_type(expr: &TypeExpr, patterns: &[&str]) -> bool {
    let last = match expr {
        TypeExpr::Path { segments, .. } => segments.last().map(String::as_str),
        TypeExpr::Named { name } | TypeExpr::Applied { base: name, .. } => Some(name.as_str()),
        _ => None,
    };
    last.is_some_and(|name| patterns.contains(&name))
}

fn error_spec(language: &str) -> Option<&'static ErrorHandlingSpec> {
    by_id(language)
        .and_then(|p| p.syntax_grammar_spec())
        .and_then(|s| s.error_handling)
}

fn resolve_fallible_callee<'a>(
    callees: &'a [CalleeInfo],
    hint: &str,
    spec: &ErrorHandlingSpec,
) -> Option<&'a str> {
    let matched: Vec<&CalleeInfo> = callees.iter().filter(|c| c.name == hint).collect();
    if matched.len() != 1 {
        return None;
    }
    let callee = matched[0];
    let rt = callee.return_type.as_ref()?;
    if !is_fallible_return_type(rt, spec.fallible_return_patterns)
        || spec.cleanup_callees.contains(&callee.name.as_str())
    {
        return None;
    }
    Some(callee.name.as_str())
}

fn check_discard(
    row: &ErrorRow,
    call_sites: Option<&CallSiteFacts>,
    discard: &crate::ast::visitor::integrity_facts::ErrorDiscardSite,
    spec: &ErrorHandlingSpec,
    line_callees: &HashMap<(i64, usize), Vec<CalleeInfo>>,
    seen: &mut HashSet<(i64, usize, Option<String>)>,
    violations: &mut Vec<LintViolation>,
) {
    let id = (row.path.clone(), row.qualname.clone());
    if discard.kind == ErrorDiscardKind::CatchAllArm && discard.callee.is_none() {
        let Some(name) = discard.scrutinee.as_deref() else {
            return;
        };
        let fallible = row
            .param_types
            .get(name)
            .and_then(|p| p.expr.as_ref())
            .is_some_and(|e| is_fallible_return_type(e, spec.fallible_return_patterns));
        if fallible && seen.insert((row.node_hash, discard.line, None)) {
            report(
                violations,
                BuiltinRuleId::SyntaxSwallowedError,
                (&id, discard.line),
                format!(
                    "swallowed error via {} in '{}'",
                    discard.kind.label(),
                    row.qualname
                ),
            );
        }
        return;
    }
    let Some(hint) = discard.callee.as_deref() else {
        return;
    };
    if spec.fallible_return_patterns.is_empty() || spec.cleanup_callees.contains(&hint) {
        return;
    }
    let site_line = discard.call_line.unwrap_or(discard.line);
    if call_sites
        .and_then(|facts| facts.unique_site(site_line, hint))
        .is_none()
    {
        return;
    }
    let Some(callees) = line_callees.get(&(row.node_hash, site_line)) else {
        return;
    };
    let Some(callee) = resolve_fallible_callee(callees, hint, spec) else {
        return;
    };
    if seen.insert((row.node_hash, discard.line, Some(callee.to_owned()))) {
        report(
            violations,
            BuiltinRuleId::SyntaxSwallowedError,
            (&id, discard.line),
            format!(
                "swallowed fallible error from '{callee}' via {} in '{}'",
                discard.kind.label(),
                row.qualname
            ),
        );
    }
}

/// Reports swallowed errors (discarded fallible results and empty/log-only handlers).
pub(in crate::db::lint) fn collect_error_handling_violations(
    conn: &Connection,
    scope: &LintScope,
    violations: &mut Vec<LintViolation>,
) -> Result<()> {
    let rows = load_error_rows(conn)?;
    if rows.is_empty() {
        return Ok(());
    }
    let call_sites_by_node = load_call_site_facts(conn)?;
    let src_hashes: Vec<i64> = rows
        .iter()
        .filter(|r| {
            scope.in_scope(&r.path)
                && !r.facts.discards.is_empty()
                && !call_sites_by_node
                    .get(&r.node_hash)
                    .is_some_and(|c| c.truncated)
        })
        .map(|r| r.node_hash)
        .collect();
    let line_callees = load_line_callees(conn, &src_hashes)?;
    let mut seen: HashSet<(i64, usize, Option<String>)> = HashSet::new();
    for row in rows.iter().filter(|r| scope.in_scope(&r.path)) {
        let Some(spec) = error_spec(&row.language) else {
            continue;
        };
        let id = (row.path.clone(), row.qualname.clone());
        for handler in &row.facts.handlers {
            if seen.insert((row.node_hash, handler.line, None)) {
                report(
                    violations,
                    BuiltinRuleId::SyntaxSwallowedError,
                    (&id, handler.line),
                    format!(
                        "swallowed error via {} in '{}'",
                        handler.kind.label(),
                        row.qualname
                    ),
                );
            }
        }
        let call_sites = call_sites_by_node.get(&row.node_hash);
        if !call_sites.is_some_and(|c| c.truncated) {
            for discard in &row.facts.discards {
                check_discard(
                    row,
                    call_sites,
                    discard,
                    spec,
                    &line_callees,
                    &mut seen,
                    violations,
                );
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ast::visitor::integrity_facts::ErrorDiscardSite;

    #[test]
    fn fail_closed_on_unknown_and_ambiguous_sites() {
        let conn = Connection::open_in_memory().unwrap();
        conn.execute_batch(
            "CREATE TABLE metadata (key TEXT PRIMARY KEY, value TEXT);
             CREATE TABLE path_dictionary (path_id INTEGER PRIMARY KEY, path TEXT);
             CREATE TABLE nodes (node_hash INTEGER PRIMARY KEY, path_id INTEGER, name TEXT, qualname TEXT, language TEXT, details TEXT);
             CREATE TABLE edge_occurrences (src_hash INTEGER, dst_hash INTEGER, owner_id INTEGER, kind TEXT, line INTEGER);
             INSERT INTO path_dictionary VALUES (1, 'src/lib.rs');",
        ).unwrap();
        let save_det = serde_json::json!({"return_type": {"expr": {"kind": "path", "segments": ["errors", "Result"]}}});
        conn.execute(
            "INSERT INTO nodes VALUES (10, 1, 'save', 'save', 'rust', ?1)",
            [save_det.to_string()],
        )
        .unwrap();
        let site = serde_json::json!({"callee": "save", "line": 5, "args": [], "keywords": []});
        let facts = |line: usize| serde_json::json!({"discards": [ErrorDiscardSite { kind: ErrorDiscardKind::LetUnderscore, callee: Some("save".into()), scrutinee: None, line, call_line: None }]});
        let callers = [
            (
                1,
                "unrec",
                serde_json::json!({"error_handling_facts": facts(5), "call_sites": [site], "call_sites_unrecorded": [5]}),
                vec![(5, 10)],
            ),
            (
                2,
                "trunc",
                serde_json::json!({"error_handling_facts": facts(5), "call_sites": [site], "call_sites_truncated": true}),
                vec![(5, 10)],
            ),
            (
                3,
                "ambig",
                serde_json::json!({"error_handling_facts": facts(5), "call_sites": [site, site]}),
                vec![(5, 10), (5, 10)],
            ),
            (
                4,
                "missing_site",
                serde_json::json!({"error_handling_facts": facts(5)}),
                vec![(5, 10)],
            ),
            (
                5,
                "exact",
                serde_json::json!({"error_handling_facts": facts(5), "call_sites": [site]}),
                vec![(5, 10)],
            ),
        ];
        for (h, q, det, occs) in callers {
            conn.execute(
                "INSERT INTO nodes VALUES (?1, 1, ?2, ?2, 'rust', ?3)",
                rusqlite::params![h, q, det.to_string()],
            )
            .unwrap();
            for (l, dst) in occs {
                conn.execute(
                    "INSERT INTO edge_occurrences VALUES (?1, ?2, 1, 'calls', ?3)",
                    rusqlite::params![h, dst, l],
                )
                .unwrap();
            }
        }
        let mut violations = Vec::new();
        let scope = LintScope::from_request(&conn, None, None).unwrap();
        collect_error_handling_violations(&conn, &scope, &mut violations).unwrap();
        let reported: Vec<&str> = violations
            .iter()
            .filter_map(|v| v.symbol.as_deref())
            .collect();
        assert_eq!(reported, vec!["exact"]);
    }
}
