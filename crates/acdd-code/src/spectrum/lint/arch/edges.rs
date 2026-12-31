//! Dependency, single-owner, and external-symbol rule evaluation over indexed edges.

use super::membership::RuleSelectors;
use super::predicates::{
    check_dependency_edge_violation, check_external_rule_violation,
    check_single_owner_edge_violation, external_source_matches_selector,
};
use crate::lint_contract::{ArchRuleSpec, ArchitectureConfig};
use crate::models::details::NodeDetailKey;
use crate::models::tags::{EdgeConfidence, EdgeKind, NodeKind};
use crate::semantic::types::primitives::TypeExpr;
use crate::spectrum::lint::catalog::membership::SelectorPaths;
use crate::spectrum::lint::catalog::rules::{
    edge_kind_and_confidence_match_rule, push_arch_violation, selector_has_internal_criteria,
    LoadedRule,
};
use crate::spectrum::lint::types::{
    ExternalOccurrence, IndexedEdge, IndexedNode, LintIndexData, LintViolation,
};
use std::collections::{BTreeSet, HashMap, HashSet};

pub(crate) fn push_edge_violation(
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

pub(crate) struct InterfaceDispatchIndex<'a> {
    method_ifaces: HashMap<i64, Vec<&'a IndexedNode>>,
    enclosing_impl: HashMap<i64, &'a IndexedNode>,
    impls_by_path: HashMap<&'a str, Vec<&'a IndexedNode>>,
    trait_by_name: HashMap<&'a str, Vec<&'a IndexedNode>>,
    /// Companion `Calls` target nodes keyed by `(src_hash, line)` for structural dispatch.
    calls_by_site: HashMap<(i64, usize), Vec<&'a IndexedNode>>,
    /// Enclosing class/contract container mapped by `Contains` edge target hash.
    enclosing_container: HashMap<i64, &'a IndexedNode>,
}

impl<'a> InterfaceDispatchIndex<'a> {
    pub(crate) fn build(index: &'a LintIndexData) -> Self {
        let nodes = index.nodes.as_ref().expect("nodes loaded");
        let edges = index.edges.as_deref().expect("edges loaded");
        let mut this = Self {
            method_ifaces: HashMap::new(),
            enclosing_impl: HashMap::new(),
            impls_by_path: HashMap::new(),
            trait_by_name: HashMap::new(),
            calls_by_site: HashMap::new(),
            enclosing_container: HashMap::new(),
        };
        for edge in edges {
            this.record_edge(nodes, edge);
        }
        for node in nodes.values() {
            if crate::spectrum::traversal::callable_roles::is_contract_container_kind(
                node.kind.as_str(),
            ) {
                this.trait_by_name
                    .entry(node.name.as_str())
                    .or_default()
                    .push(node);
            } else if node.kind == NodeKind::Impl {
                this.impls_by_path
                    .entry(node.path.as_str())
                    .or_default()
                    .push(node);
            }
        }
        this
    }

    fn record_edge(&mut self, nodes: &'a HashMap<i64, IndexedNode>, edge: &IndexedEdge) {
        match edge.kind {
            EdgeKind::Implements | EdgeKind::Overrides | EdgeKind::Inherits => {
                if let Some(dst) = nodes.get(&edge.dst_hash) {
                    self.method_ifaces
                        .entry(edge.src_hash)
                        .or_default()
                        .push(dst);
                }
            }
            EdgeKind::Contains => {
                let Some(src) = nodes.get(&edge.src_hash) else {
                    return;
                };
                if src.kind == NodeKind::Impl {
                    self.enclosing_impl.insert(edge.dst_hash, src);
                } else if crate::spectrum::traversal::callable_roles::is_contract_container_kind(
                    src.kind.as_str(),
                ) || src.kind == NodeKind::Class
                {
                    self.enclosing_container.insert(edge.dst_hash, src);
                }
            }
            EdgeKind::Calls if edge.is_confident() => {
                if let Some(dst) = nodes.get(&edge.dst_hash) {
                    self.calls_by_site
                        .entry((edge.src_hash, edge.line))
                        .or_default()
                        .push(dst);
                }
            }
            _ => {}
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

    fn site_contract_declarations(
        &self,
        edge: &IndexedEdge,
        dst: &'a IndexedNode,
    ) -> Vec<&'a IndexedNode> {
        let Some(calls) = self.calls_by_site.get(&(edge.src_hash, edge.line)) else {
            return Vec::new();
        };
        calls
            .iter()
            .copied()
            .filter(|decl| decl.hash != dst.hash && decl.name == dst.name)
            .filter_map(|decl| {
                let container = self.enclosing_container.get(&decl.hash).copied()?;
                let is_contract =
                    crate::spectrum::traversal::callable_roles::is_contract_container_kind(
                        container.kind.as_str(),
                    ) || (container.kind == NodeKind::Class
                        && decl.details_keys.contains(&NodeDetailKey::IsStub));
                is_contract.then_some(container)
            })
            .collect()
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
    saw_true: bool,
}

/// Occurrence-backed `in_loop` index built directly from `edge_occurrences.in_loop` and `resolution_coverage.in_loop`.
pub(crate) struct InLoopIndex {
    edge_state: HashMap<(i64, i64), LoopEdgeState>,
}

impl InLoopIndex {
    /// Build `in_loop` edge state directly from preloaded `index.call_occurrences`.
    pub(crate) fn load(index: &LintIndexData) -> Self {
        let nodes = index.nodes.as_ref().expect("nodes loaded");
        let occurrences = index
            .call_occurrences
            .as_ref()
            .expect("call_occurrences loaded");
        let mut edge_state: HashMap<(i64, i64), LoopEdgeState> = HashMap::new();
        for (&(src_hash, dst_hash), spots) in occurrences {
            let Some(src) = nodes.get(&src_hash) else {
                continue;
            };
            let state = edge_state.entry((src_hash, dst_hash)).or_default();
            for (path, line, in_loop) in spots {
                if path != &src.path {
                    continue;
                }
                if *in_loop {
                    state.first_true_line.get_or_insert(*line);
                    state.saw_true = true;
                } else {
                    state.first_false_line.get_or_insert(*line);
                }
            }
        }
        Self { edge_state }
    }

    pub(crate) fn matches_edge(&self, src_hash: i64, dst_hash: i64, wanted: bool) -> Option<usize> {
        let state = self.edge_state.get(&(src_hash, dst_hash))?;
        if wanted {
            state.first_true_line
        } else if !state.saw_true {
            state.first_false_line
        } else {
            None
        }
    }

    /// Whether the edge has no recorded call occurrence in the caller's file.
    pub(crate) fn has_unknown_site(&self, src_hash: i64, dst_hash: i64) -> bool {
        self.edge_state
            .get(&(src_hash, dst_hash))
            .is_none_or(|state| state.first_true_line.is_none() && state.first_false_line.is_none())
    }

    fn matches_external(index: &LintIndexData, ext: &ExternalOccurrence, wanted: bool) -> bool {
        Self::external_caller(index, ext, Some(wanted)).is_some()
    }

    /// The innermost callable enclosing `ext`, when its persisted `in_loop` flag equals `wanted` (`None` admits any).
    pub(crate) fn external_caller<'i>(
        index: &'i LintIndexData,
        ext: &ExternalOccurrence,
        wanted: Option<bool>,
    ) -> Option<&'i IndexedNode> {
        if let Some(w) = wanted {
            if ext.in_loop != Some(w) {
                return None;
            }
        }
        let line = ext.line?;
        let (nodes, by_path) = (index.nodes.as_ref()?, index.nodes_by_path.as_ref()?);
        (by_path.get(&ext.path)?.iter())
            .filter_map(|h| nodes.get(h))
            .filter(|n| n.is_callable() && line >= n.line && line <= n.end_line)
            .min_by_key(|n| n.end_line.saturating_sub(n.line))
    }
}

/// Rule-independent edge and external-occurrence facts computed once per run: resolved nodes, archive exclusion,
/// scope, and test policy.
pub(crate) struct ArchGraph<'a> {
    pub(crate) dispatch: InterfaceDispatchIndex<'a>,
    edges: Vec<GatedEdge<'a>>,
    /// Distinct `(src_path, dst_path)` file pairs; each rule evaluates its path selectors once per pair, not per edge.
    pairs: Vec<(&'a str, &'a str)>,
    /// In-scope, non-archive external occurrences with whether they lie outside test code.
    externals: Vec<(&'a ExternalOccurrence, bool)>,
    /// Optional `in_loop` index loaded only when at least one rule sets `in_loop`.
    in_loop: Option<InLoopIndex>,
    /// Optional preloaded runtime import edges `(src_hash, dst_hash)` for default `forbid_cycles`.
    runtime_imports: Option<HashSet<(i64, i64)>>,
    /// Direct outgoing edges by source node hash (for 1-hop loop dependency checks).
    outgoing_by_src: HashMap<i64, Vec<(&'a IndexedEdge, &'a IndexedNode)>>,
}

impl<'a> ArchGraph<'a> {
    pub(crate) fn build(
        index: &'a LintIndexData,
        in_loop: Option<InLoopIndex>,
        runtime_imports: Option<HashSet<(i64, i64)>>,
    ) -> Self {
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
            runtime_imports,
            outgoing_by_src,
        }
    }

    pub(crate) fn is_runtime_import(&self, src_hash: i64, dst_hash: i64) -> bool {
        self.runtime_imports
            .as_ref()
            .is_none_or(|set| set.contains(&(src_hash, dst_hash)))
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
    pub(crate) fn rule_edges<'s>(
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
                graph.in_loop.is_some() && InLoopIndex::matches_external(index, ext, wanted)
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

pub(crate) fn is_permitted_interface_dispatch<F>(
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
    if !ifaces.is_empty() && ifaces.iter().all(|iface| iface_allowed(iface)) {
        return true;
    }
    if edge.confidence != EdgeConfidence::Possible {
        return false;
    }
    let companions = dispatch_idx.site_contract_declarations(edge, dst);
    !companions.is_empty() && companions.iter().all(|iface| iface_allowed(iface))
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

pub(crate) fn eval_dependency_rule(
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

pub(crate) fn eval_single_owner(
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

pub(crate) fn eval_table_single_writer(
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
    use crate::models::tags::EdgeConfidence;
    use crate::spectrum::lint::types::LintScope;
    use rusqlite::Connection;

    #[test]
    fn in_loop_sites_fail_closed_on_ambiguous_unrecorded_and_truncated() {
        let mut edge_state = HashMap::new();
        edge_state.insert(
            (1, 2),
            LoopEdgeState {
                first_true_line: Some(10),
                first_false_line: Some(4),
                saw_true: true,
            },
        );
        edge_state.insert(
            (1, 3),
            LoopEdgeState {
                first_true_line: None,
                first_false_line: Some(6),
                saw_true: false,
            },
        );
        let idx = InLoopIndex { edge_state };
        assert_eq!(idx.matches_edge(1, 2, true), Some(10));
        assert_eq!(idx.matches_edge(1, 2, false), None);
        assert_eq!(idx.matches_edge(1, 3, false), Some(6));
        assert!(idx.has_unknown_site(1, 99));
        assert!(!idx.has_unknown_site(1, 2));
    }

    #[test]
    fn table_single_writer_names_all_writers() {
        let conn = Connection::open_in_memory().unwrap();
        crate::store::schema::initialize_code_map_schema(&conn).unwrap();
        let node = |hash, path: &str, kind: &str, name: &str| IndexedNode {
            hash,
            id: name.into(),
            kind: NodeKind::parse(kind).unwrap(),
            name: name.into(),
            qualname: format!("{path}.{name}"),
            path: path.into(),
            line: 1,
            end_line: 2,
            is_test: false,
            explicit_is_public: Some(true),
            language: Some(crate::models::tags::LanguageId::Rust),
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
        let graph = ArchGraph::build(&index, None, None);
        let mut violations = Vec::new();
        eval_table_single_writer(&index, &arch, &graph, &loaded, &mut violations);
        assert_eq!(violations.len(), 1);
        assert!(violations[0].message.contains("src/owner.rs"));
        assert!(violations[0].message.contains("src/rogue.rs"));
    }

    #[test]
    fn structural_interface_dispatch_matrix() {
        struct Case {
            name: &'static str,
            lang: &'static str,
            iface_kind: &'static str,
            iface_path: &'static str,
            decl_is_stub: bool,
            edge_confidence: EdgeConfidence,
            /// Companion `Calls` target node hashes at `(caller, line=10)`.
            companion_calls: &'static [(i64, usize)],
            /// Whether `PossibleCalls` to `services/impl` should be flagged by `forbid_dependency`.
            expect_forbid_hit: bool,
            /// Whether `PossibleCalls` to `services/impl` should be flagged by `allow_only_dependencies`.
            expect_allow_only_hit: bool,
        }
        let cases = [
            Case {
                name: "python_protocol_in_core_structural_impl_in_services",
                lang: "python",
                iface_kind: "class",
                iface_path: "core/proto.py",
                decl_is_stub: true,
                edge_confidence: EdgeConfidence::Possible,
                companion_calls: &[(20, 10)],
                expect_forbid_hit: false,
                expect_allow_only_hit: false,
            },
            Case {
                name: "python_protocol_in_forbidden_services_still_flagged",
                lang: "python",
                iface_kind: "class",
                iface_path: "services/proto.py",
                decl_is_stub: true,
                edge_confidence: EdgeConfidence::Possible,
                companion_calls: &[(20, 10)],
                expect_forbid_hit: true,
                expect_allow_only_hit: true,
            },
            Case {
                name: "ts_interface_in_core_structural_impl_in_services",
                lang: "typescript",
                iface_kind: "interface",
                iface_path: "core/proto.ts",
                decl_is_stub: false,
                edge_confidence: EdgeConfidence::Possible,
                companion_calls: &[(20, 10)],
                expect_forbid_hit: false,
                expect_allow_only_hit: false,
            },
            Case {
                name: "value_position_callback_without_companion_call_flagged",
                lang: "python",
                iface_kind: "class",
                iface_path: "core/proto.py",
                decl_is_stub: true,
                edge_confidence: EdgeConfidence::Possible,
                companion_calls: &[],
                expect_forbid_hit: true,
                expect_allow_only_hit: true,
            },
            Case {
                name: "same_line_allowed_and_forbidden_protocol_fails_closed",
                lang: "python",
                iface_kind: "class",
                iface_path: "core/proto.py",
                decl_is_stub: true,
                edge_confidence: EdgeConfidence::Possible,
                companion_calls: &[(20, 10), (40, 10)],
                expect_forbid_hit: true,
                expect_allow_only_hit: true,
            },
            Case {
                name: "reg_set_callback_concrete_class_inferred_flagged",
                lang: "python",
                iface_kind: "class",
                iface_path: "core/registry.py",
                decl_is_stub: false,
                edge_confidence: EdgeConfidence::Inferred,
                companion_calls: &[(20, 10)],
                expect_forbid_hit: true,
                expect_allow_only_hit: true,
            },
            Case {
                name: "reg_set_union_call_concrete_class_possible_flagged",
                lang: "python",
                iface_kind: "class",
                iface_path: "core/registry.py",
                decl_is_stub: false,
                edge_confidence: EdgeConfidence::Possible,
                companion_calls: &[(20, 10)],
                expect_forbid_hit: true,
                expect_allow_only_hit: true,
            },
            Case {
                name: "sink_set_protocol_callback_inferred_flagged",
                lang: "python",
                iface_kind: "class",
                iface_path: "core/sink.py",
                decl_is_stub: true,
                edge_confidence: EdgeConfidence::Inferred,
                companion_calls: &[(20, 10)],
                expect_forbid_hit: true,
                expect_allow_only_hit: true,
            },
        ];
        let arch: ArchitectureConfig = serde_yaml::from_str(
            r#"
zones:
  core: ["core/**"]
  services: ["services/**"]
rules:
  - id: FORBID-SVC
    kind: forbid_dependency
    from: { zones: [core] }
    to: { zones: [services] }
  - id: ALLOW-CORE
    kind: allow_only_dependencies
    from: { zones: [core] }
    to: { zones: [core] }
"#,
        )
        .unwrap();
        let make_node = |hash, path: &str, kind: &str, name: &str, lang: &str| IndexedNode {
            hash,
            id: name.into(),
            kind: NodeKind::parse(kind).unwrap(),
            name: name.into(),
            qualname: format!("{path}.{name}"),
            path: path.into(),
            line: 1,
            end_line: 10,
            is_test: false,
            explicit_is_public: Some(true),
            language: crate::models::tags::LanguageId::parse(lang),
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
        let make_edge = |src_hash, dst_hash, kind, path: &str, line, confidence| IndexedEdge {
            src_hash,
            dst_hash,
            kind,
            path: path.into(),
            line,
            confidence,
            occurrence_count: 1,
        };
        for case in cases {
            let conn = Connection::open_in_memory().unwrap();
            crate::store::schema::initialize_code_map_schema(&conn).unwrap();
            let scope = LintScope::from_request(&conn, None, None).unwrap();
            let mut index = LintIndexData::load_base(&conn, scope).unwrap();
            let mut decl_node = make_node(20, case.iface_path, "method", "set", case.lang);
            if case.decl_is_stub {
                decl_node.details_keys.push(NodeDetailKey::IsStub);
            }
            let mut bad_decl_node = make_node(40, "services/bad.py", "method", "set", case.lang);
            bad_decl_node.details_keys.push(NodeDetailKey::IsStub);
            index.nodes = Some(HashMap::from([
                (
                    1,
                    make_node(1, "core/caller.py", "function", "run", case.lang),
                ),
                (
                    10,
                    make_node(
                        10,
                        case.iface_path,
                        case.iface_kind,
                        "CacheProto",
                        case.lang,
                    ),
                ),
                (20, decl_node),
                (
                    30,
                    make_node(30, "services/impl.py", "class", "InMemoryCache", case.lang),
                ),
                (
                    31,
                    make_node(31, "services/impl.py", "method", "set", case.lang),
                ),
                (
                    39,
                    make_node(39, "services/bad.py", "class", "ForbiddenProto", case.lang),
                ),
                (40, bad_decl_node),
            ]));
            let mut edges = vec![
                make_edge(
                    10,
                    20,
                    EdgeKind::Contains,
                    case.iface_path,
                    1,
                    EdgeConfidence::Exact,
                ),
                make_edge(
                    30,
                    31,
                    EdgeKind::Contains,
                    "services/impl.py",
                    1,
                    EdgeConfidence::Exact,
                ),
                make_edge(
                    39,
                    40,
                    EdgeKind::Contains,
                    "services/bad.py",
                    1,
                    EdgeConfidence::Exact,
                ),
                make_edge(
                    1,
                    31,
                    EdgeKind::PossibleCalls,
                    "core/caller.py",
                    10,
                    case.edge_confidence,
                ),
            ];
            for &(dst, line) in case.companion_calls {
                edges.push(make_edge(
                    1,
                    dst,
                    EdgeKind::Calls,
                    "core/caller.py",
                    line,
                    EdgeConfidence::Inferred,
                ));
            }
            index.edges = Some(edges);
            let graph = ArchGraph::build(&index, None, None);
            for (rule_idx, allow_only, expected) in [
                (0, false, case.expect_forbid_hit),
                (1, true, case.expect_allow_only_hit),
            ] {
                let loaded = LoadedRule {
                    rule_id: acdd_core::contracts::ids::RuleId::new(
                        arch.rules[rule_idx].id.as_str(),
                    )
                    .unwrap(),
                    spec: arch.rules[rule_idx].clone(),
                    source: None,
                };
                let mut violations = Vec::new();
                eval_dependency_rule(&index, &arch, &graph, &loaded, allow_only, &mut violations);
                let hit_svc = violations
                    .iter()
                    .any(|v| v.target.as_deref() == Some("services/impl.py"));
                assert_eq!(
                    hit_svc, expected,
                    "case={} allow_only={} violations={violations:?}",
                    case.name, allow_only
                );
            }
        }
    }
}
