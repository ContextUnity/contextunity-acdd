use crate::models::details::NodeDetailFlags;
use crate::store::lattice::LatticeView;
use acdd_core::contracts::limits::QueryBudgetClass;
use anyhow::Result;
use petgraph::graphmap::DiGraphMap;
use serde_json::{json, Value};
use std::collections::HashSet;

pub(crate) fn kosaraju_cycle_sccs<N>(graph: &DiGraphMap<N, ()>) -> Vec<Vec<N>>
where
    N: Copy + Ord + std::hash::Hash,
{
    let mut output = Vec::new();
    for mut component in petgraph::algo::kosaraju_scc(graph) {
        if component.len() == 1 && !graph.contains_edge(component[0], component[0]) {
            continue;
        }
        component.sort_unstable();
        output.push(component);
    }
    output
}

/// Import edges `(src_hash, dst_hash)` with at least one runtime (non-type-only, non-deferred)
/// occurrence in `edge_occurrences`. Test edges remain included so callers apply their own policy.
pub(crate) fn runtime_import_edges(lattice: &dyn LatticeView) -> Result<HashSet<(i64, i64)>> {
    lattice.runtime_import_edges(500_000)
}

fn add_cycle_edge(
    graph: &mut DiGraphMap<i64, ()>,
    runtime_imports: &HashSet<(i64, i64)>,
    (src, dst, kind, src_details, dst_details): (i64, i64, String, String, String),
) {
    if kind == "imports" && !runtime_imports.contains(&(src, dst)) {
        return;
    }
    if NodeDetailFlags::from_json(&src_details).has_cfg_test
        || NodeDetailFlags::from_json(&dst_details).has_cfg_test
    {
        return;
    }
    graph.add_edge(src, dst, ());
}

fn collect_cycle_components_filtered(
    lattice: &dyn LatticeView,
    filter_path: Option<&str>,
    kinds_sql: &str,
    min_component_len: usize,
) -> Result<Vec<Vec<i64>>> {
    let mut output = Vec::new();
    lattice.with_budget(QueryBudgetClass::Interactive, &mut |check| {
        check()?;
        let selected = filter_path
            .filter(|p| !p.is_empty())
            .map(|p| lattice.node_hashes_in_scope(p.trim_end_matches('/'), 1_000_000))
            .transpose()?;
        if selected.as_ref().is_some_and(HashSet::is_empty) {
            return Ok(());
        }
        let runtime_imports = runtime_import_edges(lattice)?;
        let mut graph = DiGraphMap::<i64, ()>::new();
        for edge in lattice.cycle_edges(kinds_sql, 500_000)? {
            check()?;
            add_cycle_edge(&mut graph, &runtime_imports, edge);
        }
        let sccs = kosaraju_cycle_sccs(&graph);
        check()?;
        for component in sccs {
            check()?;
            if component.len() >= min_component_len
                && selected
                    .as_ref()
                    .is_none_or(|scope| component.iter().any(|n| scope.contains(n)))
            {
                output.push(component);
            }
        }
        Ok(())
    })?;
    Ok(output)
}

pub(crate) fn collect_cycle_components(
    lattice: &dyn LatticeView,
    filter_path: Option<&str>,
) -> Result<Vec<Vec<i64>>> {
    collect_cycle_components_filtered(lattice, filter_path, "('calls','imports')", 1)
}

pub(crate) fn collect_import_cycle_components(
    lattice: &dyn LatticeView,
    filter_path: Option<&str>,
) -> Result<Vec<Vec<i64>>> {
    collect_cycle_components_filtered(lattice, filter_path, "('imports')", 2)
}

pub(crate) fn summary(lattice: &dyn LatticeView, filter_path: Option<&str>) -> Result<Value> {
    let mut components = collect_cycle_components(lattice, filter_path)?;
    components.sort_unstable_by(|a, b| b.len().cmp(&a.len()).then_with(|| a[0].cmp(&b[0])));
    let total = components.len();
    let total_nodes: usize = components.iter().map(Vec::len).sum();
    let heads: Vec<i64> = components.iter().take(5).map(|c| c[0]).collect();
    let locations = lattice.node_locations(&heads)?;
    let largest: Vec<Value> = components
        .iter()
        .take(5)
        .filter_map(|component| {
            let (id, path, line) = locations.get(&component[0])?;
            Some(json!({"node_count":component.len(),"representative":id,"path":path,"line":line}))
        })
        .collect();
    Ok(
        json!({"total":total,"total_nodes":total_nodes,"largest":largest,"omitted_cycles":total.saturating_sub(5),"continuation_hint":if total > 0 {Some("Use code_map_query with operation slice and a representative selector to inspect bounded dependencies.")} else {None}}),
    )
}
