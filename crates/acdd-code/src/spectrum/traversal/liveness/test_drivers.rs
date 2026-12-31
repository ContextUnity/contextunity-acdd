//! Test-driver and ORM-receiver reachability wiring for the unified liveness graph.

use super::super::framework_conventions::{
    collect_import_bindings, decode_local_facts, resolve_one_base, FileImportBindings,
    FrameworkConventions,
};
use super::types::{LivenessNode, RootReason, RootReasons};
use crate::languages::types::workspace_path;
use crate::models::tags::{CoverageStatus, EdgeKind, NodeKind};
use anyhow::Result;
use rusqlite::Connection;
use std::collections::{HashMap, HashSet, VecDeque};

fn split_last_sep(expr: &str) -> Option<(&str, &str)> {
    let dot = expr.rfind('.');
    let colon = expr.rfind("::");
    match (dot, colon) {
        (Some(d), Some(c)) if c > d => Some((&expr[..c], &expr[c + 2..])),
        (Some(d), _) => Some((&expr[..d], &expr[d + 1..])),
        (None, Some(c)) => Some((&expr[..c], &expr[c + 2..])),
        (None, None) => None,
    }
}

fn receiver_matches_owner(
    recv: &str,
    owner: &str,
    fb: Option<&FileImportBindings>,
    hints: &[String],
    bound_callee: Option<&str>,
) -> bool {
    let Some(fb) = fb else {
        return false;
    };
    let matches_resolved = |name: &str| {
        resolve_one_base(name, fb)
            .iter()
            .any(|q| q == owner || q.ends_with(&format!(".{owner}")))
    };
    let clean = recv.trim().trim_end_matches("()");
    if matches_resolved(clean) {
        return true;
    }
    if hints.iter().any(|h| matches_resolved(h)) {
        return true;
    }
    bound_callee.is_some_and(matches_resolved)
}

fn matches_unshadowed_driver(
    drivers: &[String],
    ws_toplevel_funcs: Option<&HashSet<&str>>,
    expr: &str,
    fb: Option<&FileImportBindings>,
    hints: &[String],
    bound_callee: Option<&str>,
) -> bool {
    if drivers.is_empty() {
        return false;
    }
    drivers.iter().any(|p| {
        if let Some((owner, member)) = split_last_sep(p) {
            if ws_toplevel_funcs.is_some_and(|s| s.contains(owner)) {
                return false;
            }
            let Some((recv, call_member)) = split_last_sep(expr) else {
                return false;
            };
            call_member == member && receiver_matches_owner(recv, owner, fb, hints, bound_callee)
        } else {
            if ws_toplevel_funcs.is_some_and(|s| s.contains(p.as_str())) {
                return false;
            }
            fb.is_some_and(|fb| {
                resolve_one_base(expr, fb)
                    .iter()
                    .any(|q| q == p || q.ends_with(&format!(".{p}")))
            })
        }
    })
}

type TestNodeBindings = HashMap<i64, HashMap<String, Vec<(i64, String)>>>;
type TestReceiverFacts = HashMap<
    String,
    (
        FileImportBindings,
        HashMap<(i64, String), Vec<String>>,
        TestNodeBindings,
    ),
>;
type TestCoverageCalls = (Vec<(String, i64, String)>, HashSet<String>);

struct TestDriverIndex<'a> {
    entrypoints_by_ws: HashMap<&'a str, Vec<i64>>,
    ws_toplevel_syms: HashMap<&'a str, HashSet<&'a str>>,
    classes_by_ws_qual: HashMap<(&'a str, String), Vec<i64>>,
    test_spans_by_path: HashMap<&'a str, Vec<(i64, i64, i64)>>,
    inherit_parents: HashMap<i64, Vec<i64>>,
}

fn collect_test_driver_index<'a>(
    nodes: &'a HashMap<i64, LivenessNode>,
    conventions: &FrameworkConventions,
    roots: &HashMap<i64, RootReasons>,
    inherit_edges: &[(i64, i64)],
) -> TestDriverIndex<'a> {
    let mut inherit_parents: HashMap<i64, Vec<i64>> = HashMap::new();
    for &(child, parent) in inherit_edges {
        inherit_parents.entry(child).or_default().push(parent);
    }
    let mut idx = TestDriverIndex {
        entrypoints_by_ws: HashMap::new(),
        ws_toplevel_syms: HashMap::new(),
        classes_by_ws_qual: HashMap::new(),
        test_spans_by_path: HashMap::new(),
        inherit_parents,
    };
    for (&h, n) in nodes {
        let ws = workspace_path(&n.path).0;
        let kind = NodeKind::parse(&n.kind);
        if matches!(
            kind,
            Some(NodeKind::Class | NodeKind::Struct | NodeKind::Enum)
        ) {
            let qual = n.qualname.replace("::", ".").replace('/', ".");
            idx.classes_by_ws_qual
                .entry((ws, qual))
                .or_default()
                .push(h);
        }
        if n.is_test_ctx {
            idx.test_spans_by_path
                .entry(n.path.as_str())
                .or_default()
                .push((h, n.line, n.end_line.max(n.line)));
            continue;
        }
        if conventions.test_drivers(ws).is_empty() {
            continue;
        }
        if !matches!(kind, Some(NodeKind::Method)) {
            idx.ws_toplevel_syms
                .entry(ws)
                .or_default()
                .insert(n.name.as_str());
        }
        if roots
            .get(&h)
            .is_some_and(|r| r.contains(RootReason::Entrypoint))
        {
            idx.entrypoints_by_ws.entry(ws).or_default().push(h);
        }
    }
    idx
}

fn load_test_coverage_calls(
    conn: &Connection,
    test_spans_by_path: &HashMap<&str, Vec<(i64, i64, i64)>>,
    conventions: &FrameworkConventions,
) -> Result<TestCoverageCalls> {
    let mut stmt = conn.prepare(&format!(
        "SELECT p.path, c.line, x.expression
         FROM resolution_coverage c
         JOIN path_dictionary p ON p.path_id = c.path_id
         JOIN coverage_expressions x ON x.expression_id = c.expression_id
         WHERE c.status IN ('{external}', '{unresolved}')",
        external = CoverageStatus::External.as_str(),
        unresolved = CoverageStatus::Unresolved.as_str(),
    ))?;
    let mut test_calls = Vec::new();
    let mut fact_paths = HashSet::new();
    let mut rows = stmt.query_map([], |row| {
        Ok((
            row.get::<_, String>(0)?,
            row.get::<_, i64>(1)?,
            row.get::<_, String>(2)?,
        ))
    })?;
    while let Some((path, line, expr)) = rows.next().transpose()? {
        if !test_spans_by_path.contains_key(path.as_str()) {
            continue;
        }
        let ws = workspace_path(&path).0;
        if !conventions.test_drivers(ws).is_empty() || expr.contains('.') || expr.contains("::") {
            fact_paths.insert(path.clone());
        }
        test_calls.push((path, line, expr));
    }
    Ok((test_calls, fact_paths))
}

fn collect_node_bindings(flows: &crate::semantic::typed_facts::FlowStore) -> TestNodeBindings {
    let mut node_bindings: TestNodeBindings = HashMap::new();
    for (owner_id, state) in flows.cache_entries() {
        let crate::semantic::typed_facts::FlowState::Valid { facts } = state else {
            continue;
        };
        if facts.bindings.is_empty() {
            continue;
        }
        let owner_hash = crate::models::stable_hash64(owner_id) as i64;
        let entry = node_bindings.entry(owner_hash).or_default();
        for b in &facts.bindings {
            let callee = match &b.value {
                crate::semantic::types::model::ValueExpr::Construct { callee }
                | crate::semantic::types::model::ValueExpr::Call { callee, .. } => {
                    (!callee.is_empty()).then_some(callee.as_str())
                }
                _ => None,
            };
            if let Some(callee) = callee {
                entry.entry(b.name.clone()).or_default().push((
                    i64::try_from(b.position.line).unwrap_or(i64::MAX),
                    callee.to_owned(),
                ));
            }
        }
    }
    node_bindings
}

fn load_test_receiver_facts(
    conn: &Connection,
    fact_paths: &HashSet<String>,
) -> Result<TestReceiverFacts> {
    if fact_paths.is_empty() {
        return Ok(HashMap::new());
    }
    let decoded = decode_local_facts(
        conn,
        "SELECT path, facts_blob FROM local_facts",
        |p| fact_paths.contains(p),
        |t| {
            let fb = collect_import_bindings(&t.facts.references);
            let mut hints: HashMap<(i64, String), Vec<String>> = HashMap::new();
            for r in t
                .facts
                .references
                .iter()
                .filter(|r| r.kind == EdgeKind::Calls.as_str())
            {
                let callee = r.receiver_hint.as_ref().and_then(|h| match h {
                    crate::models::ReceiverHint::ConstructorResult { callee, .. }
                    | crate::models::ReceiverHint::CallResult { callee, .. } => {
                        (!callee.is_empty()).then_some(callee.as_str())
                    }
                    _ => None,
                });
                if let Some(hint) = callee {
                    hints
                        .entry((
                            i64::try_from(r.line).unwrap_or(i64::MAX),
                            r.expression.clone(),
                        ))
                        .or_default()
                        .push(hint.to_owned());
                }
            }
            let node_bindings = collect_node_bindings(&t.flows);
            (fb, hints, node_bindings)
        },
    )?;
    Ok(decoded.into_iter().collect())
}

fn latest_bound_callee<'a>(
    node_bindings: Option<&'a TestNodeBindings>,
    th: i64,
    recv: &str,
    line: i64,
) -> Option<&'a str> {
    let clean = recv.trim().trim_end_matches("()");
    node_bindings?
        .get(&th)?
        .get(clean)?
        .iter()
        .filter(|(def_line, _)| *def_line <= line)
        .max_by_key(|(def_line, _)| *def_line)
        .map(|(_, callee)| callee.as_str())
}

fn collect_prod_orm_targets(
    cls_hash: i64,
    nodes: &HashMap<i64, LivenessNode>,
    inherit_parents: &HashMap<i64, Vec<i64>>,
) -> Vec<i64> {
    if nodes.get(&cls_hash).is_some_and(|n| !n.is_test_ctx) {
        return vec![cls_hash];
    }
    let mut targets = Vec::new();
    let mut seen = HashSet::from([cls_hash]);
    let mut queue = VecDeque::from([cls_hash]);
    while let Some(cur) = queue.pop_front() {
        for &parent in inherit_parents.get(&cur).into_iter().flatten() {
            if !seen.insert(parent) {
                continue;
            }
            if nodes.get(&parent).is_some_and(|n| !n.is_test_ctx) {
                targets.push(parent);
            } else {
                queue.push_back(parent);
            }
        }
    }
    targets
}

fn wire_orm_class_call(
    (ws, expr, line): (&str, &str, i64),
    spans: &[(i64, i64, i64)],
    fb: Option<&FileImportBindings>,
    nodes: &HashMap<i64, LivenessNode>,
    idx: &TestDriverIndex<'_>,
    conventions: &FrameworkConventions,
    out_edges: &mut Vec<(i64, i64)>,
) {
    let Some(fb) = fb else {
        return;
    };
    for resolved in resolve_one_base(expr, fb) {
        for (pos, _) in resolved.match_indices('.') {
            let (cls_qual, member) = (&resolved[..pos], &resolved[pos + 1..]);
            let Some(classes) = idx.classes_by_ws_qual.get(&(ws, cls_qual.to_owned())) else {
                continue;
            };
            for &cls_hash in classes
                .iter()
                .filter(|&&h| conventions.matches_class_member(ws, h, member))
            {
                let targets = collect_prod_orm_targets(cls_hash, nodes, &idx.inherit_parents);
                for target in targets {
                    for &(th, _, _) in spans.iter().filter(|&&(_, s, e)| line >= s && line <= e) {
                        out_edges.push((th, target));
                    }
                }
            }
        }
    }
}

pub(super) fn wire_test_driver_reach(
    conn: &Connection,
    nodes: &HashMap<i64, LivenessNode>,
    conventions: &FrameworkConventions,
    roots: &HashMap<i64, RootReasons>,
    inherit_edges: &[(i64, i64)],
) -> Result<Vec<(i64, i64)>> {
    let idx = collect_test_driver_index(nodes, conventions, roots, inherit_edges);
    if idx.test_spans_by_path.is_empty()
        || (idx.entrypoints_by_ws.is_empty() && idx.classes_by_ws_qual.is_empty())
    {
        return Ok(Vec::new());
    }
    let (test_calls, fact_paths) =
        load_test_coverage_calls(conn, &idx.test_spans_by_path, conventions)?;
    let test_facts = load_test_receiver_facts(conn, &fact_paths)?;
    let mut matched_tests = HashSet::new();
    let mut out_edges = Vec::new();
    for (path, line, expr) in test_calls {
        let Some(spans) = idx.test_spans_by_path.get(path.as_str()) else {
            continue;
        };
        let ws = workspace_path(&path).0;
        let (fb, hints, node_bindings) = test_facts
            .get(&path)
            .map(|(fb, h, nb)| {
                (
                    Some(fb),
                    h.get(&(line, expr.clone())).map_or(&[][..], Vec::as_slice),
                    Some(nb),
                )
            })
            .unwrap_or((None, &[], None));
        let recv = split_last_sep(&expr)
            .map(|(r, _)| r)
            .unwrap_or(expr.as_str());
        for &(th, _s, _e) in spans.iter().filter(|&&(_, s, e)| line >= s && line <= e) {
            let bound_callee = latest_bound_callee(node_bindings, th, recv, line);
            if matches_unshadowed_driver(
                conventions.test_drivers(ws),
                idx.ws_toplevel_syms.get(ws),
                &expr,
                fb,
                hints,
                bound_callee,
            ) {
                matched_tests.insert((ws.to_owned(), th));
            }
        }
        wire_orm_class_call(
            (ws, &expr, line),
            spans,
            fb,
            nodes,
            &idx,
            conventions,
            &mut out_edges,
        );
    }
    for (ws, th) in matched_tests {
        for &ep in idx.entrypoints_by_ws.get(ws.as_str()).into_iter().flatten() {
            out_edges.push((th, ep));
        }
    }
    Ok(out_edges)
}
