//! Dependency, single-owner, and external-symbol rule evaluation over indexed edges.

use super::membership::PathMembership;
use super::predicates::{
    check_dependency_edge_violation, check_external_rule_violation,
    check_single_owner_edge_violation, external_source_matches_selector,
};
use crate::db::lint::catalog::rules::{
    edge_kind_and_confidence_match_rule, push_arch_violation, selector_has_internal_criteria,
    selector_matches_node, LoadedRule,
};
use crate::db::lint::types::{
    ExternalOccurrence, IndexedEdge, IndexedNode, LintIndexData, LintViolation,
};
use crate::models::tags::{EdgeKind, NodeKind};
use acdd_lint::{ArchRuleSpec, ArchitectureConfig, ZoneSelector};
use std::collections::HashMap;

pub(super) fn push_edge_violation(
    violations: &mut Vec<LintViolation>,
    loaded: &LoadedRule,
    edge: &IndexedEdge,
    dst: &IndexedNode,
    msg: String,
) {
    push_arch_violation(
        violations,
        loaded,
        edge.path.clone(),
        Some(edge.line),
        msg,
        Some(dst.qualname.clone()),
        Some(dst.path.clone()),
    );
}

fn push_ext_violation(
    violations: &mut Vec<LintViolation>,
    loaded: &LoadedRule,
    ext: &ExternalOccurrence,
    msg: String,
    display: String,
) {
    push_arch_violation(
        violations,
        loaded,
        ext.path.clone(),
        ext.line,
        msg,
        Some(display),
        None,
    );
}

pub(super) struct InterfaceDispatchIndex<'a> {
    method_ifaces: HashMap<i64, Vec<&'a IndexedNode>>,
    enclosing_impl: HashMap<i64, &'a IndexedNode>,
    impls_by_path: HashMap<&'a str, Vec<&'a IndexedNode>>,
    trait_by_name: HashMap<&'a str, Vec<&'a IndexedNode>>,
}

impl<'a> InterfaceDispatchIndex<'a> {
    pub(super) fn build(index: &'a LintIndexData) -> Self {
        let nodes = index.nodes.as_ref().expect("nodes loaded");
        let edges = index.edges.as_deref().expect("edges loaded");
        let mut method_ifaces: HashMap<i64, Vec<&'a IndexedNode>> = HashMap::new();
        let mut enclosing_impl: HashMap<i64, &'a IndexedNode> = HashMap::new();
        for edge in edges {
            if matches!(
                edge.kind,
                EdgeKind::Implements | EdgeKind::Overrides | EdgeKind::Inherits
            ) {
                if let Some(dst) = nodes.get(&edge.dst_hash) {
                    method_ifaces.entry(edge.src_hash).or_default().push(dst);
                }
            } else if edge.kind == EdgeKind::Contains {
                if let Some(src) = nodes.get(&edge.src_hash) {
                    if src.kind == NodeKind::Impl.as_str() {
                        enclosing_impl.insert(edge.dst_hash, src);
                    }
                }
            }
        }
        let mut trait_by_name: HashMap<&'a str, Vec<&'a IndexedNode>> = HashMap::new();
        let mut impls_by_path: HashMap<&'a str, Vec<&'a IndexedNode>> = HashMap::new();
        for node in nodes.values() {
            if matches!(node.kind.as_str(), "trait" | "interface") {
                trait_by_name
                    .entry(node.name.as_str())
                    .or_default()
                    .push(node);
            } else if node.kind == NodeKind::Impl.as_str() {
                impls_by_path
                    .entry(node.path.as_str())
                    .or_default()
                    .push(node);
            }
        }
        Self {
            method_ifaces,
            enclosing_impl,
            impls_by_path,
            trait_by_name,
        }
    }

    fn innermost_enclosing_impl(&self, dst: &'a IndexedNode) -> Option<&'a IndexedNode> {
        if let Some(&imp) = self.enclosing_impl.get(&dst.hash) {
            return Some(imp);
        }
        self.impls_by_path.get(dst.path.as_str()).and_then(|imps| {
            imps.iter()
                .copied()
                .filter(|imp| imp.line <= dst.line && dst.line <= imp.end_line)
                .min_by_key(|imp| imp.end_line.saturating_sub(imp.line))
        })
    }

    fn dispatched_interfaces(&self, dst: &'a IndexedNode) -> Vec<&'a IndexedNode> {
        if let Some(direct) = self.method_ifaces.get(&dst.hash) {
            if !direct.is_empty() {
                return direct.clone();
            }
        }
        let Some(imp) = self.innermost_enclosing_impl(dst) else {
            return Vec::new();
        };
        let Some(tr) = imp.impl_trait.as_deref() else {
            return Vec::new();
        };
        if let Some(direct_impl) = self.method_ifaces.get(&imp.hash) {
            if !direct_impl.is_empty() {
                return direct_impl.clone();
            }
        }
        let clean_tr = clean_type_head(tr);
        self.trait_by_name
            .get(clean_tr)
            .cloned()
            .unwrap_or_default()
    }
}

fn clean_type_head(raw: &str) -> &str {
    raw.split('<')
        .next()
        .unwrap_or(raw)
        .rsplit("::")
        .next()
        .unwrap_or(raw)
        .trim()
}

fn edge_allowed_for_test_policy(
    index: &LintIndexData,
    src_node: &IndexedNode,
    dst_node: &IndexedNode,
    edge: &IndexedEdge,
    include_tests: bool,
) -> bool {
    if include_tests {
        return true;
    }
    !src_node.is_test
        && !dst_node.is_test
        && !index.is_test_location(&src_node.path, src_node.line)
        && !index.is_test_location(&dst_node.path, dst_node.line)
        && !index.is_test_location(&edge.path, edge.line)
}

fn external_matches_from_selector(
    index: &LintIndexData,
    from_sel: &ZoneSelector,
    arch: &ArchitectureConfig,
    path: &str,
    line: Option<usize>,
) -> bool {
    let lang = index.file_language(path);
    let nodes = index
        .nodes
        .as_ref()
        .zip(index.nodes_by_path.as_ref())
        .and_then(|(nodes, by_path)| {
            by_path
                .get(path)
                .map(|hashes| hashes.iter().filter_map(move |h| nodes.get(h)))
        });
    match nodes {
        Some(iter) => external_source_matches_selector(from_sel, arch, path, lang, line, iter),
        None => {
            external_source_matches_selector(from_sel, arch, path, lang, line, std::iter::empty())
        }
    }
}

struct GatedEdge<'a> {
    edge: &'a IndexedEdge,
    src: &'a IndexedNode,
    dst: &'a IndexedNode,
    in_scope: bool,
    test_free: bool,
    pair: usize,
}

/// Rule-independent edge facts computed once per run: resolved nodes, archive exclusion, scope, and test policy.
pub(super) struct ArchGraph<'a> {
    pub(super) dispatch: InterfaceDispatchIndex<'a>,
    edges: Vec<GatedEdge<'a>>,
    /// Distinct `(src_path, dst_path)` file pairs; each rule evaluates its path selectors once per pair, not per edge.
    pairs: Vec<(&'a str, &'a str)>,
}

impl<'a> ArchGraph<'a> {
    pub(super) fn build(index: &'a LintIndexData) -> Self {
        let nodes = index.nodes.as_ref().expect("nodes loaded");
        let edges = index.edges.as_deref().expect("edges loaded");
        let mut pair_ids: HashMap<(&str, &str), usize> = HashMap::new();
        let mut pairs = Vec::new();
        let gated = edges
            .iter()
            .filter_map(|edge| {
                let (src, dst) = (nodes.get(&edge.src_hash)?, nodes.get(&edge.dst_hash)?);
                if index.file_role(&src.path).is_archive()
                    || index.file_role(&dst.path).is_archive()
                {
                    return None;
                }
                let key = (src.path.as_str(), dst.path.as_str());
                let pair = *pair_ids.entry(key).or_insert_with(|| {
                    pairs.push(key);
                    pairs.len() - 1
                });
                Some(GatedEdge {
                    edge,
                    src,
                    dst,
                    in_scope: index.scope.in_scope(&edge.path) || index.scope.in_scope(&src.path),
                    test_free: edge_allowed_for_test_policy(index, src, dst, edge, false),
                    pair,
                })
            })
            .collect();
        Self {
            dispatch: InterfaceDispatchIndex::build(index),
            edges: gated,
            pairs,
        }
    }

    /// Edges admitted by `spec`, in index order, whose file pair passes `admits(src_path, dst_path)` (a necessary path
    /// condition; node predicates still run on the survivors).
    pub(super) fn rule_edges<'s>(
        &'s self,
        spec: &'s ArchRuleSpec,
        require_in_scope: bool,
        admits: impl Fn(&str, &str) -> bool,
    ) -> impl Iterator<Item = (&'a IndexedEdge, &'a IndexedNode, &'a IndexedNode)> + 's {
        let pair_ok: Vec<bool> = self.pairs.iter().map(|&(s, d)| admits(s, d)).collect();
        self.edges.iter().filter_map(move |g| {
            let admitted = pair_ok[g.pair]
                && edge_kind_and_confidence_match_rule(g.edge.kind, g.edge.confidence, spec)
                && (!require_in_scope || g.in_scope)
                && (spec.include_tests || g.test_free);
            admitted.then_some((g.edge, g.src, g.dst))
        })
    }
}

fn iter_rule_externals<'a>(
    index: &'a LintIndexData,
    arch: &'a ArchitectureConfig,
    spec: &'a ArchRuleSpec,
    from_sel: Option<&'a ZoneSelector>,
) -> impl Iterator<Item = &'a ExternalOccurrence> {
    let externals = index
        .external_occurrences
        .as_deref()
        .expect("externals loaded");
    externals.iter().filter(move |ext| {
        if index.file_role(&ext.path).is_archive() || !index.scope.in_scope(&ext.path) {
            return false;
        }
        if !spec.include_tests
            && ext.line.map_or_else(
                || index.is_file_test(&ext.path),
                |l| index.is_test_location(&ext.path, l),
            )
        {
            return false;
        }
        from_sel.is_none_or(|f| external_matches_from_selector(index, f, arch, &ext.path, ext.line))
    })
}

pub(super) fn is_permitted_interface_dispatch<F>(
    dispatch_idx: &InterfaceDispatchIndex<'_>,
    spec: &ArchRuleSpec,
    edge: &IndexedEdge,
    dst: &IndexedNode,
    mut iface_allowed: F,
) -> bool
where
    F: FnMut(&IndexedNode) -> bool,
{
    if !spec.edge_kinds.is_empty()
        || !spec.confidences.is_empty()
        || edge.kind != EdgeKind::PossibleCalls
    {
        return false;
    }
    let ifaces = dispatch_idx.dispatched_interfaces(dst);
    !ifaces.is_empty() && ifaces.iter().all(|iface| iface_allowed(iface))
}

fn interface_allowed_for_dependency(
    index: &LintIndexData,
    arch: &ArchitectureConfig,
    allow_only: bool,
    from_sel: &ZoneSelector,
    to_sel: &ZoneSelector,
    src_path: &str,
    iface: &IndexedNode,
) -> bool {
    let iface_lang = index.file_language(&iface.path);
    if allow_only {
        iface.path == src_path
            || selector_matches_node(from_sel, iface, &arch.zones, iface_lang)
            || selector_matches_node(to_sel, iface, &arch.zones, iface_lang)
    } else {
        !selector_matches_node(to_sel, iface, &arch.zones, iface_lang)
    }
}

pub(super) fn eval_dependency_rule(
    index: &LintIndexData,
    arch: &ArchitectureConfig,
    graph: &ArchGraph<'_>,
    loaded: &LoadedRule,
    allow_only: bool,
    violations: &mut Vec<LintViolation>,
) {
    let spec = &loaded.spec;
    let (Some(from_sel), Some(to_sel)) = (&spec.from, &spec.to) else {
        return;
    };
    let check_internal = allow_only || selector_has_internal_criteria(to_sel);
    if check_internal {
        let (from_m, to_m) = (
            PathMembership::for_selector(from_sel, &arch.zones),
            PathMembership::for_selector(to_sel, &arch.zones),
        );
        // allow-only violations need only a matching source; forbid violations need both ends in their selectors.
        let admits = |s: &str, d: &str| from_m.admits(s) && (allow_only || to_m.admits(d));
        for (edge, src, dst) in graph.rule_edges(spec, true, admits) {
            if is_permitted_interface_dispatch(&graph.dispatch, spec, edge, dst, |iface| {
                interface_allowed_for_dependency(
                    index, arch, allow_only, from_sel, to_sel, &src.path, iface,
                )
            }) {
                continue;
            }
            if let Some(msg) = check_dependency_edge_violation(
                arch,
                spec,
                allow_only,
                src,
                index.file_language(&src.path),
                dst,
                index.file_language(&dst.path),
            ) {
                push_edge_violation(violations, loaded, edge, dst, msg);
            }
        }
    }

    if to_sel.external_symbols.is_empty() {
        return;
    }
    for ext in iter_rule_externals(index, arch, spec, Some(from_sel)) {
        if let Some((msg, display)) = check_external_rule_violation(spec, allow_only, false, ext) {
            push_ext_violation(violations, loaded, ext, msg, display);
        }
    }
}

pub(super) fn eval_single_owner(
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

    let owners = PathMembership::for_globs(&spec.owner_paths);
    if selector_has_internal_criteria(to_sel) {
        let from_m = spec
            .from
            .as_ref()
            .map(|sel| PathMembership::for_selector(sel, &arch.zones));
        let to_m = PathMembership::for_selector(to_sel, &arch.zones);
        let admits = |s: &str, d: &str| {
            !owners.admits(s) && from_m.as_ref().is_none_or(|m| m.admits(s)) && to_m.admits(d)
        };
        for (edge, src, dst) in graph.rule_edges(spec, true, admits) {
            if let Some(msg) = check_single_owner_edge_violation(
                arch,
                spec,
                src,
                index.file_language(&src.path),
                dst,
                index.file_language(&dst.path),
            ) {
                push_edge_violation(violations, loaded, edge, dst, msg);
            }
        }
    }

    if !to_sel.external_symbols.is_empty() {
        for ext in iter_rule_externals(index, arch, spec, spec.from.as_ref()) {
            if let Some((msg, display)) = check_external_rule_violation(spec, false, true, ext) {
                push_ext_violation(violations, loaded, ext, msg, display);
            }
        }
    }
}
