//! `boundary_entry` and `must_implement` rule evaluation.

use super::edges::{is_permitted_interface_dispatch, push_edge_violation, ArchGraph};
use crate::lint_contract::{
    external_symbol_matches_prefix, ArchRuleSpec, ArchitectureConfig, ZoneSelector,
};
use crate::models::tags::{EdgeKind, NodeKind};
use crate::semantic::types::primitives::TypeExpr;
use crate::spectrum::lint::catalog::membership::{PathMembership, SelectorPaths};
use crate::spectrum::lint::catalog::rules::{
    edge_kind_and_confidence_match_rule, push_arch_violation, selector_matches_node, LoadedRule,
};
use crate::spectrum::lint::types::{IndexedEdge, IndexedNode, LintIndexData, LintViolation};
use std::collections::{HashMap, HashSet};

pub(crate) fn eval_boundary_entry(
    index: &LintIndexData,
    arch: &ArchitectureConfig,
    graph: &ArchGraph<'_>,
    loaded: &LoadedRule,
    violations: &mut Vec<LintViolation>,
) {
    let spec = &loaded.spec;
    let Some(to_sel) = &spec.to else {
        return;
    };
    let entries = PathMembership::for_globs(&spec.entrypoints);
    let is_entrypoint = |path: &str| entries.admits(path);
    let from = (spec.from.as_ref()).map(|sel| SelectorPaths::new(sel, &arch.zones));
    let to = SelectorPaths::new(to_sel, &arch.zones);
    let admits =
        |s: &str, d: &str| from.as_ref().is_none_or(|m| m.paths.admits(s)) && to.paths.admits(d);

    for (edge, src, dst) in graph.rule_edges(spec, true, admits) {
        if let Some(from) = &from {
            if !from.matches_node(src, index.file_language(&src.path)) {
                continue;
            }
        }
        if is_permitted_interface_dispatch(&graph.dispatch, spec, edge, dst, |iface| {
            !to.matches_node(iface, index.file_language(&iface.path)) || is_entrypoint(&iface.path)
        }) {
            continue;
        }
        let dst_lang = index.file_language(&dst.path);
        let src_lang = index.file_language(&src.path);
        if to.matches_node(dst, dst_lang)
            && !to.matches_node(src, src_lang)
            && !is_entrypoint(&dst.path)
        {
            push_edge_violation(
                violations,
                loaded,
                edge,
                dst,
                format!(
                    "boundary_entry violation: '{}' crosses into non-entrypoint '{}' ({})",
                    src.qualname, dst.qualname, dst.path
                ),
            );
        }
    }
}

type MustImplementIndex<'a> = (
    HashMap<i64, Vec<&'a IndexedEdge>>,
    HashSet<(&'a str, i64)>,
    HashMap<&'a str, Vec<&'a IndexedNode>>,
);

fn build_must_implement_index<'a>(
    index: &'a LintIndexData,
    spec: &ArchRuleSpec,
) -> MustImplementIndex<'a> {
    let nodes = index.nodes.as_ref().expect("nodes loaded");
    let edges = index.edges.as_deref().expect("edges loaded");
    let mut direct_edges_by_src: HashMap<i64, Vec<&IndexedEdge>> = HashMap::new();
    let mut path_refs_to_target: HashSet<(&str, i64)> = HashSet::new();
    for edge in edges {
        if edge_kind_and_confidence_match_rule(edge.kind, edge.confidence, spec) {
            direct_edges_by_src
                .entry(edge.src_hash)
                .or_default()
                .push(edge);
        }
        if matches!(edge.kind, EdgeKind::References | EdgeKind::Implements) {
            path_refs_to_target.insert((edge.path.as_str(), edge.dst_hash));
        }
    }
    let mut impl_nodes_by_receiver: HashMap<&str, Vec<&IndexedNode>> = HashMap::new();
    for node in nodes.values() {
        if node.kind == NodeKind::Impl.as_str() {
            if let Some(clean_recv) = node.receiver_base() {
                impl_nodes_by_receiver
                    .entry(clean_recv)
                    .or_default()
                    .push(node);
            }
        }
    }
    (
        direct_edges_by_src,
        path_refs_to_target,
        impl_nodes_by_receiver,
    )
}

fn edge_satisfies_selector(
    index: &LintIndexData,
    arch: &ArchitectureConfig,
    direct_edges_by_src: &HashMap<i64, Vec<&IndexedEdge>>,
    to_sel: &ZoneSelector,
    src_hash: i64,
) -> bool {
    let nodes = index.nodes.as_ref().expect("nodes loaded");
    direct_edges_by_src.get(&src_hash).is_some_and(|out_edges| {
        out_edges.iter().any(|edge| {
            nodes.get(&edge.dst_hash).is_some_and(|dst| {
                selector_matches_node(to_sel, dst, &arch.zones, index.file_language(&dst.path))
            })
        })
    })
}

fn impl_node_satisfies_selector(
    index: &LintIndexData,
    arch: &ArchitectureConfig,
    direct_edges_by_src: &HashMap<i64, Vec<&IndexedEdge>>,
    to_sel: &ZoneSelector,
    impl_node: &IndexedNode,
) -> bool {
    if edge_satisfies_selector(index, arch, direct_edges_by_src, to_sel, impl_node.hash) {
        return true;
    }
    let Some(TypeExpr::Path { segments, .. }) = impl_node.impl_trait.as_ref().map(|t| &t.expr)
    else {
        return false;
    };
    let clean = segments.join(".");
    let language_ok = to_sel.languages.is_empty()
        || index
            .file_language(&impl_node.path)
            .is_some_and(|lang| to_sel.languages.iter().any(|l| l == lang));
    let sym_ok = !to_sel.has_path_scope()
        && !to_sel.has_node_fact_predicates()
        && to_sel.decorators.is_empty()
        && language_ok
        && !direct_edges_by_src.contains_key(&impl_node.hash)
        && to_sel.symbols.iter().any(|s| {
            let symbol = crate::languages::types::dotted_any(s);
            clean == symbol || clean.ends_with(&format!(".{symbol}"))
        });
    sym_ok
        || (language_ok
            && to_sel.decorators.is_empty()
            && to_sel
                .external_symbols
                .iter()
                .any(|pre| external_symbol_matches_prefix(&clean, pre)))
}

pub(crate) fn eval_must_implement(
    index: &LintIndexData,
    arch: &ArchitectureConfig,
    loaded: &LoadedRule,
    violations: &mut Vec<LintViolation>,
) {
    let spec = &loaded.spec;
    let (Some(from_sel), Some(to_sel)) = (&spec.from, &spec.to) else {
        return;
    };
    let nodes = index.nodes.as_ref().expect("nodes loaded");
    let (direct_edges_by_src, path_refs_to_target, impl_nodes_by_receiver) =
        build_must_implement_index(index, spec);

    let mut candidates: Vec<&IndexedNode> = nodes
        .values()
        .filter(|n| {
            n.is_type_declaration()
                && !n.generated
                && n.is_public()
                && !index.file_role(&n.path).is_archive()
                && index.scope.in_scope(&n.path)
                && (spec.include_tests || (!n.is_test && !index.is_test_location(&n.path, n.line)))
                && selector_matches_node(from_sel, n, &arch.zones, index.file_language(&n.path))
                && !selector_matches_node(to_sel, n, &arch.zones, index.file_language(&n.path))
        })
        .collect();
    candidates.sort_by(|a, b| a.path.cmp(&b.path).then_with(|| a.line.cmp(&b.line)));

    let mut name_counts: HashMap<&str, usize> = HashMap::new();
    for n in nodes.values().filter(|n| n.is_type_declaration()) {
        *name_counts.entry(n.name.as_str()).or_default() += 1;
    }

    for ty in candidates {
        let unique_name = name_counts.get(ty.name.as_str()).copied().unwrap_or(0) <= 1;
        let satisfied_internal =
            edge_satisfies_selector(index, arch, &direct_edges_by_src, to_sel, ty.hash)
                || impl_nodes_by_receiver
                    .get(ty.name.as_str())
                    .is_some_and(|impls| {
                        impls.iter().any(|im| {
                            (im.path == ty.path
                                || path_refs_to_target.contains(&(im.path.as_str(), ty.hash))
                                || unique_name)
                                && impl_node_satisfies_selector(
                                    index,
                                    arch,
                                    &direct_edges_by_src,
                                    to_sel,
                                    im,
                                )
                        })
                    });
        if !satisfied_internal {
            let expected: Vec<String> = to_sel
                .symbols
                .iter()
                .chain(to_sel.external_symbols.iter())
                .cloned()
                .collect();
            push_arch_violation(
                violations,
                loaded,
                ty.path.clone(),
                Some(ty.line),
                format!(
                    "type '{}' ({}) does not implement required contract [{}]",
                    ty.qualname,
                    ty.kind,
                    expected.join(", ")
                ),
                Some(ty.qualname.clone()),
                None,
            );
        }
    }
}
