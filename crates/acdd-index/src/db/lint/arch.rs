use super::ast_pattern::eval_ast_patterns_batched;
use super::catalog::rules::{
    edge_kind_and_confidence_match_rule, push_arch_violation, selector_has_internal_criteria,
    selector_matches_file, selector_matches_node, LoadedRule,
};
use super::docs_lint::{evaluate_doc_integrity_rule, DocIntegrityFinding};
use super::types::{
    ArchSourceProvider, ExternalOccurrence, IndexedEdge, IndexedNode, LintIndexData, LintViolation,
};
use crate::db::source::VerifiedSourceCache;
use crate::db::traversal::cycles::kosaraju_cycle_sccs;
use crate::models::tags::EdgeKind;
use acdd_core::lint::{
    external_symbol_matches_prefix, ArchRuleKind, ArchRuleSpec, ArchitectureConfig, ZoneSelector,
};
use acdd_core::path_policy::glob_matches;
use anyhow::Result;
use petgraph::graphmap::DiGraphMap;
use rusqlite::Connection;
use std::collections::{BTreeMap, HashMap, HashSet};

pub(super) fn evaluate_arch_rules(
    conn: &Connection,
    index: &mut LintIndexData,
    arch: &ArchitectureConfig,
    rules: &[&LoadedRule],
    doc_findings: &[DocIntegrityFinding],
    sources: ArchSourceProvider<'_>,
    violations: &mut Vec<LintViolation>,
) -> Result<HashSet<(String, usize, String)>> {
    let mut doc_integrity_covered = HashSet::new();
    if rules.is_empty() {
        return Ok(doc_integrity_covered);
    }
    let needs_graph = rules.iter().any(|r| {
        matches!(
            r.spec.kind,
            ArchRuleKind::ForbidDependency
                | ArchRuleKind::AllowOnlyDependencies
                | ArchRuleKind::SingleOwner
                | ArchRuleKind::ForbidCycles
                | ArchRuleKind::BoundaryEntry
                | ArchRuleKind::MustImplement
        )
    });
    let needs_external = rules.iter().any(|r| {
        let to_ext = r
            .spec
            .to
            .as_ref()
            .is_some_and(|s| !s.external_symbols.is_empty());
        to_ext
            && matches!(
                r.spec.kind,
                ArchRuleKind::ForbidDependency
                    | ArchRuleKind::SingleOwner
                    | ArchRuleKind::AllowOnlyDependencies
            )
    });

    let needs_scoped_nodes = rules.iter().any(|r| {
        matches!(
            r.spec.kind,
            ArchRuleKind::DocIntegrity | ArchRuleKind::AstPattern
        ) && r
            .spec
            .from
            .as_ref()
            .is_some_and(ZoneSelector::has_node_scope)
    });
    if needs_graph || needs_scoped_nodes {
        index.ensure_nodes(conn)?;
    }
    if needs_graph {
        index.ensure_edges(conn)?;
    }
    if needs_external {
        index.ensure_external(conn)?;
    }
    let dispatch_idx = needs_graph.then(|| InterfaceDispatchIndex::build(index));

    let mut source_cache = VerifiedSourceCache::new();
    let mut ast_rules: Vec<&LoadedRule> = Vec::new();
    for &loaded in rules {
        let spec = &loaded.spec;
        match spec.kind {
            ArchRuleKind::ForbidDependency => eval_dependency_rule(
                index,
                arch,
                dispatch_idx.as_ref().expect("dispatch_idx built"),
                loaded,
                false,
                violations,
            ),
            ArchRuleKind::AllowOnlyDependencies => eval_dependency_rule(
                index,
                arch,
                dispatch_idx.as_ref().expect("dispatch_idx built"),
                loaded,
                true,
                violations,
            ),
            ArchRuleKind::SingleOwner => eval_single_owner(index, arch, loaded, violations),
            ArchRuleKind::ForbidCycles => eval_forbid_cycles(index, arch, loaded, violations),
            ArchRuleKind::BoundaryEntry => eval_boundary_entry(
                index,
                arch,
                dispatch_idx.as_ref().expect("dispatch_idx built"),
                loaded,
                violations,
            ),
            ArchRuleKind::MustImplement => eval_must_implement(index, arch, loaded, violations),
            ArchRuleKind::DocIntegrity => evaluate_doc_integrity_rule(
                index,
                loaded,
                &arch.zones,
                doc_findings,
                violations,
                &mut doc_integrity_covered,
            ),
            ArchRuleKind::AstPattern => ast_rules.push(loaded),
            ArchRuleKind::Builtin => {}
        }
    }
    eval_ast_patterns_batched(
        conn,
        index,
        arch,
        &ast_rules,
        sources,
        &mut source_cache,
        violations,
    )?;
    Ok(doc_integrity_covered)
}

fn push_edge_violation(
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

struct InterfaceDispatchIndex<'a> {
    method_ifaces: HashMap<i64, Vec<&'a IndexedNode>>,
    enclosing_impl: HashMap<i64, &'a IndexedNode>,
    impls_by_path: HashMap<&'a str, Vec<&'a IndexedNode>>,
    trait_by_name: HashMap<&'a str, Vec<&'a IndexedNode>>,
}

impl<'a> InterfaceDispatchIndex<'a> {
    fn build(index: &'a LintIndexData) -> Self {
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
                    if src.kind == "impl" {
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
            } else if node.kind == "impl" {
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

pub(super) fn external_source_matches_selector<'a>(
    from_sel: &ZoneSelector,
    arch: &ArchitectureConfig,
    path: &str,
    lang: Option<&str>,
    line: Option<usize>,
    nodes: impl IntoIterator<Item = &'a IndexedNode>,
) -> bool {
    if !selector_matches_file(from_sel, path, &arch.zones, lang) {
        return false;
    }
    if !from_sel.has_node_scope() {
        return true;
    }
    let line_num = line.unwrap_or(1);
    nodes.into_iter().any(|n| {
        (line.is_none() || (line_num >= n.line && line_num <= n.end_line))
            && selector_matches_node(from_sel, n, &arch.zones, lang)
    })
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

fn iter_rule_edges<'a>(
    index: &'a LintIndexData,
    spec: &'a ArchRuleSpec,
    require_in_scope: bool,
) -> impl Iterator<Item = (&'a IndexedEdge, &'a IndexedNode, &'a IndexedNode)> {
    let nodes = index.nodes.as_ref().expect("nodes loaded");
    let edges = index.edges.as_deref().expect("edges loaded");
    edges.iter().filter_map(move |edge| {
        if !edge_kind_and_confidence_match_rule(edge.kind, edge.confidence, spec) {
            return None;
        }
        let (src, dst) = (nodes.get(&edge.src_hash)?, nodes.get(&edge.dst_hash)?);
        if index.file_role(&src.path).is_archive() || index.file_role(&dst.path).is_archive() {
            return None;
        }
        if require_in_scope && !index.scope.in_scope(&edge.path) && !index.scope.in_scope(&src.path)
        {
            return None;
        }
        if !edge_allowed_for_test_policy(index, src, dst, edge, spec.include_tests) {
            return None;
        }
        Some((edge, src, dst))
    })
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

fn is_permitted_interface_dispatch<F>(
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

pub(super) fn check_dependency_edge_violation(
    arch: &ArchitectureConfig,
    spec: &ArchRuleSpec,
    allow_only: bool,
    src: &IndexedNode,
    src_lang: Option<&str>,
    dst: &IndexedNode,
    dst_lang: Option<&str>,
) -> Option<String> {
    let (Some(from_sel), Some(to_sel)) = (&spec.from, &spec.to) else {
        return None;
    };
    if !selector_matches_node(from_sel, src, &arch.zones, src_lang) {
        return None;
    }
    let in_to = selector_has_internal_criteria(to_sel)
        && selector_matches_node(to_sel, dst, &arch.zones, dst_lang);
    let violated = if allow_only {
        let same_file = src.path == dst.path;
        let in_from = selector_matches_node(from_sel, dst, &arch.zones, dst_lang);
        !same_file && !in_from && !in_to
    } else {
        in_to
    };
    violated.then(|| {
        if allow_only {
            format!(
                "disallowed dependency '{}' -> '{}' (target '{}' outside allow_only_dependencies whitelist)",
                src.qualname, dst.qualname, dst.path
            )
        } else {
            format!(
                "forbidden dependency '{}' -> '{}' ({} -> {})",
                src.qualname, dst.qualname, src.path, dst.path
            )
        }
    })
}

pub(super) fn check_single_owner_edge_violation(
    arch: &ArchitectureConfig,
    spec: &ArchRuleSpec,
    src: &IndexedNode,
    src_lang: Option<&str>,
    dst: &IndexedNode,
    dst_lang: Option<&str>,
) -> Option<String> {
    let to_sel = spec.to.as_ref()?;
    if spec
        .owner_paths
        .iter()
        .any(|pat| glob_matches(pat, &src.path))
    {
        return None;
    }
    if let Some(from_sel) = &spec.from {
        if !selector_matches_node(from_sel, src, &arch.zones, src_lang) {
            return None;
        }
    }
    selector_matches_node(to_sel, dst, &arch.zones, dst_lang).then(|| {
        format!(
            "single_owner violation: '{}' accesses '{}' outside owner_paths",
            src.path, dst.qualname
        )
    })
}

pub(super) fn check_external_rule_violation(
    spec: &ArchRuleSpec,
    allow_only: bool,
    single_owner: bool,
    ext: &ExternalOccurrence,
) -> Option<(String, String)> {
    let to_sel = spec.to.as_ref()?;
    if to_sel.external_symbols.is_empty() {
        return None;
    }
    if single_owner
        && spec
            .owner_paths
            .iter()
            .any(|pat| glob_matches(pat, &ext.path))
    {
        return None;
    }
    let matched = to_sel
        .external_symbols
        .iter()
        .find(|pre| ext.matches_prefix(pre));
    let violated = if allow_only {
        matched.is_none()
    } else {
        matched.is_some()
    };
    violated.then(|| {
        let display = ext.display_symbol().to_owned();
        let msg = if single_owner {
            format!(
                "single_owner violation: '{}' accesses external '{}' outside owner_paths",
                ext.path, display
            )
        } else if let Some(prefix) = matched {
            format!("forbidden external dependency '{display}' matching '{prefix}'")
        } else {
            format!(
                "disallowed external dependency '{display}' outside allow_only_dependencies whitelist"
            )
        };
        (msg, display)
    })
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

fn eval_dependency_rule(
    index: &LintIndexData,
    arch: &ArchitectureConfig,
    dispatch_idx: &InterfaceDispatchIndex<'_>,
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
        for (edge, src, dst) in iter_rule_edges(index, spec, true) {
            if is_permitted_interface_dispatch(dispatch_idx, spec, edge, dst, |iface| {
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

fn eval_single_owner(
    index: &LintIndexData,
    arch: &ArchitectureConfig,
    loaded: &LoadedRule,
    violations: &mut Vec<LintViolation>,
) {
    let spec = &loaded.spec;
    let Some(to_sel) = &spec.to else {
        return;
    };

    if selector_has_internal_criteria(to_sel) {
        for (edge, src, dst) in iter_rule_edges(index, spec, true) {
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

fn dir_bucket(path: &str, depth: usize) -> String {
    let mut parts: Vec<&str> = path.split('/').filter(|s| !s.is_empty()).collect();
    if parts.len() > 1 {
        parts.pop();
    } else {
        return ".".to_owned();
    }
    parts.truncate(depth.max(1));
    parts.join("/")
}

fn glob_specificity(glob: &str) -> (usize, usize, bool, usize) {
    let literal_prefix_len = glob.find(['*', '?', '{']).unwrap_or(glob.len());
    let non_wildcard_len = glob
        .chars()
        .filter(|c| !matches!(c, '*' | '?' | '{' | '}'))
        .count();
    let exact_glob = !glob.contains("**");
    (literal_prefix_len, non_wildcard_len, exact_glob, glob.len())
}

fn zone_bucket(
    path: &str,
    zone_names: &[String],
    zones: &BTreeMap<String, Vec<String>>,
) -> Option<String> {
    zone_names
        .iter()
        .filter_map(|name| {
            let best = zones
                .get(name)?
                .iter()
                .filter(|g| glob_matches(g, path))
                .map(|g| glob_specificity(g))
                .max()?;
            Some((best, name))
        })
        .max_by(|(spec_a, name_a), (spec_b, name_b)| {
            spec_a.cmp(spec_b).then_with(|| name_b.cmp(name_a))
        })
        .map(|(_, name)| name.clone())
}

fn cycle_bucket_for_path(
    path: &str,
    zone_list: &[String],
    zones: &BTreeMap<String, Vec<String>>,
    file_level: bool,
    depth: usize,
) -> Option<String> {
    if !zone_list.is_empty() {
        zone_bucket(path, zone_list, zones)
    } else if file_level {
        Some(path.to_owned())
    } else {
        Some(dir_bucket(path, depth))
    }
}

type CycleGraphData = (
    Vec<String>,
    DiGraphMap<usize, ()>,
    HashMap<(usize, usize), (String, usize, bool)>,
);

fn build_cycle_graph(
    index: &LintIndexData,
    arch: &ArchitectureConfig,
    spec: &ArchRuleSpec,
) -> CycleGraphData {
    let zone_list: Vec<String> = if !spec.zones.is_empty() {
        spec.zones.clone()
    } else if spec.depth.is_none() && spec.from.is_none() && !arch.zones.is_empty() {
        arch.zones.keys().cloned().collect()
    } else {
        Vec::new()
    };
    let file_level = zone_list.is_empty() && spec.depth.is_none();
    let depth = spec.depth.unwrap_or(2);
    let mut buckets: Vec<String> = Vec::new();
    let mut bucket_ids: HashMap<String, usize> = HashMap::new();
    let mut graph = DiGraphMap::<usize, ()>::new();
    let mut sample_edges: HashMap<(usize, usize), (String, usize, bool)> = HashMap::new();

    for (edge, src, dst) in iter_rule_edges(index, spec, false) {
        if spec.from.as_ref().is_some_and(|from_sel| {
            !selector_matches_node(from_sel, src, &arch.zones, index.file_language(&src.path))
        }) {
            continue;
        }
        let (Some(src_b), Some(dst_b)) = (
            cycle_bucket_for_path(&src.path, &zone_list, &arch.zones, file_level, depth),
            cycle_bucket_for_path(&dst.path, &zone_list, &arch.zones, file_level, depth),
        ) else {
            continue;
        };
        if src_b == dst_b {
            continue;
        }
        let u = *bucket_ids.entry(src_b.clone()).or_insert_with(|| {
            buckets.push(src_b);
            buckets.len() - 1
        });
        let v = *bucket_ids.entry(dst_b.clone()).or_insert_with(|| {
            buckets.push(dst_b);
            buckets.len() - 1
        });
        graph.add_edge(u, v, ());
        let edge_in_scope = index.scope.in_scope(&edge.path)
            || index.scope.in_scope(&src.path)
            || index.scope.in_scope(&dst.path);
        sample_edges
            .entry((u, v))
            .and_modify(|existing| {
                existing.2 |= edge_in_scope;
                if (edge.path.as_str(), edge.line) < (existing.0.as_str(), existing.1) {
                    existing.0 = edge.path.clone();
                    existing.1 = edge.line;
                }
            })
            .or_insert_with(|| (edge.path.clone(), edge.line, edge_in_scope));
    }
    (buckets, graph, sample_edges)
}

fn best_scc_cycle_location(
    scc_set: &HashSet<usize>,
    sample_edges: &HashMap<(usize, usize), (String, usize, bool)>,
) -> Option<(String, usize)> {
    let mut best_loc: Option<(String, usize)> = None;
    let mut any_in_scope = false;
    for (&(u, v), (path, line, in_scope)) in sample_edges {
        if !scc_set.contains(&u) || !scc_set.contains(&v) {
            continue;
        }
        any_in_scope |= *in_scope;
        if best_loc
            .as_ref()
            .is_none_or(|(bp, bl)| (path.as_str(), *line) < (bp.as_str(), *bl))
        {
            best_loc = Some((path.clone(), *line));
        }
    }
    best_loc.filter(|_| any_in_scope)
}

fn eval_forbid_cycles(
    index: &LintIndexData,
    arch: &ArchitectureConfig,
    loaded: &LoadedRule,
    violations: &mut Vec<LintViolation>,
) {
    let (buckets, graph, sample_edges) = build_cycle_graph(index, arch, &loaded.spec);

    for scc in kosaraju_cycle_sccs(&graph) {
        let scc_set: HashSet<usize> = scc.iter().copied().collect();
        let mut names: Vec<&str> = scc.iter().map(|&id| buckets[id].as_str()).collect();
        names.sort_unstable();
        let Some((path, line)) = best_scc_cycle_location(&scc_set, &sample_edges) else {
            continue;
        };
        let msg = format!(
            "dependency cycle across modules/zones: {}",
            names.join(" <-> ")
        );
        push_arch_violation(violations, loaded, path, Some(line), msg, None, None);
    }
}

fn eval_boundary_entry(
    index: &LintIndexData,
    arch: &ArchitectureConfig,
    dispatch_idx: &InterfaceDispatchIndex<'_>,
    loaded: &LoadedRule,
    violations: &mut Vec<LintViolation>,
) {
    let spec = &loaded.spec;
    let Some(to_sel) = &spec.to else {
        return;
    };
    let is_entrypoint = |path: &str| spec.entrypoints.iter().any(|pat| glob_matches(pat, path));

    for (edge, src, dst) in iter_rule_edges(index, spec, true) {
        if let Some(from_sel) = &spec.from {
            if !selector_matches_node(from_sel, src, &arch.zones, index.file_language(&src.path)) {
                continue;
            }
        }
        if is_permitted_interface_dispatch(dispatch_idx, spec, edge, dst, |iface| {
            !selector_matches_node(to_sel, iface, &arch.zones, index.file_language(&iface.path))
                || is_entrypoint(&iface.path)
        }) {
            continue;
        }
        let dst_lang = index.file_language(&dst.path);
        let src_lang = index.file_language(&src.path);
        if selector_matches_node(to_sel, dst, &arch.zones, dst_lang)
            && !selector_matches_node(to_sel, src, &arch.zones, src_lang)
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
        if node.kind == "impl" {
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
    let Some(trait_name) = impl_node.impl_trait.as_deref() else {
        return false;
    };
    let clean = trait_name.split('<').next().unwrap_or(trait_name).trim();
    let sym_ok = !to_sel.has_path_scope()
        && !to_sel.has_node_fact_predicates()
        && !direct_edges_by_src.contains_key(&impl_node.hash)
        && to_sel
            .symbols
            .iter()
            .any(|s| clean == s || clean.ends_with(&format!("::{s}")));
    sym_ok
        || to_sel
            .external_symbols
            .iter()
            .any(|pre| external_symbol_matches_prefix(clean, pre))
}

fn eval_must_implement(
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
