use super::nodes::{load_dead_tails_nodes, LoadedNodes};
use super::roots::{
    seed_external_base_overrides, seed_manifest_entrypoints, seed_planned_seams,
    seed_subclass_entrypoints,
};
use super::types::{DeadTailsGraph, DeadTailsNode};
use crate::languages::dependency_registry::DependencyRegistry;
use crate::languages::types::{syntax_for_file, syntax_for_language};
use crate::models::{
    sql_usize,
    tags::{CoverageStatus, EdgeKind, NodeKind, ReferenceKind},
};
use crate::semantic::types::model::ValueExpr;
use crate::typed_facts::{decode_facts, FlowState, TypedFacts};
use acdd_core::file_roles::is_test_line;
use anyhow::Result;
use rayon::prelude::*;
use rusqlite::Connection;
use std::collections::{HashMap, HashSet, VecDeque};
use std::path::Path;

/// The `(path, project(facts))` of the `local_facts` rows `sql` selects as `(path, facts_blob)` whose path `keep`
/// admits, in row order; rows whose blob does not decode are skipped. Blobs are read sequentially and decoded in
/// parallel.
pub(crate) fn decode_local_facts<T: Send>(
    conn: &Connection,
    sql: &str,
    keep: impl Fn(&str) -> bool,
    project: impl Fn(TypedFacts) -> T + Sync,
) -> Result<Vec<(String, T)>> {
    let mut stmt = conn.prepare(sql)?;
    let mut rows = stmt.query([])?;
    let mut blobs: Vec<(String, Vec<u8>)> = Vec::new();
    while let Some(row) = rows.next()? {
        let path: String = row.get(0)?;
        if keep(&path) {
            blobs.push((path, row.get(1)?));
        }
    }
    Ok(blobs
        .into_par_iter()
        .filter_map(|(path, blob)| Some((path, project(decode_facts(&blob).ok()?)))) // allow-discard: skip corrupt fact blob
        .collect())
}
fn is_dead_tail_callable_kind(kind: &str) -> bool {
    matches!(
        NodeKind::parse(kind),
        Some(NodeKind::Function | NodeKind::Method)
    )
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

#[derive(Default)]
struct LoadedDeadTailsEdges {
    fwd_set: HashMap<i64, HashSet<i64>>,
    contains_children: HashMap<i64, Vec<i64>>,
    inherit_edges: Vec<(i64, i64)>,
    doc_edges: Vec<(i64, i64)>,
    trait_members: HashSet<i64>,
    implements_connected: HashSet<i64>,
    non_test_ref_targets: HashSet<i64>,
    non_callable_prod_targets: HashSet<i64>,
    registration_targets: HashSet<i64>,
}

fn record_call_or_ref_edge(
    edge_kind: EdgeKind,
    src: i64,
    dst: i64,
    prod_src: Option<&DeadTailsNode>,
    edges: &mut LoadedDeadTailsEdges,
) {
    if edge_kind == EdgeKind::References && prod_src.is_some() {
        edges.non_test_ref_targets.insert(dst);
    }
    if prod_src.is_some_and(|n| !is_dead_tail_callable_kind(&n.kind) || n.generated) {
        edges.non_callable_prod_targets.insert(dst);
    }
    if prod_src.is_some_and(|n| is_registration_kind(&n.kind)) {
        edges.registration_targets.insert(dst);
    }
    edges.fwd_set.entry(src).or_default().insert(dst);
}

fn record_dead_tails_edge(
    nodes: &HashMap<i64, DeadTailsNode>,
    src: i64,
    kind_str: &str,
    dst: i64,
    edges: &mut LoadedDeadTailsEdges,
) {
    let src_node = nodes.get(&src);
    let prod_src = src_node.filter(|n| !n.is_test_ctx);
    let known_other_dst = src != dst && nodes.contains_key(&dst);
    if kind_str == EdgeKind::Decorates.as_str() {
        // A workspace decorator receives the decorated callable and is itself consumed by it.
        if known_other_dst && prod_src.is_some() {
            edges.non_callable_prod_targets.extend([src, dst]);
        }
        return;
    }
    if kind_str == "exports" {
        if known_other_dst && prod_src.is_some() {
            edges.non_callable_prod_targets.insert(dst);
        }
        return;
    }
    match EdgeKind::parse(kind_str) {
        Some(EdgeKind::Contains) => {
            if src_node.is_some_and(|p| {
                p.kind == NodeKind::Trait.as_str()
                    || (p.kind == NodeKind::Impl.as_str() && p.flags.has_impl_trait)
            }) {
                edges.trait_members.insert(dst);
            }
            if known_other_dst && src_node.is_some() {
                edges.contains_children.entry(src).or_default().push(dst);
            }
        }
        Some(EdgeKind::Inherits | EdgeKind::Bases) => edges.inherit_edges.push((src, dst)),
        Some(EdgeKind::ReferencesDoc | EdgeKind::Documents | EdgeKind::Governs) => {
            edges.doc_edges.push((src, dst));
        }
        Some(EdgeKind::Implements) => {
            edges.inherit_edges.push((src, dst));
            edges.implements_connected.insert(src);
            edges.implements_connected.insert(dst);
        }
        Some(EdgeKind::Handles)
            if known_other_dst && prod_src.is_some_and(|n| is_registration_kind(&n.kind)) =>
        {
            edges.non_callable_prod_targets.insert(dst);
            edges.registration_targets.insert(dst);
        }
        Some(edge_kind @ (EdgeKind::Calls | EdgeKind::References | EdgeKind::PossibleCalls))
            if known_other_dst && src_node.is_some() =>
        {
            record_call_or_ref_edge(edge_kind, src, dst, prod_src, edges);
        }
        _ => {}
    }
}

fn load_dead_tails_edges(
    conn: &Connection,
    nodes: &HashMap<i64, DeadTailsNode>,
) -> Result<LoadedDeadTailsEdges> {
    let mut edges = LoadedDeadTailsEdges::default();
    let mut stmt = conn.prepare(&format!(
        "SELECT src_hash, kind, dst_hash
         FROM edges
         WHERE kind IN ('{calls}', '{refs}', '{possible}', '{impls}', '{inherits}', '{bases}', '{contains}', '{handles}', '{ref_doc}', '{docs}', '{gov}', '{decorates}', 'exports')",
        calls = EdgeKind::Calls.as_str(),
        refs = EdgeKind::References.as_str(),
        possible = EdgeKind::PossibleCalls.as_str(),
        impls = EdgeKind::Implements.as_str(),
        inherits = EdgeKind::Inherits.as_str(),
        bases = EdgeKind::Bases.as_str(),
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
        ))
    })?;
    for row in rows {
        let (src, kind_str, dst) = row?;
        record_dead_tails_edge(nodes, src, &kind_str, dst, &mut edges);
    }
    Ok(edges)
}

fn collect_candidates_and_initial_roots(
    nodes: &HashMap<i64, DeadTailsNode>,
    edges: &LoadedDeadTailsEdges,
) -> (HashSet<i64>, HashSet<i64>, HashSet<i64>) {
    let mut candidates = HashSet::new();
    let mut roots = HashSet::new();
    let mut entry_roots = HashSet::new();
    for node in nodes.values() {
        if !is_dead_tail_callable_kind(&node.kind)
            || node.generated
            || node.is_test_ctx
            || node.flags.is_overload
            || node.name.is_empty()
            || node.name == "<lambda>"
        {
            continue;
        }
        candidates.insert(node.hash);
        let is_main =
            node.name == "main" && (node.path == "main.rs" || node.path.ends_with("/main.rs"));
        if node.flags.has_entrypoint
            || is_main
            || node.flags.has_tool
            || edges.registration_targets.contains(&node.hash)
        {
            entry_roots.insert(node.hash);
        }
        if edges.implements_connected.contains(&node.hash)
            || edges.trait_members.contains(&node.hash)
            || node.flags.has_trait_default
            || edges.non_test_ref_targets.contains(&node.hash)
            || edges.non_callable_prod_targets.contains(&node.hash)
        {
            roots.insert(node.hash);
        }
    }
    (candidates, roots, entry_roots)
}

pub(super) fn load_dead_tails_graph(
    conn: &Connection,
    workspace_root: Option<&Path>,
) -> Result<DeadTailsGraph> {
    let dep_registry = workspace_root
        .map(|root| DependencyRegistry::collect(Some(root)))
        .unwrap_or_else(DependencyRegistry::bundled_framework_rules);
    let (subclass_entrypoints, modeled_bases) = dep_registry.dead_tails_manifest_rules("");
    let LoadedNodes {
        nodes,
        node_names,
        module_names,
    } = load_dead_tails_nodes(conn)?;
    let mut edges = load_dead_tails_edges(conn, &nodes)?;
    let (candidates, mut roots, mut entry_roots) =
        collect_candidates_and_initial_roots(&nodes, &edges);

    seed_planned_seams(conn, &nodes, &edges.doc_edges, &candidates, &mut roots)?;
    seed_subclass_entrypoints(
        &nodes,
        &edges.contains_children,
        &edges.inherit_edges,
        &subclass_entrypoints,
        &candidates,
        &mut entry_roots,
    );
    seed_manifest_entrypoints(&nodes, &dep_registry, &candidates, &mut entry_roots);
    seed_external_base_overrides(
        &nodes,
        &edges.contains_children,
        &edges.inherit_edges,
        &candidates,
        &modeled_bases,
        &mut roots,
    );
    roots.extend(entry_roots.iter().copied());

    let enclosing = propagate_nested_contains(
        &nodes,
        &edges.contains_children,
        &candidates,
        &mut edges.fwd_set,
    );
    wire_indexed_callbacks_and_unresolved_receivers(
        conn,
        &nodes,
        &candidates,
        &mut edges.fwd_set,
        &mut roots,
    )?;

    let fwd = edges
        .fwd_set
        .into_iter()
        .map(|(k, v)| (k, v.into_iter().collect()))
        .collect();

    Ok(DeadTailsGraph {
        nodes,
        fwd,
        candidates,
        roots,
        entry_roots,
        node_names,
        module_names,
        enclosing,
    })
}

fn propagate_nested_contains(
    nodes: &HashMap<i64, DeadTailsNode>,
    contains_children: &HashMap<i64, Vec<i64>>,
    candidates: &HashSet<i64>,
    fwd_set: &mut HashMap<i64, HashSet<i64>>,
) -> HashMap<i64, i64> {
    let mut enclosing = HashMap::new();
    for &outer in candidates {
        let Some(children) = contains_children.get(&outer) else {
            continue;
        };
        let mut seen = HashSet::new();
        let mut queue: VecDeque<i64> = children.iter().copied().collect();
        while let Some(child_hash) = queue.pop_front() {
            if !seen.insert(child_hash) {
                continue;
            }
            if candidates.contains(&child_hash) {
                fwd_set.entry(outer).or_default().insert(child_hash);
                enclosing.insert(child_hash, outer);
                continue;
            }
            let Some(child) = nodes.get(&child_hash) else {
                continue;
            };
            if !child.is_test_ctx
                && matches!(
                    NodeKind::parse(&child.kind),
                    Some(NodeKind::Struct | NodeKind::Impl | NodeKind::Enum)
                )
            {
                if let Some(nested) = contains_children.get(&child_hash) {
                    queue.extend(nested.iter().copied());
                }
            }
        }
    }
    enclosing
}

fn wire_value_expr_callbacks<F: FnMut(&str, &str, usize)>(
    owner_id: &str,
    expr: &ValueExpr,
    line: usize,
    wire: &mut F,
) {
    match expr {
        ValueExpr::Alias { name } => wire(owner_id, name, line),
        ValueExpr::Call { callee, site } => {
            wire(owner_id, callee, line);
            if let Some(receiver) = site.as_ref().and_then(|s| s.receiver.as_deref()) {
                wire_value_expr_callbacks(owner_id, receiver, line, wire);
            }
        }
        ValueExpr::Await { value }
        | ValueExpr::Scoped { value, .. }
        | ValueExpr::Project { value, .. }
        | ValueExpr::RustField { value, .. }
        | ValueExpr::RustProject { value, .. } => {
            wire_value_expr_callbacks(owner_id, value, line, wire);
        }
        ValueExpr::BranchJoin { alternatives } => {
            for alt in alternatives {
                wire_value_expr_callbacks(owner_id, alt, line, wire);
            }
        }
        ValueExpr::Object { members, .. } => {
            for member in members {
                wire(owner_id, member.declaration_name(), line);
            }
        }
        _ => {}
    }
}

fn wire_indexed_callbacks_and_unresolved_receivers(
    conn: &Connection,
    nodes: &HashMap<i64, DeadTailsNode>,
    candidates: &HashSet<i64>,
    fwd_set: &mut HashMap<i64, HashSet<i64>>,
    roots: &mut HashSet<i64>,
) -> Result<()> {
    let mut path_cands_by_name: HashMap<&str, HashMap<&str, Vec<&DeadTailsNode>>> = HashMap::new();
    let mut method_cands_by_name: HashMap<&str, Vec<&DeadTailsNode>> = HashMap::new();
    let mut path_test_spans: HashMap<&str, Vec<(usize, usize)>> = HashMap::new();
    let mut nodes_by_id: HashMap<&str, &DeadTailsNode> = HashMap::with_capacity(nodes.len());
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
            path_cands_by_name
                .entry(node.path.as_str())
                .or_default()
                .entry(node.name.as_str())
                .or_default()
                .push(node);
            if node.kind == NodeKind::Method.as_str() {
                method_cands_by_name
                    .entry(node.name.as_str())
                    .or_default()
                    .push(node);
            }
            if !roots.contains(&node.hash) {
                paths_needing_facts.insert(node.path.as_str());
            }
        }
    }

    if !paths_needing_facts.is_empty() {
        let decoded = decode_local_facts(
            conn,
            "SELECT path, facts_blob FROM local_facts WHERE is_test = 0 AND generated = 0",
            |path| path_cands_by_name.contains_key(path) && paths_needing_facts.contains(path),
            |typed| typed,
        )?;
        for (path, typed) in decoded {
            let by_name = &path_cands_by_name[path.as_str()];
            let test_spans = path_test_spans
                .get(path.as_str())
                .map_or(&[][..], Vec::as_slice);
            wire_path_facts(
                &typed,
                by_name,
                test_spans,
                &nodes_by_id,
                candidates,
                fwd_set,
                roots,
            );
        }
    }
    seed_unresolved_receiver_methods(conn, &method_cands_by_name, &path_test_spans, roots)?;
    wire_dynamically_loaded_members(conn, &nodes_by_id, candidates, fwd_set, roots)
}

/// Credits `module.name()` calls in a file that loads sources by path to the members of the files
/// it names, which no import binds. A test harness only makes them test-reachable.
fn wire_dynamically_loaded_members(
    conn: &Connection,
    nodes_by_id: &HashMap<&str, &DeadTailsNode>,
    candidates: &HashSet<i64>,
    fwd_set: &mut HashMap<i64, HashSet<i64>>,
    roots: &mut HashSet<i64>,
) -> Result<()> {
    let loaders = crate::languages::profiles()
        .flat_map(|profile| profile.dynamic_loader_callees())
        // A from-import records only a tail of the dotted callee.
        .flat_map(|callee| {
            std::iter::successors(Some(*callee), |c| c.split_once('.').map(|(_, tail)| tail))
        })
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
        let members: Vec<&DeadTailsNode> = nodes_by_id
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
                        fwd_set.entry(caller.hash).or_default().insert(target.hash);
                    }
                    None => {
                        roots.insert(target.hash);
                    }
                }
            }
        }
    }
    Ok(())
}

struct PathWireTables<'a> {
    by_name: &'a HashMap<&'a str, Vec<&'a DeadTailsNode>>,
    test_spans: &'a [(usize, usize)],
    nodes_by_id: &'a HashMap<&'a str, &'a DeadTailsNode>,
    candidates: &'a HashSet<i64>,
}

fn wire_reference_expression(
    source_id: &str,
    expr: &str,
    line: usize,
    tables: &PathWireTables<'_>,
    fwd_set: &mut HashMap<i64, HashSet<i64>>,
    roots: &mut HashSet<i64>,
) {
    let caller = tables.nodes_by_id.get(source_id).copied();
    if is_test_line(tables.test_spans, false, line) || caller.is_some_and(|c| c.is_test_ctx) {
        return;
    }
    let syntax = syntax_for_language(caller.map_or("", |node| node.language.as_str()));
    let tail = syntax.last(expr);
    let has_scope = syntax.is_scope_qualified(expr);
    let targets = tables
        .by_name
        .get(tail)
        .into_iter()
        .flatten()
        .filter(|target| {
            (has_scope || target.kind == NodeKind::Function.as_str())
                && !(sql_usize(target.line, 0)..=sql_usize(target.end_line, 0)).contains(&line)
        });
    for target in targets {
        match caller.filter(|c| tables.candidates.contains(&c.hash) && c.hash != target.hash) {
            Some(c) => {
                fwd_set.entry(c.hash).or_default().insert(target.hash);
            }
            None => {
                roots.insert(target.hash);
            }
        }
    }
}

fn wire_path_facts(
    typed: &TypedFacts,
    by_name: &HashMap<&str, Vec<&DeadTailsNode>>,
    test_spans: &[(usize, usize)],
    nodes_by_id: &HashMap<&str, &DeadTailsNode>,
    candidates: &HashSet<i64>,
    fwd_set: &mut HashMap<i64, HashSet<i64>>,
    roots: &mut HashSet<i64>,
) {
    let entrypoint_nodes = typed.facts.nodes.iter().filter(|node| {
        node.detail_get(crate::models::details::NodeDetailKey::ENTRYPOINT_BASE)
            .and_then(serde_json::Value::as_str)
            .is_some()
    });
    for dt_node in entrypoint_nodes.filter_map(|node| nodes_by_id.get(node.id.as_str())) {
        if !dt_node.is_test_ctx && candidates.contains(&dt_node.hash) {
            roots.insert(dt_node.hash);
        }
    }
    let tables = PathWireTables {
        by_name,
        test_spans,
        nodes_by_id,
        candidates,
    };
    let mut wire_expr = |source_id: &str, expr: &str, line: usize| {
        wire_reference_expression(source_id, expr, line, &tables, fwd_set, roots);
    };
    for r in &typed.facts.references {
        let value_read = r.kind == ReferenceKind::Reads.as_str() && !r.expression.contains('.');
        if r.kind == EdgeKind::References.as_str() || value_read {
            wire_expr(r.source.as_str(), r.expression.as_str(), r.line);
        }
    }
    for (owner_id, state) in typed.flows.cache_entries() {
        let FlowState::Valid { facts, .. } = state else {
            continue;
        };
        let values = facts
            .bindings
            .iter()
            .map(|b| (&b.value, b.position.line))
            .chain(
                facts
                    .branch_joins
                    .iter()
                    .map(|j| (&j.value, j.position.line)),
            )
            .chain(facts.fields.iter().map(|f| (&f.value, f.position.line)));
        for (value, line) in values {
            wire_value_expr_callbacks(owner_id, value, line, &mut wire_expr);
        }
    }
}

// Conservatively treats production method candidates as reachable when non-test code
// has an unresolved receiver method call with the same method name.
fn seed_unresolved_receiver_methods(
    conn: &Connection,
    method_cands_by_name: &HashMap<&str, Vec<&DeadTailsNode>>,
    path_test_spans: &HashMap<&str, Vec<(usize, usize)>>,
    roots: &mut HashSet<i64>,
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
            roots.extend(cands.iter().map(|cand| cand.hash));
        }
    }
    Ok(())
}
