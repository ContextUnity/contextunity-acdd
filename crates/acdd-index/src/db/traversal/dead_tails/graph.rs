use super::types::{DeadTailsGraph, DeadTailsNode};
use crate::languages::dependency_registry::DependencyRegistry;
use crate::languages::types::{syntax_for_file, syntax_for_language};
use crate::models::{
    details::NodeDetailFlags,
    sql_usize,
    tags::{CoverageStatus, EdgeKind, NodeKind},
};
use crate::semantic::types::model::ValueExpr;
use crate::typed_facts::{decode_facts, FlowState, TypedFacts};
use acdd_core::file_roles::is_test_line;
use acdd_core::path_policy::normalize_rel_path;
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
fn is_under_cfg_test_module(qualname: &str, cfg_test_mods: &HashSet<String>) -> bool {
    if cfg_test_mods.is_empty() {
        return false;
    }
    if cfg_test_mods.contains(qualname) {
        return true;
    }
    for (idx, ch) in qualname.char_indices() {
        if ch == '.' && cfg_test_mods.contains(&qualname[..idx]) {
            return true;
        }
    }
    false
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

struct LoadedNodes {
    nodes: HashMap<i64, DeadTailsNode>,
    node_names: HashSet<String>,
    module_names: HashSet<String>,
}

fn normalize_rust_mod_decl_qualname(qualname: &str, path: &str) -> Option<String> {
    let suffix = if path == "lib.rs" || path.ends_with("/lib.rs") {
        "lib"
    } else if path == "main.rs" || path.ends_with("/main.rs") {
        "main"
    } else {
        return None;
    };
    if let Some(rest) = qualname
        .strip_prefix(suffix)
        .and_then(|s| s.strip_prefix('.'))
    {
        return Some(rest.to_owned());
    }
    let needle = format!(".{suffix}.");
    qualname
        .rsplit_once(&needle)
        .map(|(head, tail)| format!("{head}.{tail}"))
}

fn record_node_row_indexes(
    node: &DeadTailsNode,
    raw_cfg_test_decls: &mut Vec<(String, String)>,
    non_test_mod_decls: &mut HashSet<String>,
    node_names: &mut HashSet<String>,
    module_names: &mut HashSet<String>,
) {
    if node.kind == "module_declaration" {
        if node.flags.has_cfg_test {
            raw_cfg_test_decls.push((node.qualname.clone(), node.path.clone()));
        } else {
            non_test_mod_decls.insert(node.qualname.clone());
            if let Some(norm) = normalize_rust_mod_decl_qualname(&node.qualname, &node.path) {
                non_test_mod_decls.insert(norm);
            }
        }
    }
    if !matches!(
        NodeKind::parse(&node.kind),
        Some(
            NodeKind::Document
                | NodeKind::Invariant
                | NodeKind::Field
                | NodeKind::Variable
                | NodeKind::Table
                | NodeKind::Component
        )
    ) {
        node_names.insert(node.name.clone());
    }
    if node.kind == "module_declaration"
        || matches!(
            NodeKind::parse(&node.kind),
            Some(NodeKind::Module | NodeKind::Namespace)
        )
    {
        if let Some(tail) = node.qualname.rsplit('.').next().filter(|t| !t.is_empty()) {
            module_names.insert(tail.to_owned());
        }
    }
}

fn mark_cfg_test_module_nodes(
    raw_cfg_test_decls: Vec<(String, String)>,
    non_test_mod_decls: &HashSet<String>,
    nodes: &mut HashMap<i64, DeadTailsNode>,
) {
    let mut cfg_test_mods: HashSet<String> = HashSet::new();
    for (qn, path) in raw_cfg_test_decls {
        let norm = normalize_rust_mod_decl_qualname(&qn, &path);
        if non_test_mod_decls.contains(&qn)
            || norm
                .as_deref()
                .is_some_and(|n| non_test_mod_decls.contains(n))
        {
            continue;
        }
        cfg_test_mods.insert(qn);
        if let Some(n) = norm {
            cfg_test_mods.insert(n);
        }
    }
    if cfg_test_mods.is_empty() {
        return;
    }
    for node in nodes.values_mut() {
        if !node.is_test_ctx && is_under_cfg_test_module(&node.qualname, &cfg_test_mods) {
            node.mark_test_ctx();
        }
    }
}

fn load_dead_tails_nodes(conn: &Connection) -> Result<LoadedNodes> {
    let mut nodes: HashMap<i64, DeadTailsNode> = HashMap::new();
    let mut non_test_mod_decls: HashSet<String> = HashSet::new();
    let mut raw_cfg_test_decls: Vec<(String, String)> = Vec::new();
    let mut node_names: HashSet<String> = HashSet::new();
    let mut module_names: HashSet<String> = HashSet::new();

    let mut stmt = conn.prepare(
        "SELECT n.node_hash, n.id, n.kind, n.name, n.qualname, p.path, n.line, n.end_line,
                (n.is_test != 0 OR COALESCE(f.is_test, 0) != 0), n.generated != 0, n.language, n.details
         FROM nodes n
         JOIN path_dictionary p ON p.path_id = n.path_id
         LEFT JOIN files f ON f.path = p.path",
    )?;
    let mut rows = stmt.query([])?;
    while let Some(row) = rows.next()? {
        let hash: i64 = row.get(0)?;
        let id: String = row.get(1)?;
        let kind: String = row.get(2)?;
        let name: String = row.get(3)?;
        let qualname: String = row.get(4)?;
        let path: String = row.get(5)?;
        let line: i64 = row.get(6)?;
        let end_line: i64 = row.get(7)?;
        let base_test: bool = row.get(8)?;
        let generated: bool = row.get(9)?;
        let language: String = row.get(10)?;
        let details_raw: String = row.get(11)?;

        let flags = NodeDetailFlags::from_json(&details_raw);
        let is_test_ctx = base_test || flags.has_cfg_test;
        let (bases_raw, exports_raw) =
            DependencyRegistry::parse_node_bases_and_exports(&details_raw);

        let node = DeadTailsNode {
            hash,
            id,
            kind,
            name,
            qualname,
            path,
            line,
            end_line,
            is_test_ctx,
            generated,
            language,
            flags,
            bases_raw,
            exports_raw,
        };
        record_node_row_indexes(
            &node,
            &mut raw_cfg_test_decls,
            &mut non_test_mod_decls,
            &mut node_names,
            &mut module_names,
        );
        nodes.insert(hash, node);
    }

    mark_cfg_test_module_nodes(raw_cfg_test_decls, &non_test_mod_decls, &mut nodes);
    Ok(LoadedNodes {
        nodes,
        node_names,
        module_names,
    })
}

fn seed_subclass_entrypoints(
    nodes: &HashMap<i64, DeadTailsNode>,
    contains_children: &HashMap<i64, Vec<i64>>,
    inherit_edges: &[(i64, i64)],
    subclass_entrypoints: &HashSet<String>,
    candidates: &HashSet<i64>,
    roots: &mut HashSet<i64>,
) {
    if subclass_entrypoints.is_empty() {
        return;
    }
    let matches_ep = |name: &str| {
        subclass_entrypoints
            .iter()
            .any(|ep| DependencyRegistry::symbol_name_matches(name, ep))
    };
    let mut active: HashSet<i64> = HashSet::new();
    for (&h, n) in nodes {
        let Some(raw) = n.bases_raw.as_deref() else {
            continue;
        };
        let trimmed = raw.trim_matches(|c| matches!(c, '(' | ')' | '[' | ']' | ' '));
        if trimmed
            .split(',')
            .filter_map(|p| p.split(['[', ':']).next())
            .any(|b| !b.trim().is_empty() && matches_ep(b.trim()))
        {
            active.insert(h);
        }
    }
    for &(src, dst) in inherit_edges {
        if nodes
            .get(&dst)
            .is_some_and(|d| matches_ep(&d.name) || matches_ep(&d.qualname))
        {
            active.insert(src);
        }
    }
    while inherit_edges.iter().fold(false, |ch, &(s, d)| {
        ch | (active.contains(&d) && active.insert(s))
    }) {}
    for cls in active {
        if let Some(children) = contains_children.get(&cls) {
            roots.extend(children.iter().filter(|c| candidates.contains(c)));
        }
    }
}

fn seed_manifest_entrypoints(
    nodes: &HashMap<i64, DeadTailsNode>,
    dep_registry: &DependencyRegistry,
    candidates: &HashSet<i64>,
    roots: &mut HashSet<i64>,
) {
    if dep_registry.manifest_entrypoints().is_empty() {
        return;
    }
    let mut by_path: HashMap<&str, Vec<&DeadTailsNode>> = HashMap::new();
    for node in nodes.values() {
        by_path.entry(node.path.as_str()).or_default().push(node);
    }
    for entry in dep_registry.manifest_entrypoints() {
        if let Some((mod_part, callable)) = entry.target.split_once(':') {
            let mod_path = mod_part.replace('.', "/");
            let init_path = format!("{mod_path}/__init__");
            let module_nodes = by_path
                .iter()
                .filter(|(path, _)| {
                    entry.relative_path(path).is_some_and(|rel| {
                        let stem = rel
                            .strip_prefix("src/")
                            .unwrap_or(rel)
                            .rsplit_once('.')
                            .map_or(rel, |(s, _)| s);
                        stem == mod_path || stem == init_path
                    })
                })
                .flat_map(|(_, pnodes)| pnodes);
            roots.extend(
                module_nodes
                    .filter(|n| candidates.contains(&n.hash) && n.name == callable)
                    .map(|n| n.hash),
            );
            continue;
        }
        let Some(target_rel) = normalize_rel_path(entry.target.trim()) else {
            continue;
        };
        let full = if entry.scope.is_empty() {
            target_rel
        } else {
            format!("{}/{target_rel}", entry.scope)
        };
        let Some(pnodes) = by_path.get(full.as_str()) else {
            continue;
        };
        let exports: Vec<_> = pnodes
            .iter()
            .filter(|n| n.kind == NodeKind::Module.as_str())
            .flat_map(|n| &n.exports_raw)
            .collect();
        let value_exports = exports.iter().filter(|e| !e.type_only);
        let has_star = value_exports.clone().any(|e| e.star);
        let names: HashSet<&str> = value_exports
            .flat_map(|e| {
                [
                    e.local.as_deref(),
                    Some(e.name.as_str()).filter(|n| !n.is_empty()),
                ]
            })
            .flatten()
            .collect();
        roots.extend(
            pnodes
                .iter()
                .filter(|n| {
                    candidates.contains(&n.hash)
                        && if exports.is_empty() {
                            n.flags.is_public
                        } else {
                            (has_star && n.flags.is_public) || names.contains(n.name.as_str())
                        }
                })
                .map(|n| n.hash),
        );
    }
}

fn seed_planned_seams(
    conn: &Connection,
    nodes: &HashMap<i64, DeadTailsNode>,
    doc_edges: &[(i64, i64)],
    candidates: &HashSet<i64>,
    roots: &mut HashSet<i64>,
) -> Result<()> {
    let mut planned_syms = HashSet::new();
    let mut planned_docs = HashSet::new();
    let mut stmt = conn.prepare(&format!(
        "SELECT d.path, d.referenced_symbols, n.node_hash FROM doc_sections d JOIN nodes n ON n.id = d.doc_id WHERE json_extract(n.details, '$.status') = 'planned' AND {}",
        crate::db::schema::not_archived_sql("d.path")
    ))?;
    let mut rows = stmt.query([])?;
    while let Some(row) = rows.next()? {
        planned_docs.insert(row.get::<_, i64>(2)?);
        if let Ok(refs) = serde_json::from_str::<Vec<String>>(&row.get::<_, String>(1)?) {
            planned_syms.extend(refs.into_iter().filter(|s| !s.is_empty()));
        }
    }
    for &(src, dst) in doc_edges {
        if planned_docs.contains(&src) && candidates.contains(&dst) {
            roots.insert(dst);
        }
    }
    if !planned_syms.is_empty() {
        for &c in candidates {
            if let Some(n) = nodes.get(&c) {
                if planned_syms.iter().any(|s| {
                    n.id == *s
                        || DependencyRegistry::symbol_name_matches(&n.name, s)
                        || DependencyRegistry::symbol_name_matches(&n.qualname, s)
                }) {
                    roots.insert(c);
                }
            }
        }
    }
    Ok(())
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
         WHERE kind IN ('{calls}', '{refs}', '{possible}', '{impls}', '{inherits}', '{bases}', '{contains}', '{handles}', '{ref_doc}', '{docs}', '{gov}', 'exports')",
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
    let subclass_entrypoints = dep_registry.dead_tails_manifest_rules("");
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
    roots.extend(entry_roots.iter().copied());

    propagate_nested_contains(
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
    })
}

fn propagate_nested_contains(
    nodes: &HashMap<i64, DeadTailsNode>,
    contains_children: &HashMap<i64, Vec<i64>>,
    candidates: &HashSet<i64>,
    fwd_set: &mut HashMap<i64, HashSet<i64>>,
) {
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
    seed_unresolved_receiver_methods(conn, &method_cands_by_name, &path_test_spans, roots)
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
        if r.kind == EdgeKind::References.as_str() {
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
