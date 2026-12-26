use super::super::callable_roles::{CallableRole, CallableRoles, RoleGraph, RoleNode};
use super::super::framework_conventions::{
    collect_import_bindings, decode_local_facts, resolve_one_base, AncestryNode,
    FileImportBindings, FrameworkConventions, WorkspaceConventions,
};
use super::nodes::{load_liveness_nodes, LoadedNodes};
use super::roots::{
    seed_external_base_overrides, seed_manifest_entrypoints, seed_planned_seams,
    seed_subclass_entrypoints,
};
use super::types::{
    EdgeStrength, Liveness, LivenessEdge, LivenessEdgeKind, LivenessNode, RootReason, RootReasons,
};
use crate::languages::dependency_registry::DependencyRegistry;
use crate::languages::types::{syntax_for_file, workspace_path};
use crate::models::{
    sql_usize,
    tags::{CoverageStatus, EdgeConfidence, EdgeKind, NodeKind, ReferenceKind},
};
use crate::typed_facts::TypedFacts;
use acdd_core::file_roles::is_test_line;
use anyhow::Result;
use rusqlite::Connection;
use std::collections::{HashMap, HashSet, VecDeque};

pub(super) fn is_dead_tail_callable_kind(kind: &str) -> bool {
    matches!(
        NodeKind::parse(kind),
        Some(NodeKind::Function | NodeKind::Method)
    )
}

pub(super) fn is_data_container_kind(kind: &str) -> bool {
    matches!(
        NodeKind::parse(kind),
        Some(
            NodeKind::Constant
                | NodeKind::Variable
                | NodeKind::Object
                | NodeKind::Field
                | NodeKind::Property
        )
    )
}

pub(super) fn follows_contains(kind: &str) -> bool {
    is_dead_tail_callable_kind(kind) || is_data_container_kind(kind)
}

fn is_registration_kind(kind: &str) -> bool {
    matches!(
        NodeKind::parse(kind),
        Some(
            NodeKind::MainRegistration
                | NodeKind::Route
                | NodeKind::ToolRegistration
                | NodeKind::CliCommandRegistration
                | NodeKind::EventHandlerRegistration
        )
    )
}

fn edge_strength(
    kind: EdgeKind,
    confidence_str: &str,
    occurrence_count: i64,
) -> Option<EdgeStrength> {
    if occurrence_count <= 0 {
        return None;
    }
    let confidence = EdgeConfidence::parse(confidence_str)?;
    if matches!(confidence, EdgeConfidence::Exact | EdgeConfidence::Inferred) {
        Some(if kind == EdgeKind::PossibleCalls {
            EdgeStrength::Possible
        } else {
            EdgeStrength::Proven
        })
    } else if kind == EdgeKind::PossibleCalls && confidence == EdgeConfidence::Possible {
        Some(EdgeStrength::Possible)
    } else {
        None
    }
}

#[derive(Default)]
struct LoadedLivenessEdges {
    edge_map: HashMap<i64, Vec<LivenessEdge>>,
    edge_seen: HashSet<(i64, i64, u8, bool)>,
    contains_children: HashMap<i64, Vec<i64>>,
    inherit_edges: Vec<(i64, i64)>,
    doc_edges: Vec<(i64, i64)>,
    implements_connected: HashSet<i64>,
    direct_overrides: HashSet<i64>,
    registration_targets: HashSet<i64>,
    framework_invoked: HashSet<i64>,
}

impl LoadedLivenessEdges {
    fn push_edge(&mut self, src: i64, dst: i64, kind: LivenessEdgeKind, strength: EdgeStrength) {
        let is_possible = strength == EdgeStrength::Possible;
        if self.edge_seen.insert((src, dst, kind.bit(), is_possible)) {
            self.edge_map.entry(src).or_default().push(LivenessEdge {
                dst,
                kind,
                strength,
            });
        }
    }
}

fn record_call_or_ref_edge(
    (src, dst, edge_kind, conf_str, occ): (i64, i64, EdgeKind, &str, i64),
    prod_src: Option<&LivenessNode>,
    edges: &mut LoadedLivenessEdges,
) {
    let Some(strength) = edge_strength(edge_kind, conf_str, occ) else {
        return;
    };
    if prod_src.is_some_and(|n| is_registration_kind(&n.kind)) {
        edges.registration_targets.insert(dst);
    }
    let lkind = if edge_kind == EdgeKind::References {
        LivenessEdgeKind::References
    } else {
        LivenessEdgeKind::Calls
    };
    edges.push_edge(src, dst, lkind, strength);
}

fn record_liveness_edge(
    nodes: &HashMap<i64, LivenessNode>,
    (src, kind_str, dst, conf_str, occ): (i64, &str, i64, &str, i64),
    edges: &mut LoadedLivenessEdges,
) {
    let src_node = nodes.get(&src);
    let prod_src = src_node.filter(|n| !n.is_test_ctx);
    let known_other_dst = src != dst && nodes.contains_key(&dst);
    let Some(edge_kind) = EdgeKind::parse(kind_str) else {
        return;
    };
    match edge_kind {
        EdgeKind::Decorates if known_other_dst && prod_src.is_some() => {
            edges.framework_invoked.extend([src, dst]);
        }
        EdgeKind::Contains => {
            if known_other_dst && src_node.is_some() {
                edges.contains_children.entry(src).or_default().push(dst);
            }
        }
        EdgeKind::Inherits | EdgeKind::Bases | EdgeKind::Extends => {
            edges.inherit_edges.push((src, dst));
        }
        EdgeKind::Overrides => {
            edges.direct_overrides.insert(src);
        }
        EdgeKind::ReferencesDoc | EdgeKind::Documents | EdgeKind::Governs => {
            edges.doc_edges.push((src, dst));
        }
        EdgeKind::Implements => {
            edges.inherit_edges.push((src, dst));
            edges.implements_connected.insert(src);
            edges.implements_connected.insert(dst);
            if known_other_dst && src_node.is_some() {
                edges.push_edge(src, dst, LivenessEdgeKind::Other, EdgeStrength::Proven);
            }
        }
        EdgeKind::Handles
            if known_other_dst && prod_src.is_some_and(|n| is_registration_kind(&n.kind)) =>
        {
            edges.registration_targets.insert(dst);
        }
        EdgeKind::Calls | EdgeKind::References | EdgeKind::PossibleCalls
            if known_other_dst && src_node.is_some() =>
        {
            record_call_or_ref_edge((src, dst, edge_kind, conf_str, occ), prod_src, edges);
        }
        _ => {}
    }
}

fn load_liveness_edges(
    conn: &Connection,
    nodes: &HashMap<i64, LivenessNode>,
) -> Result<LoadedLivenessEdges> {
    let mut edges = LoadedLivenessEdges::default();
    let mut stmt = conn.prepare(&format!(
        "SELECT e.src_hash, e.kind, e.dst_hash, c.evidence, e.occurrence_count
         FROM edges e
         JOIN coverage_evidence c ON c.evidence_id = e.confidence_id
         WHERE e.kind IN ('{calls}', '{refs}', '{possible}', '{impls}', '{inherits}', '{bases}', '{extends}', '{overrides}', '{contains}', '{handles}', '{ref_doc}', '{docs}', '{gov}', '{decorates}')",
        calls = EdgeKind::Calls.as_str(),
        refs = EdgeKind::References.as_str(),
        possible = EdgeKind::PossibleCalls.as_str(),
        impls = EdgeKind::Implements.as_str(),
        inherits = EdgeKind::Inherits.as_str(),
        bases = EdgeKind::Bases.as_str(),
        extends = EdgeKind::Extends.as_str(),
        overrides = EdgeKind::Overrides.as_str(),
        contains = EdgeKind::Contains.as_str(),
        handles = EdgeKind::Handles.as_str(),
        ref_doc = EdgeKind::ReferencesDoc.as_str(),
        docs = EdgeKind::Documents.as_str(),
        gov = EdgeKind::Governs.as_str(),
        decorates = EdgeKind::Decorates.as_str(),
    ))?;
    let rows = stmt.query_map([], |row| {
        Ok((
            row.get::<_, i64>(0)?,
            row.get::<_, String>(1)?,
            row.get::<_, i64>(2)?,
            row.get::<_, String>(3)?,
            row.get::<_, i64>(4)?,
        ))
    })?;
    for row in rows {
        let (src, kind_str, dst, conf_str, occ) = row?;
        record_liveness_edge(nodes, (src, &kind_str, dst, &conf_str, occ), &mut edges);
    }
    Ok(edges)
}

fn collect_callable_enclosed(
    nodes: &HashMap<i64, LivenessNode>,
    contains_children: &HashMap<i64, Vec<i64>>,
) -> HashSet<i64> {
    let mut enclosed = HashSet::new();
    let mut queue: VecDeque<i64> = nodes
        .values()
        .filter(|n| is_dead_tail_callable_kind(&n.kind))
        .flat_map(|n| {
            contains_children
                .get(&n.hash)
                .into_iter()
                .flatten()
                .copied()
        })
        .collect();
    while let Some(h) = queue.pop_front() {
        if enclosed.insert(h) {
            if let Some(children) = contains_children.get(&h) {
                queue.extend(children.iter().copied());
            }
        }
    }
    enclosed
}

fn seed_non_callable_root(
    node: &LivenessNode,
    edges: &LoadedLivenessEdges,
    enclosed_in_callable: &HashSet<i64>,
    roots: &mut HashMap<i64, RootReasons>,
) {
    let tracks_reads =
        crate::languages::by_id(&node.language).is_some_and(|p| p.tracks_data_container_reads());
    if !is_registration_kind(&node.kind)
        && !enclosed_in_callable.contains(&node.hash)
        && !tracks_reads
    {
        roots
            .entry(node.hash)
            .or_default()
            .insert(RootReason::DataOwner);
    }
    if edges.framework_invoked.contains(&node.hash) {
        roots
            .entry(node.hash)
            .or_default()
            .insert(RootReason::FrameworkInvoked);
    }
}

fn seed_callable_candidate_roots(
    node: &LivenessNode,
    edges: &LoadedLivenessEdges,
    callable_roles: &CallableRoles,
    candidates: &mut HashSet<i64>,
    roots: &mut HashMap<i64, RootReasons>,
) {
    if node.flags.is_overload || node.name.is_empty() || node.name == "<lambda>" {
        return;
    }
    candidates.insert(node.hash);
    let is_main =
        node.name == "main" && (node.path == "main.rs" || node.path.ends_with("/main.rs"));
    let reasons = roots.entry(node.hash).or_default();
    if node.flags.has_entrypoint
        || is_main
        || node.flags.has_tool
        || edges.registration_targets.contains(&node.hash)
    {
        reasons.insert(RootReason::Entrypoint);
    }
    let roles = callable_roles.get(node.hash);
    if roles.is_liveness_contract_member() {
        reasons.insert(RootReason::ContractMember);
    }
    if roles.contains(CallableRole::FrameworkInvoked) {
        reasons.insert(RootReason::FrameworkInvoked);
    }
    if reasons.is_empty() {
        roots.remove(&node.hash);
    }
}

fn collect_candidates_and_initial_roots(
    nodes: &HashMap<i64, LivenessNode>,
    edges: &LoadedLivenessEdges,
    callable_roles: &CallableRoles,
    enclosed_in_callable: &HashSet<i64>,
) -> (HashSet<i64>, HashMap<i64, RootReasons>) {
    let mut candidates = HashSet::new();
    let mut roots: HashMap<i64, RootReasons> = HashMap::new();
    for node in nodes.values().filter(|n| !n.is_test_ctx) {
        if node.generated {
            roots
                .entry(node.hash)
                .or_default()
                .insert(RootReason::GeneratedOwner);
        } else if is_dead_tail_callable_kind(&node.kind) {
            seed_callable_candidate_roots(node, edges, callable_roles, &mut candidates, &mut roots);
        } else {
            seed_non_callable_root(node, edges, enclosed_in_callable, &mut roots);
        }
    }
    (candidates, roots)
}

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
}

fn collect_test_driver_index<'a>(
    nodes: &'a HashMap<i64, LivenessNode>,
    conventions: &FrameworkConventions,
    roots: &HashMap<i64, RootReasons>,
) -> TestDriverIndex<'a> {
    let mut idx = TestDriverIndex {
        entrypoints_by_ws: HashMap::new(),
        ws_toplevel_syms: HashMap::new(),
        classes_by_ws_qual: HashMap::new(),
        test_spans_by_path: HashMap::new(),
    };
    for (&h, n) in nodes {
        if n.is_test_ctx {
            idx.test_spans_by_path
                .entry(n.path.as_str())
                .or_default()
                .push((h, n.line, n.end_line.max(n.line)));
            continue;
        }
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

fn collect_node_bindings(flows: &crate::typed_facts::FlowStore) -> TestNodeBindings {
    let mut node_bindings: TestNodeBindings = HashMap::new();
    for (owner_id, state) in flows.cache_entries() {
        let crate::typed_facts::FlowState::Valid { facts } = state else {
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

fn wire_orm_class_call(
    (ws, expr, line): (&str, &str, i64),
    spans: &[(i64, i64, i64)],
    fb: Option<&FileImportBindings>,
    classes_by_ws_qual: &HashMap<(&str, String), Vec<i64>>,
    conventions: &FrameworkConventions,
    edges: &mut LoadedLivenessEdges,
) {
    let Some(fb) = fb else {
        return;
    };
    for resolved in resolve_one_base(expr, fb) {
        for (pos, _) in resolved.match_indices('.') {
            let (cls_qual, member) = (&resolved[..pos], &resolved[pos + 1..]);
            let Some(classes) = classes_by_ws_qual.get(&(ws, cls_qual.to_owned())) else {
                continue;
            };
            for &cls_hash in classes
                .iter()
                .filter(|&&h| conventions.matches_class_member(ws, h, member))
            {
                for &(th, _, _) in spans.iter().filter(|&&(_, s, e)| line >= s && line <= e) {
                    edges.push_edge(th, cls_hash, LivenessEdgeKind::Calls, EdgeStrength::Proven);
                }
            }
        }
    }
}

fn wire_test_driver_reach(
    conn: &Connection,
    nodes: &HashMap<i64, LivenessNode>,
    conventions: &FrameworkConventions,
    roots: &HashMap<i64, RootReasons>,
    edges: &mut LoadedLivenessEdges,
) -> Result<()> {
    let idx = collect_test_driver_index(nodes, conventions, roots);
    if idx.test_spans_by_path.is_empty()
        || (idx.entrypoints_by_ws.is_empty() && idx.classes_by_ws_qual.is_empty())
    {
        return Ok(());
    }
    let (test_calls, fact_paths) =
        load_test_coverage_calls(conn, &idx.test_spans_by_path, conventions)?;
    let test_facts = load_test_receiver_facts(conn, &fact_paths)?;
    let mut matched_tests = HashSet::new();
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
            &idx.classes_by_ws_qual,
            conventions,
            edges,
        );
    }
    for (ws, th) in matched_tests {
        for &ep in idx.entrypoints_by_ws.get(ws.as_str()).into_iter().flatten() {
            edges.push_edge(th, ep, LivenessEdgeKind::Calls, EdgeStrength::Proven);
        }
    }
    Ok(())
}

impl Liveness {
    /// Loads the unified liveness graph from SQLite using the caller's resolved dependency registry.
    pub(crate) fn load(
        conn: &Connection,
        dep_registry: &DependencyRegistry,
        public_surface_roots: &[String],
    ) -> Result<Self> {
        let LoadedNodes {
            nodes,
            node_names,
            module_names,
        } = load_liveness_nodes(conn)?;
        let mut rules_by_ws: HashMap<&str, HashSet<String>> = HashMap::new();
        let mut ws_conventions: HashMap<String, WorkspaceConventions> = HashMap::new();
        for node in nodes.values() {
            let (ws, _) = workspace_path(&node.path);
            if !rules_by_ws.contains_key(ws) {
                let rules = dep_registry.dead_tails_manifest_rules(ws);
                rules_by_ws.insert(ws, rules.entrypoints);
                let owned =
                    |s: std::collections::HashSet<&str>| s.into_iter().map(str::to_owned).collect();
                ws_conventions.insert(
                    ws.to_owned(),
                    WorkspaceConventions {
                        modeled_bases: owned(rules.modeled),
                        override_rules: rules
                            .overrides
                            .into_iter()
                            .map(|(b, p)| (b.to_owned(), p.to_vec()))
                            .collect(),
                        member_rules: rules
                            .member_rules
                            .into_iter()
                            .map(|(b, m)| (b.to_owned(), m.to_vec()))
                            .collect(),
                        data_carrier_bases: owned(rules.data_carriers),
                        data_carrier_decorators: owned(rules.data_carrier_decorators),
                        per_file_name_bases: owned(rules.per_file_names),
                        exported_entrypoints: owned(rules.exported_entrypoints),
                        test_drivers: rules.test_drivers.into_iter().map(str::to_owned).collect(),
                    },
                );
            }
        }
        let mut edges = load_liveness_edges(conn, &nodes)?;
        let role_nodes: HashMap<i64, RoleNode<'_>> = nodes
            .iter()
            .map(|(&h, n)| {
                (
                    h,
                    RoleNode {
                        kind: &n.kind,
                        name: &n.name,
                        language: &n.language,
                        has_impl_trait: n.flags.has_impl_trait,
                        has_trait_default: n.flags.has_trait_default,
                    },
                )
            })
            .collect();
        let mut callable_roles = CallableRoles::build(
            &role_nodes,
            &RoleGraph {
                contains_children: &edges.contains_children,
                inherit_edges: &edges.inherit_edges,
                implements_connected: &edges.implements_connected,
                direct_overrides: &edges.direct_overrides,
                framework_invoked: &edges.framework_invoked,
            },
        );
        let enclosed_in_callable = collect_callable_enclosed(&nodes, &edges.contains_children);
        let (candidates, mut roots) = collect_candidates_and_initial_roots(
            &nodes,
            &edges,
            &callable_roles,
            &enclosed_in_callable,
        );

        seed_planned_seams(conn, &nodes, &edges.doc_edges, &candidates, &mut roots)?;
        seed_subclass_entrypoints(
            &nodes,
            &edges.contains_children,
            &edges.inherit_edges,
            &rules_by_ws,
            &candidates,
            &mut roots,
        );
        seed_manifest_entrypoints(&nodes, dep_registry, &candidates, &mut roots);
        let ancestry_nodes: HashMap<i64, AncestryNode<'_>> = nodes
            .iter()
            .map(|(&h, n)| {
                (
                    h,
                    AncestryNode {
                        path: &n.path,
                        name: &n.name,
                        line: n.line,
                        bases_raw: n.bases_raw.as_deref(),
                        is_type: matches!(
                            NodeKind::parse(&n.kind),
                            Some(NodeKind::Class | NodeKind::Struct | NodeKind::Enum)
                        ),
                        has_decorators: n.has_decorators,
                    },
                )
            })
            .collect();
        let conventions = std::sync::Arc::new(FrameworkConventions::build(
            conn,
            &ancestry_nodes,
            &edges.inherit_edges,
            ws_conventions,
        )?);
        for &c in &candidates {
            if let Some(n) = nodes.get(&c) {
                let ws = workspace_path(&n.path).0;
                if n.flags.is_public
                    && NodeKind::parse(&n.kind) != Some(NodeKind::Method)
                    && conventions.is_exported_entrypoint(ws, &n.name, &n.qualname)
                {
                    roots.entry(c).or_default().insert(RootReason::Entrypoint);
                }
                if !public_surface_roots.is_empty()
                    && n.flags.is_public
                    && acdd_core::ports::is_rel_under_dirs(&n.path, public_surface_roots)
                {
                    roots
                        .entry(c)
                        .or_default()
                        .insert(RootReason::PublicSurface);
                }
            }
        }
        seed_external_base_overrides(
            &nodes,
            &edges.contains_children,
            &conventions,
            &candidates,
            &mut callable_roles,
            &mut roots,
        );

        let enclosing = propagate_nested_contains(&nodes, &candidates, &mut edges);
        wire_indexed_callbacks_and_unresolved_receivers(
            conn,
            &nodes,
            &candidates,
            &mut edges,
            &mut roots,
        )?;
        wire_test_driver_reach(conn, &nodes, &conventions, &roots, &mut edges)?;

        Ok(Self {
            nodes,
            edges: edges.edge_map,
            candidates,
            roots,
            node_names,
            module_names,
            enclosing,
            callable_roles,
            conventions,
        })
    }
}

fn propagate_owner_contains(
    (outer, outer_is_callable): (i64, bool),
    children: &[i64],
    contains_children: &HashMap<i64, Vec<i64>>,
    nodes: &HashMap<i64, LivenessNode>,
    candidates: &HashSet<i64>,
    edges: &mut LoadedLivenessEdges,
    enclosing: &mut HashMap<i64, i64>,
) {
    let mut seen = HashSet::new();
    let mut queue: VecDeque<i64> = children.iter().copied().collect();
    while let Some(child_hash) = queue.pop_front() {
        if !seen.insert(child_hash) {
            continue;
        }
        if candidates.contains(&child_hash) {
            edges.push_edge(
                outer,
                child_hash,
                LivenessEdgeKind::Contains,
                EdgeStrength::Proven,
            );
            if outer_is_callable {
                enclosing.insert(child_hash, outer);
            }
            continue;
        }
        let Some(child) = nodes.get(&child_hash).filter(|c| !c.is_test_ctx) else {
            continue;
        };
        if !is_dead_tail_callable_kind(&child.kind) {
            edges.push_edge(
                outer,
                child_hash,
                LivenessEdgeKind::Contains,
                EdgeStrength::Proven,
            );
        }
        if let Some(nested) = contains_children.get(&child_hash) {
            queue.extend(nested.iter().copied());
        }
    }
}

fn propagate_nested_contains(
    nodes: &HashMap<i64, LivenessNode>,
    candidates: &HashSet<i64>,
    edges: &mut LoadedLivenessEdges,
) -> HashMap<i64, i64> {
    let mut enclosing = HashMap::new();
    let contains_children = std::mem::take(&mut edges.contains_children);
    let data_containers: Vec<i64> = nodes
        .values()
        .filter(|n| !n.is_test_ctx && is_data_container_kind(&n.kind))
        .map(|n| n.hash)
        .collect();
    for owner in candidates
        .iter()
        .map(|&h| (h, true))
        .chain(data_containers.into_iter().map(|h| (h, false)))
    {
        if let Some(children) = contains_children.get(&owner.0) {
            propagate_owner_contains(
                owner,
                children,
                &contains_children,
                nodes,
                candidates,
                edges,
                &mut enclosing,
            );
        }
    }
    enclosing
}

fn wire_indexed_callbacks_and_unresolved_receivers(
    conn: &Connection,
    nodes: &HashMap<i64, LivenessNode>,
    candidates: &HashSet<i64>,
    edges: &mut LoadedLivenessEdges,
    roots: &mut HashMap<i64, RootReasons>,
) -> Result<()> {
    let mut method_cands_by_name: HashMap<&str, Vec<&LivenessNode>> = HashMap::new();
    let mut path_test_spans: HashMap<&str, Vec<(usize, usize)>> = HashMap::new();
    let mut nodes_by_id: HashMap<&str, &LivenessNode> = HashMap::with_capacity(nodes.len());
    let mut paths_needing_facts: HashSet<&str> = HashSet::new();

    for node in nodes.values() {
        nodes_by_id.insert(node.id.as_str(), node);
        if node.is_test_ctx {
            path_test_spans
                .entry(node.path.as_str())
                .or_default()
                .push((sql_usize(node.line, 0), sql_usize(node.end_line, 0)));
            continue;
        }
        if candidates.contains(&node.hash) {
            if node.kind == NodeKind::Method.as_str() {
                method_cands_by_name
                    .entry(node.name.as_str())
                    .or_default()
                    .push(node);
            }
            if !roots.contains_key(&node.hash) {
                paths_needing_facts.insert(node.path.as_str());
            }
        }
    }

    if !paths_needing_facts.is_empty() {
        let decoded = decode_local_facts(
            conn,
            "SELECT path, facts_blob FROM local_facts WHERE is_test = 0 AND generated = 0",
            |path| paths_needing_facts.contains(path),
            |typed| typed,
        )?;
        for (_path, typed) in decoded {
            seed_entrypoint_base_nodes(&typed, &nodes_by_id, candidates, roots);
        }
    }
    seed_unresolved_receiver_methods(conn, &method_cands_by_name, &path_test_spans, roots)?;
    wire_dynamically_loaded_members(conn, &nodes_by_id, candidates, edges, roots)
}

/// Known dynamic source-loader callee spellings and their dotted suffixes.
/// A from-import records only a tail of the dotted callee.
pub(crate) fn dynamic_loader_spellings() -> Vec<&'static str> {
    crate::languages::profiles()
        .flat_map(|profile| profile.dynamic_loader_callees())
        .flat_map(|callee| {
            std::iter::successors(Some(*callee), |c| c.split_once('.').map(|(_, tail)| tail))
        })
        .collect()
}

/// Credits `module.name()` calls in a file that loads sources by path to the members of the files
/// it names, which no import binds. A test harness only makes them test-reachable.
fn wire_dynamically_loaded_members(
    conn: &Connection,
    nodes_by_id: &HashMap<&str, &LivenessNode>,
    candidates: &HashSet<i64>,
    edges: &mut LoadedLivenessEdges,
    roots: &mut HashMap<i64, RootReasons>,
) -> Result<()> {
    let loaders = dynamic_loader_spellings()
        .into_iter()
        .map(|callee| format!("'{callee}'"))
        .collect::<Vec<_>>()
        .join(", ");
    let files = decode_local_facts(
        conn,
        &format!(
            "SELECT path, facts_blob FROM local_facts WHERE path IN (
               SELECT p.path FROM resolution_coverage c
               JOIN path_dictionary p ON p.path_id = c.path_id
               JOIN coverage_expressions x ON x.expression_id = c.expression_id
               WHERE x.expression IN ({loaders}))"
        ),
        |_| true,
        |typed| typed.facts.references,
    )?;
    for (_, references) in files {
        let loaded: Vec<&str> = references
            .iter()
            .filter(|r| r.dynamic && r.kind == ReferenceKind::Reads.as_str())
            .map(|r| r.expression.as_str())
            .collect();
        let is_loaded = |path: &str| {
            loaded.iter().any(|file| {
                path.strip_suffix(file)
                    .is_some_and(|head| head.is_empty() || head.ends_with('/'))
            })
        };
        let members: Vec<&LivenessNode> = nodes_by_id
            .values()
            .copied()
            .filter(|node| candidates.contains(&node.hash) && is_loaded(&node.path))
            .collect();
        for r in references
            .iter()
            .filter(|r| r.kind == EdgeKind::Calls.as_str())
        {
            let Some((_, name)) = r.expression.rsplit_once('.') else {
                continue;
            };
            let caller = nodes_by_id
                .get(r.source.as_str())
                .filter(|c| c.is_test_ctx || candidates.contains(&c.hash));
            for target in members.iter().filter(|target| target.name == name) {
                match caller {
                    Some(caller) => {
                        edges.push_edge(
                            caller.hash,
                            target.hash,
                            LivenessEdgeKind::Calls,
                            EdgeStrength::Proven,
                        );
                    }
                    None => roots
                        .entry(target.hash)
                        .or_default()
                        .insert(RootReason::DynamicLoad),
                }
            }
        }
    }
    Ok(())
}

fn seed_entrypoint_base_nodes(
    typed: &TypedFacts,
    nodes_by_id: &HashMap<&str, &LivenessNode>,
    candidates: &HashSet<i64>,
    roots: &mut HashMap<i64, RootReasons>,
) {
    let entrypoint_nodes = typed.facts.nodes.iter().filter(|node| {
        node.detail_get(crate::models::details::NodeDetailKey::ENTRYPOINT_BASE)
            .and_then(serde_json::Value::as_str)
            .is_some()
    });
    for dt_node in entrypoint_nodes.filter_map(|node| nodes_by_id.get(node.id.as_str())) {
        if !dt_node.is_test_ctx && candidates.contains(&dt_node.hash) {
            roots
                .entry(dt_node.hash)
                .or_default()
                .insert(RootReason::Entrypoint);
        }
    }
}

// Conservatively treats production method candidates as reachable when non-test code
// has an unresolved receiver method call with the same method name.
fn seed_unresolved_receiver_methods(
    conn: &Connection,
    method_cands_by_name: &HashMap<&str, Vec<&LivenessNode>>,
    path_test_spans: &HashMap<&str, Vec<(usize, usize)>>,
    roots: &mut HashMap<i64, RootReasons>,
) -> Result<()> {
    if method_cands_by_name.is_empty() {
        return Ok(());
    }
    let mut stmt = conn.prepare(&format!(
        "SELECT p.path, c.line, x.expression
         FROM resolution_coverage c
         JOIN path_dictionary p ON p.path_id = c.path_id
         JOIN coverage_expressions x ON x.expression_id = c.expression_id
         LEFT JOIN files f ON f.path = p.path
         WHERE c.status = '{unresolved}'
           AND COALESCE(f.is_test, 0) = 0",
        unresolved = CoverageStatus::Unresolved.as_str(),
    ))?;
    let mut rows = stmt.query_map([], |row| {
        Ok((
            row.get::<_, String>(0)?,
            row.get::<_, i64>(1)?,
            row.get::<_, String>(2)?,
        ))
    })?;
    while let Some((path, line, expr)) = rows.next().transpose()? {
        let spans = path_test_spans
            .get(path.as_str())
            .map_or(&[][..], Vec::as_slice);
        if is_test_line(spans, false, sql_usize(line, 0)) {
            continue;
        }
        let tail = syntax_for_file(&path).last(&expr);
        if tail.len() == expr.len()
            || tail.is_empty()
            || !tail.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
        {
            continue;
        }
        if let Some(cands) = method_cands_by_name.get(tail) {
            for cand in cands {
                roots
                    .entry(cand.hash)
                    .or_default()
                    .insert(RootReason::UnresolvedReceiver);
            }
        }
    }
    Ok(())
}
