//! `forbid_cycles` rule evaluation over zone, directory, or file buckets.

use super::edges::ArchGraph;
use crate::lint_contract::{ArchRuleSpec, ArchitectureConfig};
use crate::models::tags::EdgeKind;
use crate::spectrum::lint::catalog::membership::SelectorPaths;
use crate::spectrum::lint::catalog::rules::{push_arch_violation, LoadedRule};
use crate::spectrum::lint::types::{LintIndexData, LintViolation};
use crate::spectrum::traversal::cycles::kosaraju_cycle_sccs;
use acdd_core::path_policy::{normalize_rel_path, CompiledGlob};
use petgraph::graphmap::DiGraphMap;
use std::collections::{BTreeMap, HashMap, HashSet};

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

type GlobSpecificity = (usize, usize, bool, usize);

fn glob_specificity(glob: &str) -> GlobSpecificity {
    let literal_prefix_len = glob.find(['*', '?', '{']).unwrap_or(glob.len());
    let non_wildcard_len = glob
        .chars()
        .filter(|c| !matches!(c, '*' | '?' | '{' | '}'))
        .count();
    let exact_glob = !glob.contains("**");
    (literal_prefix_len, non_wildcard_len, exact_glob, glob.len())
}

/// Resolves a path to its cycle bucket with zone globs compiled up front.
struct BucketResolver<'a> {
    zones: Vec<(&'a str, Vec<(CompiledGlob, GlobSpecificity)>)>,
    zone_level: bool,
    file_level: bool,
    depth: usize,
}

impl<'a> BucketResolver<'a> {
    fn new(
        zone_names: &'a [String],
        zones: &'a BTreeMap<String, Vec<String>>,
        file_level: bool,
        depth: usize,
    ) -> Self {
        let zones = zone_names
            .iter()
            .filter_map(|name| {
                let globs = zones.get(name)?;
                let compiled = globs
                    .iter()
                    .map(|g| (CompiledGlob::new(g), glob_specificity(g)))
                    .collect();
                Some((name.as_str(), compiled))
            })
            .collect();
        Self {
            zones,
            zone_level: !zone_names.is_empty(),
            file_level,
            depth,
        }
    }

    fn bucket(&self, path: &str) -> Option<String> {
        if self.zone_level {
            self.zone_bucket(path)
        } else if self.file_level {
            Some(path.to_owned())
        } else {
            Some(dir_bucket(path, self.depth))
        }
    }

    fn zone_bucket(&self, path: &str) -> Option<String> {
        let norm = normalize_rel_path(path)?;
        let segs: Vec<&str> = norm.split('/').collect();
        self.zones
            .iter()
            .filter_map(|(name, globs)| {
                let best = globs
                    .iter()
                    .filter(|(g, _)| g.matches_segments(&segs))
                    .map(|(_, spec)| *spec)
                    .max()?;
                Some((best, *name))
            })
            .max_by(|(spec_a, name_a), (spec_b, name_b)| {
                spec_a.cmp(spec_b).then_with(|| name_b.cmp(name_a))
            })
            .map(|(_, name)| name.to_owned())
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
    arch_graph: &ArchGraph<'_>,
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
    let resolver =
        BucketResolver::new(&zone_list, &arch.zones, file_level, spec.depth.unwrap_or(2));
    let mut buckets: Vec<String> = Vec::new();
    let mut bucket_ids: HashMap<String, usize> = HashMap::new();
    let mut graph = DiGraphMap::<usize, ()>::new();
    let mut sample_edges: HashMap<(usize, usize), (String, usize, bool)> = HashMap::new();

    let filter_runtime_imports = spec.confidences.is_empty();
    let from = (spec.from.as_ref()).map(|sel| SelectorPaths::new(sel, &arch.zones));
    let admits = |s: &str, _: &str| from.as_ref().is_none_or(|m| m.paths.admits(s));
    for (edge, src, dst) in arch_graph.rule_edges(spec, false, admits) {
        if filter_runtime_imports
            && edge.kind == EdgeKind::Imports
            && !arch_graph.is_runtime_import(edge.src_hash, edge.dst_hash)
        {
            continue;
        }
        if (from.as_ref())
            .is_some_and(|from| !from.matches_node(src, index.file_language(&src.path)))
        {
            continue;
        }
        let (Some(src_b), Some(dst_b)) = (resolver.bucket(&src.path), resolver.bucket(&dst.path))
        else {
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

pub(crate) fn eval_forbid_cycles(
    index: &LintIndexData,
    arch: &ArchitectureConfig,
    arch_graph: &ArchGraph<'_>,
    loaded: &LoadedRule,
    violations: &mut Vec<LintViolation>,
) {
    let (buckets, graph, sample_edges) = build_cycle_graph(index, arch, arch_graph, &loaded.spec);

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
