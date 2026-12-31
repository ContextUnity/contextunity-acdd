//! Swallowed-error rule over persisted error-handling facts, `return_type` facts, and ADR 0017 occurrences.

use super::integrity_rules::report;
use crate::ast::visitor::integrity_facts::{ErrorDiscardKind, ErrorHandlingFacts};
use crate::languages::{by_id, types::ErrorHandlingSpec};
use crate::lint_contract::BuiltinRuleId;
use crate::models::tags::EdgeKind;
use crate::semantic::types::primitives::TypeExpr;
use crate::spectrum::lint::types::{
    decode_json_col, CallSiteFacts, LintIndexData, LintViolation, NodeTypeFacts,
};
use anyhow::Result;
use rusqlite::Connection;
use std::collections::{HashMap, HashSet};

struct ErrorRow {
    node_hash: i64,
    path: String,
    qualname: String,
    language: String,
    facts: ErrorHandlingFacts,
}

struct CalleeInfo {
    name: String,
    return_type: Option<TypeExpr>,
}

fn load_error_rows(conn: &Connection) -> Result<Vec<ErrorRow>> {
    let mut stmt = conn.prepare(
        "SELECT n.node_hash, p.path, n.qualname, n.language,
                json_extract(n.details, '$.error_handling_facts')
         FROM nodes n
         JOIN path_dictionary p ON p.path_id = n.path_id
         WHERE json_extract(n.details, '$.error_handling_facts') IS NOT NULL",
    )?;
    let rows = stmt.query_map([], |row| {
        let raw_facts: String = row.get(4)?;
        Ok(ErrorRow {
            node_hash: row.get(0)?,
            path: row.get(1)?,
            qualname: row.get(2)?,
            language: row.get(3)?,
            facts: decode_json_col(4, &raw_facts)?,
        })
    })?;
    rows.collect::<rusqlite::Result<_>>().map_err(Into::into)
}

fn load_line_callees(
    conn: &Connection,
    src_hashes: &[i64],
    node_types: &HashMap<i64, NodeTypeFacts>,
) -> Result<HashMap<(i64, usize), Vec<CalleeInfo>>> {
    if src_hashes.is_empty() {
        return Ok(HashMap::new());
    }
    let placeholders = std::iter::repeat_n("?", src_hashes.len())
        .collect::<Vec<_>>()
        .join(",");
    let sql = format!(
        "SELECT o.src_hash, o.line, dst.node_hash, dst.name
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
        let dst_hash: i64 = row.get(2)?;
        let return_type = node_types
            .get(&dst_hash)
            .and_then(|t| t.return_type.as_ref().map(|ann| ann.expr.clone()));
        map.entry((src, line)).or_default().push(CalleeInfo {
            name: row.get(3)?,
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

struct DiscardContext<'a> {
    node_types: &'a HashMap<i64, NodeTypeFacts>,
    line_callees: &'a HashMap<(i64, usize), Vec<CalleeInfo>>,
}

fn check_discard(
    row: &ErrorRow,
    ctx: &DiscardContext<'_>,
    call_sites: Option<&CallSiteFacts>,
    discard: &crate::ast::visitor::integrity_facts::ErrorDiscardSite,
    spec: &ErrorHandlingSpec,
    seen: &mut HashSet<(i64, usize, Option<String>)>,
    violations: &mut Vec<LintViolation>,
) {
    let id = (row.path.clone(), row.qualname.clone());
    if discard.kind == ErrorDiscardKind::CatchAllArm && discard.callee.is_none() {
        let Some(name) = discard.scrutinee.as_deref() else {
            return;
        };
        let fallible = ctx
            .node_types
            .get(&row.node_hash)
            .and_then(|t| {
                t.param_types
                    .iter()
                    .find(|(param, _)| param == name)
                    .map(|(_, ann)| &ann.expr)
            })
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
    let Some(callees) = ctx.line_callees.get(&(row.node_hash, site_line)) else {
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
pub(crate) fn collect_error_handling_violations(
    conn: &Connection,
    index: &LintIndexData,
    violations: &mut Vec<LintViolation>,
) -> Result<()> {
    let scope = &index.scope;
    let rows = load_error_rows(conn)?;
    if rows.is_empty() {
        return Ok(());
    }
    let local = index.local_facts(conn)?;
    let (call_sites_by_node, node_types) = (&local.call_sites, &local.node_types);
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
    let line_callees = load_line_callees(conn, &src_hashes, node_types)?;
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
        let ctx = DiscardContext {
            node_types,
            line_callees: &line_callees,
        };
        let call_sites = call_sites_by_node.get(&row.node_hash);
        if !call_sites.is_some_and(|c| c.truncated) {
            for discard in &row.facts.discards {
                check_discard(row, &ctx, call_sites, discard, spec, &mut seen, violations);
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
        use crate::models::{stable_hash64, tags::NodeKind, Facts, Node};
        use crate::semantic::typed_facts::{encode_facts, TypedFacts};
        let conn = Connection::open_in_memory().unwrap();
        crate::store::schema::initialize_code_map_schema(&conn).unwrap();
        conn.execute_batch(
            "INSERT INTO files (path, status, digest, size, language, is_test, generated, path_hash, file_role) VALUES ('src/lib.rs', 'indexed', 'd', 0, 'rust', 0, 0, 1, 'production');
             INSERT INTO path_dictionary VALUES (1, 'src/lib.rs');
             INSERT INTO coverage_evidence VALUES (1, 'call');",
        )
        .unwrap();
        let make_node = |id: &str, details: serde_json::Value| Node {
            id: id.into(),
            kind: NodeKind::Function,
            name: id.into(),
            qualname: id.into(),
            path: "src/lib.rs".into(),
            line: 1,
            end_line: 10,
            is_test: false,
            language: crate::models::tags::LanguageId::Rust,
            generated: false,
            details,
            native_semantic: None,
        };
        let save_id = "save";
        let save_hash = stable_hash64(save_id);
        let save_det = serde_json::json!({"return_type": {"text": "errors::Result<()>", "expr": {"kind": "path", "segments": ["errors", "Result"]}}});
        conn.execute(
            "INSERT INTO nodes (node_hash, path_id, owner_path_id, id, kind, name, qualname, line, end_line, is_test, language, generated, details) VALUES (?1, 1, 1, 'save', 'function', 'save', 'save', 1, 10, 0, 'rust', 0, '{}')",
            [save_hash],
        )
        .unwrap();
        let mut local_nodes = vec![make_node(save_id, save_det)];
        let site = serde_json::json!({"callee": "save", "line": 5, "args": [], "keywords": []});
        let facts = |line: usize| serde_json::json!({"discards": [ErrorDiscardSite { kind: ErrorDiscardKind::LetUnderscore, callee: Some("save".into()), scrutinee: None, line, call_line: None }]});
        let callers = [
            (
                "unrec",
                serde_json::json!({"error_handling_facts": facts(5), "call_sites": [site], "call_sites_unrecorded": [5]}),
                vec![(5, save_hash)],
            ),
            (
                "trunc",
                serde_json::json!({"error_handling_facts": facts(5), "call_sites": [site], "call_sites_truncated": true}),
                vec![(5, save_hash)],
            ),
            (
                "ambig",
                serde_json::json!({"error_handling_facts": facts(5), "call_sites": [site, site]}),
                vec![(5, save_hash), (5, save_hash)],
            ),
            (
                "missing_site",
                serde_json::json!({"error_handling_facts": facts(5)}),
                vec![(5, save_hash)],
            ),
            (
                "exact",
                serde_json::json!({"error_handling_facts": facts(5), "call_sites": [site]}),
                vec![(5, save_hash)],
            ),
        ];
        for (q, det, occs) in callers {
            let h = stable_hash64(q);
            conn.execute(
                "INSERT INTO nodes (node_hash, path_id, owner_path_id, id, kind, name, qualname, line, end_line, is_test, language, generated, details) VALUES (?1, 1, 1, ?2, 'function', ?2, ?2, 1, 10, 0, 'rust', 0, ?3)",
                rusqlite::params![
                    h,
                    q,
                    serde_json::json!({"error_handling_facts": facts(5)}).to_string()
                ],
            )
            .unwrap();
            local_nodes.push(make_node(q, det));
            for (ord, (l, dst)) in occs.into_iter().enumerate() {
                conn.execute(
                    "INSERT INTO edge_occurrences (owner_id, ordinal, src_hash, dst_hash, kind, line, evidence_id, confidence_id) VALUES (1, ?1, ?2, ?3, 'calls', ?4, 1, 1)",
                    rusqlite::params![i64::try_from(ord).unwrap() + h.wrapping_mul(10), h, dst, l],
                )
                .unwrap();
            }
        }
        let blob = encode_facts(&TypedFacts {
            facts: Facts {
                nodes: local_nodes,
                ..Default::default()
            },
            ..Default::default()
        })
        .unwrap();
        conn.execute(
            "INSERT INTO local_facts VALUES ('src/lib.rs', 'd', 'rust', 0, 0, ?1)",
            [blob],
        )
        .unwrap();
        let mut violations = Vec::new();
        let scope =
            crate::spectrum::lint::types::LintScope::from_request(&conn, None, None).unwrap();
        let index = LintIndexData::load_base(&conn, scope).unwrap();
        collect_error_handling_violations(&conn, &index, &mut violations).unwrap();
        let reported: Vec<&str> = violations
            .iter()
            .filter_map(|v| v.symbol.as_deref())
            .collect();
        assert_eq!(reported, vec!["exact"]);
    }
}
