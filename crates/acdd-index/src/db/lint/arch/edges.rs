//! Dependency, single-owner, and external-symbol rule evaluation over indexed edges.

use super::membership::RuleSelectors;
use super::predicates::{
    check_dependency_edge_violation, check_external_rule_violation,
    check_single_owner_edge_violation, external_source_matches_selector,
};
use crate::db::lint::catalog::membership::SelectorPaths;
use crate::db::lint::catalog::rules::{
    edge_kind_and_confidence_match_rule, push_arch_violation, selector_has_internal_criteria,
    LoadedRule,
};
use crate::db::lint::types::{
    CallSiteFacts, ExternalOccurrence, IndexedEdge, IndexedNode, LintIndexData, LintViolation,
};
use crate::models::tags::{EdgeKind, NodeKind};
use crate::semantic::types::primitives::TypeExpr;
use acdd_lint::{ArchRuleSpec, ArchitectureConfig};
use rusqlite::Connection;
use std::collections::{BTreeSet, HashMap};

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
        let Some(TypeExpr::Path { segments, .. }) = imp.impl_trait.as_ref().map(|t| &t.expr) else {
            return Vec::new();
        };
        if let Some(direct_impl) = self.method_ifaces.get(&imp.hash) {
            if !direct_impl.is_empty() {
                return direct_impl.clone();
            }
        }
        segments
            .last()
            .and_then(|name| self.trait_by_name.get(name.as_str()))
            .cloned()
            .unwrap_or_default()
    }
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
    from: &SelectorPaths<'_>,
    ext: &ExternalOccurrence,
) -> bool {
    let (path, line) = (ext.path.as_str(), ext.line);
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
        Some(iter) => external_source_matches_selector(from, path, lang, line, iter),
        None => external_source_matches_selector(from, path, lang, line, std::iter::empty()),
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

#[derive(Default)]
struct LoopEdgeState {
    first_true_line: Option<usize>,
    first_false_line: Option<usize>,
    saw_unknown_or_true: bool,
    /// An occurrence whose call site is ambiguous, unrecorded, or truncated: whether it lies in a loop is unknown.
    saw_unknown: bool,
}

/// ADR 0017 site/occurrence join resolving `in_loop` for call edges and external calls.
pub(super) struct InLoopIndex<'a> {
    call_sites_by_node: &'a HashMap<i64, CallSiteFacts>,
    edge_state: HashMap<(i64, i64), LoopEdgeState>,
}

impl<'a> InLoopIndex<'a> {
    /// Join preloaded `index.call_occurrences` against persisted call-site facts (fail-closed on decode errors).
    pub(super) fn load(conn: &Connection, index: &'a LintIndexData) -> anyhow::Result<Self> {
        let nodes = index.nodes.as_ref().expect("nodes loaded");
        let occurrences = index
            .call_occurrences
            .as_ref()
            .expect("call_occurrences loaded");
        let call_sites_by_node = &index.local_facts(conn)?.call_sites;
        let mut edge_state: HashMap<(i64, i64), LoopEdgeState> = HashMap::new();
        for (&(src_hash, dst_hash), spots) in occurrences {
            let (Some(src), Some(dst)) = (nodes.get(&src_hash), nodes.get(&dst_hash)) else {
                continue;
            };
            let state = edge_state.entry((src_hash, dst_hash)).or_default();
            for (path, line) in spots {
                if path != &src.path {
                    continue;
                }
                let site_loop = call_sites_by_node
                    .get(&src_hash)
                    .and_then(|info| info.unique_site(*line, &dst.name))
                    .map(|site| site.in_loop);
                match site_loop {
                    Some(true) => {
                        state.first_true_line.get_or_insert(*line);
                        state.saw_unknown_or_true = true;
                    }
                    Some(false) => {
                        state.first_false_line.get_or_insert(*line);
                    }
                    None => {
                        state.saw_unknown_or_true = true;
                        state.saw_unknown = true;
                    }
                }
            }
        }
        Ok(Self {
            call_sites_by_node,
            edge_state,
        })
    }

    pub(super) fn matches_edge(&self, src_hash: i64, dst_hash: i64, wanted: bool) -> Option<usize> {
        let state = self.edge_state.get(&(src_hash, dst_hash))?;
        if wanted {
            state.first_true_line
        } else if !state.saw_unknown_or_true {
            state.first_false_line
        } else {
            None
        }
    }

    /// Whether some call site of the edge has an unknown `in_loop` (ambiguous, unrecorded, or truncated).
    pub(super) fn has_unknown_site(&self, src_hash: i64, dst_hash: i64) -> bool {
        (self.edge_state.get(&(src_hash, dst_hash))).is_some_and(|state| state.saw_unknown)
    }

    fn matches_external(
        &self,
        index: &LintIndexData,
        ext: &ExternalOccurrence,
        wanted: bool,
    ) -> bool {
        self.external_caller(index, ext, Some(wanted)).is_some()
    }

    /// The innermost callable with call-site facts that encloses `ext`, when its recorded call site's `in_loop` equals
    /// `wanted` (`None` admits any site).
    pub(super) fn external_caller<'i>(
        &self,
        index: &'i LintIndexData,
        ext: &ExternalOccurrence,
        wanted: Option<bool>,
    ) -> Option<&'i IndexedNode> {
        let line = ext.line?;
        let callee = acdd_lint::normalize_external_symbol_segments(ext.display_symbol())
            .into_iter()
            .last()?;
        let (nodes, by_path) = (index.nodes.as_ref()?, index.nodes_by_path.as_ref()?);
        let caller = (by_path.get(&ext.path)?.iter())
            .filter_map(|h| nodes.get(h))
            .filter(|n| {
                line >= n.line
                    && line <= n.end_line
                    && self.call_sites_by_node.contains_key(&n.hash)
            })
            .min_by_key(|n| n.end_line.saturating_sub(n.line))?;
        let site = self
            .call_sites_by_node
            .get(&caller.hash)?
            .unique_site(line, callee);
        let admitted = wanted.is_none_or(|w| site.is_some_and(|s| s.in_loop == w));
        admitted.then_some(caller)
    }
}

/// Rule-independent edge and external-occurrence facts computed once per run: resolved nodes, archive exclusion,
/// scope, and test policy.
pub(super) struct ArchGraph<'a> {
    pub(super) dispatch: InterfaceDispatchIndex<'a>,
    edges: Vec<GatedEdge<'a>>,
    /// Distinct `(src_path, dst_path)` file pairs; each rule evaluates its path selectors once per pair, not per edge.
    pairs: Vec<(&'a str, &'a str)>,
    /// In-scope, non-archive external occurrences with whether they lie outside test code.
    externals: Vec<(&'a ExternalOccurrence, bool)>,
    /// Optional ADR 0017 `in_loop` index loaded only when at least one rule sets `in_loop`.
    in_loop: Option<InLoopIndex<'a>>,
    /// Direct outgoing edges by source node hash (for 1-hop loop dependency checks).
    outgoing_by_src: HashMap<i64, Vec<(&'a IndexedEdge, &'a IndexedNode)>>,
}

impl<'a> ArchGraph<'a> {
    pub(super) fn build(index: &'a LintIndexData, in_loop: Option<InLoopIndex<'a>>) -> Self {
        let nodes = index.nodes.as_ref().expect("nodes loaded");
        let edges = index.edges.as_deref().expect("edges loaded");
        let mut pair_ids: HashMap<(&str, &str), usize> = HashMap::new();
        let mut pairs = Vec::new();
        let mut outgoing_by_src: HashMap<i64, Vec<(&'a IndexedEdge, &'a IndexedNode)>> =
            HashMap::new();
        let gated = edges
            .iter()
            .filter_map(|edge| {
                let (src, dst) = (nodes.get(&edge.src_hash)?, nodes.get(&edge.dst_hash)?);
                if index.file_role(&src.path).is_archive()
                    || index.file_role(&dst.path).is_archive()
                {
                    return None;
                }
                if in_loop.is_some()
                    && matches!(
                        edge.kind,
                        EdgeKind::Calls | EdgeKind::PossibleCalls | EdgeKind::Imports
                    )
                {
                    outgoing_by_src
                        .entry(src.hash)
                        .or_default()
                        .push((edge, dst));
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
        let externals = (index.external_occurrences.iter().flatten())
            .filter(|ext| {
                !index.file_role(&ext.path).is_archive() && index.scope.in_scope(&ext.path)
            })
            .map(|ext| {
                let in_tests = ext.line.map_or_else(
                    || index.is_file_test(&ext.path),
                    |l| index.is_test_location(&ext.path, l),
                );
                (ext, !in_tests)
            })
            .collect();
        Self {
            dispatch: InterfaceDispatchIndex::build(index),
            edges: gated,
            pairs,
            externals,
            in_loop,
            outgoing_by_src,
        }
    }

    /// External occurrences admitted by `spec`'s test policy, in index order.
    fn rule_externals<'s>(
        &'s self,
        spec: &'s ArchRuleSpec,
    ) -> impl Iterator<Item = &'a ExternalOccurrence> + 's {
        (self.externals.iter())
            .filter(|(_, test_free)| spec.include_tests || *test_free)
            .map(|&(ext, _)| ext)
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

/// Reports `spec`'s external-symbol violations among the occurrences its `from` selector admits.
fn eval_rule_externals(
    index: &LintIndexData,
    graph: &ArchGraph<'_>,
    loaded: &LoadedRule,
    sels: &RuleSelectors<'_>,
    (allow_only, single_owner): (bool, bool),
    violations: &mut Vec<LintViolation>,
) {
    let spec = &loaded.spec;
    let admitted = graph.rule_externals(spec).filter(|ext| {
        (sels.from.as_ref()).is_none_or(|from| external_matches_from_selector(index, from, ext))
            && spec.in_loop.is_none_or(|wanted| {
                graph
                    .in_loop
                    .as_ref()
                    .is_some_and(|il| il.matches_external(index, ext, wanted))
            })
    });
    for ext in admitted {
        if let Some((msg, display)) =
            check_external_rule_violation(spec, sels, allow_only, single_owner, ext)
        {
            push_ext_violation(violations, loaded, ext, msg, display);
        }
    }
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
    allow_only: bool,
    (from, to): (&SelectorPaths<'_>, &SelectorPaths<'_>),
    src_path: &str,
    iface: &IndexedNode,
) -> bool {
    let iface_lang = index.file_language(&iface.path);
    if allow_only {
        iface.path == src_path
            || from.matches_node(iface, iface_lang)
            || to.matches_node(iface, iface_lang)
    } else {
        !to.matches_node(iface, iface_lang)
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
    let sels = RuleSelectors::new(spec, &arch.zones);
    let (Some(from), Some(to)) = (&sels.from, &sels.to) else {
        return;
    };
    if allow_only || selector_has_internal_criteria(to.selector) {
        let check_one_hop =
            !allow_only && spec.in_loop == Some(true) && spec.depth.is_some_and(|d| d >= 2);
        // allow-only violations need only a matching source; forbid violations need both ends in their selectors (or 1-hop when depth >= 2).
        let admits = |s: &str, d: &str| {
            from.paths.admits(s) && (allow_only || check_one_hop || to.paths.admits(d))
        };
        for (edge, src, dst) in graph.rule_edges(spec, true, admits) {
            eval_dependency_edge(
                index,
                graph,
                loaded,
                (&sels, from, to),
                (allow_only, check_one_hop),
                (edge, src, dst),
                violations,
            );
        }
    }
    if !to.selector.external_symbols.is_empty()
        || (allow_only && !spec.forbid_external_symbols.is_empty())
    {
        eval_rule_externals(index, graph, loaded, &sels, (allow_only, false), violations);
    }
}

fn eval_dependency_edge(
    index: &LintIndexData,
    graph: &ArchGraph<'_>,
    loaded: &LoadedRule,
    (sels, from, to): (&RuleSelectors<'_>, &SelectorPaths<'_>, &SelectorPaths<'_>),
    (allow_only, check_one_hop): (bool, bool),
    (edge, src, dst): (&IndexedEdge, &IndexedNode, &IndexedNode),
    violations: &mut Vec<LintViolation>,
) {
    let spec = &loaded.spec;
    let loop_line = match spec.in_loop {
        Some(wanted) => {
            let Some(line) = graph
                .in_loop
                .as_ref()
                .and_then(|il| il.matches_edge(src.hash, dst.hash, wanted))
            else {
                return;
            };
            Some(line)
        }
        None => None,
    };
    if is_permitted_interface_dispatch(&graph.dispatch, spec, edge, dst, |iface| {
        interface_allowed_for_dependency(index, allow_only, (from, to), &src.path, iface)
    }) {
        return;
    }
    if let Some(msg) = check_dependency_edge_violation(
        sels,
        allow_only,
        src,
        index.file_language(&src.path),
        dst,
        index.file_language(&dst.path),
    ) {
        let msg = if loop_line.is_some() {
            format!("{msg} (in loop)")
        } else {
            msg
        };
        push_arch_violation(
            violations,
            loaded,
            edge.path.clone(),
            Some(loop_line.unwrap_or(edge.line)),
            msg,
            Some(dst.qualname.clone()),
            Some(dst.path.clone()),
        );
    } else if check_one_hop {
        let first = violations.len();
        check_one_hop_loop_violation(
            index,
            graph,
            loaded,
            (sels, from, to),
            (edge, src, dst),
            loop_line.unwrap_or(edge.line),
            violations,
        );
        for v in &mut violations[first..] {
            v.via = Some(dst.qualname.clone());
        }
    }
}

fn check_one_hop_loop_violation(
    index: &LintIndexData,
    graph: &ArchGraph<'_>,
    loaded: &LoadedRule,
    (sels, from, to): (&RuleSelectors<'_>, &SelectorPaths<'_>, &SelectorPaths<'_>),
    (edge, src, mid): (&IndexedEdge, &IndexedNode, &IndexedNode),
    line: usize,
    violations: &mut Vec<LintViolation>,
) {
    if !from.matches_node(src, index.file_language(&src.path)) {
        return;
    }
    if let Some(hop_dst) = graph.outgoing_by_src.get(&mid.hash).and_then(|out| {
        out.iter()
            .map(|(_, d)| *d)
            .find(|d| to.matches_node(d, index.file_language(&d.path)))
    }) {
        push_arch_violation(
            violations,
            loaded,
            edge.path.clone(),
            Some(line),
            format!(
                "forbidden dependency in loop: '{}' calls '{}' which reaches '{}' ({} -> {} -> {})",
                src.qualname, mid.qualname, hop_dst.qualname, src.path, mid.path, hop_dst.path
            ),
            Some(hop_dst.qualname.clone()),
            Some(hop_dst.path.clone()),
        );
        return;
    }
    if !to.selector.external_symbols.is_empty() {
        let ext_hit = graph
            .rule_externals(&loaded.spec)
            .filter(|ext| {
                ext.path == mid.path && ext.line.is_some_and(|l| l >= mid.line && l <= mid.end_line)
            })
            .find_map(|ext| {
                check_external_rule_violation(&loaded.spec, sels, false, false, ext)
                    .map(|(_, display)| display)
            });
        if let Some(display) = ext_hit {
            push_arch_violation(
                violations,
                loaded,
                edge.path.clone(),
                Some(line),
                format!(
                    "forbidden dependency in loop: '{}' calls '{}' which reaches external '{}' ({} -> {})",
                    src.qualname, mid.qualname, display, src.path, mid.path
                ),
                Some(display),
                Some(mid.path.clone()),
            );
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
    let sels = RuleSelectors::new(spec, &arch.zones);
    let Some(to) = &sels.to else {
        return;
    };
    if selector_has_internal_criteria(to.selector) {
        let admits = |s: &str, d: &str| {
            !sels.owners.admits(s)
                && sels.from.as_ref().is_none_or(|m| m.paths.admits(s))
                && to.paths.admits(d)
        };
        for (edge, src, dst) in graph.rule_edges(spec, true, admits) {
            if let Some(msg) = check_single_owner_edge_violation(
                &sels,
                src,
                index.file_language(&src.path),
                dst,
                index.file_language(&dst.path),
            ) {
                push_edge_violation(violations, loaded, edge, dst, msg);
            }
        }
    }
    if !to.selector.external_symbols.is_empty() {
        eval_rule_externals(index, graph, loaded, &sels, (false, true), violations);
    }
}

type TableWriters<'a> = (&'a IndexedNode, Vec<(&'a IndexedEdge, &'a IndexedNode)>);

pub(super) fn eval_table_single_writer(
    index: &LintIndexData,
    arch: &ArchitectureConfig,
    graph: &ArchGraph<'_>,
    loaded: &LoadedRule,
    violations: &mut Vec<LintViolation>,
) {
    let spec = &loaded.spec;
    let sels = RuleSelectors::new(spec, &arch.zones);
    let Some(to) = &sels.to else {
        return;
    };
    let admits = |_: &str, d: &str| to.paths.admits(d);
    let mut by_table: HashMap<i64, TableWriters<'_>> = HashMap::new();
    for (edge, src, dst) in graph.rule_edges(spec, false, admits) {
        if !to.matches_node(dst, index.file_language(&dst.path)) {
            continue;
        }
        if let Some(from) = &sels.from {
            if !from.matches_node(src, index.file_language(&src.path)) {
                continue;
            }
        }
        by_table
            .entry(dst.hash)
            .or_insert_with(|| (dst, Vec::new()))
            .1
            .push((edge, src));
    }
    let mut tables: Vec<_> = by_table.into_values().collect();
    tables.sort_by(|(a, _), (b, _)| a.qualname.cmp(&b.qualname));
    for (table, writers) in tables {
        let all_writers: BTreeSet<&str> = writers.iter().map(|(_, s)| s.path.as_str()).collect();
        let writers_list = all_writers.iter().copied().collect::<Vec<_>>().join(", ");
        for (edge, src) in writers {
            if sels.owners.admits(&src.path) || !index.scope.in_scope(&src.path) {
                continue;
            }
            push_edge_violation(
                violations,
                loaded,
                edge,
                table,
                format!(
                    "table_single_writer violation: '{}' writes table '{}' outside owner_paths (writers: {writers_list})",
                    src.path, table.qualname
                ),
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::lint::types::LintScope;
    use crate::models::tags::EdgeConfidence;

    #[test]
    fn in_loop_sites_fail_closed_on_ambiguous_unrecorded_and_truncated() {
        use crate::ast::fingerprints::CallSite;
        use std::collections::HashSet;
        let site = |callee: &str, line, in_loop| CallSite {
            callee: callee.into(),
            line,
            args: vec![],
            keywords: vec![],
            in_loop,
        };
        let info = CallSiteFacts {
            truncated: false,
            unrecorded_lines: HashSet::from([3]),
            sites: vec![
                site("foo", 1, true),
                site("foo", 2, true),
                site("foo", 2, false),
                site("foo", 3, true),
            ],
        };
        assert_eq!(info.unique_site(1, "foo").map(|s| s.in_loop), Some(true));
        assert!(info.unique_site(2, "foo").is_none());
        assert!(info.unique_site(3, "foo").is_none());
        let trunc = CallSiteFacts {
            truncated: true,
            ..info
        };
        assert!(trunc.unique_site(1, "foo").is_none());
    }

    #[test]
    fn table_single_writer_names_all_writers() {
        let conn = Connection::open_in_memory().unwrap();
        crate::db::schema::initialize_code_map_schema(&conn).unwrap();
        let node = |hash, path: &str, kind: &str, name: &str| IndexedNode {
            hash,
            id: name.into(),
            kind: kind.into(),
            name: name.into(),
            qualname: format!("{path}.{name}"),
            path: path.into(),
            line: 1,
            end_line: 2,
            is_test: false,
            explicit_is_public: Some(true),
            language: "rust".into(),
            generated: false,
            decorators: vec![],
            pass_through_exempt: false,
            receiver_type: None,
            impl_trait: None,
            test_role: None,
            entrypoint: None,
            details_keys: vec![],
            field_type: None,
            params: vec![],
            param_types: vec![],
            return_type: None,
        };
        let edge = |src_hash, path: &str| IndexedEdge {
            src_hash,
            dst_hash: 3,
            kind: EdgeKind::MutatesTable,
            path: path.into(),
            line: 1,
            confidence: EdgeConfidence::Exact,
            occurrence_count: 1,
        };
        let scope = LintScope::from_request(&conn, None, None).unwrap();
        let mut index = LintIndexData::load_base(&conn, scope).unwrap();
        index.nodes = Some(HashMap::from([
            (1, node(1, "src/owner.rs", "function", "write_a")),
            (2, node(2, "src/rogue.rs", "function", "write_b")),
            (3, node(3, "src/schema.rs", "table", "runs")),
        ]));
        index.edges = Some(vec![edge(1, "src/owner.rs"), edge(2, "src/rogue.rs")]);
        let arch: ArchitectureConfig = serde_yaml::from_str(
            "rules:\n  - id: TSW\n    kind: table_single_writer\n    owner_paths: [\"src/owner.rs\"]\n    to: { paths: [\"src/schema.rs\"] }\n",
        )
        .unwrap();
        let loaded = LoadedRule {
            rule_id: acdd_core::contracts::ids::RuleId::new(arch.rules[0].id.as_str()).unwrap(),
            spec: arch.rules[0].clone(),
            source: None,
        };
        let graph = ArchGraph::build(&index, None);
        let mut violations = Vec::new();
        eval_table_single_writer(&index, &arch, &graph, &loaded, &mut violations);
        assert_eq!(violations.len(), 1);
        assert!(violations[0].message.contains("src/owner.rs"));
        assert!(violations[0].message.contains("src/rogue.rs"));
    }
}
