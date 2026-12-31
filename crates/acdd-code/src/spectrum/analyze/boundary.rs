//! Pure read-only module/scope boundary analyzer over [`AnalyzeLattice`].

use super::common::{
    is_non_prod_raw, is_symbol_kind, page_slice, path_in_scope, resolve_indexed_scope, NodeSummary,
};
use crate::models::tags::{CoverageStatus, EdgeKind};
use crate::store::{
    lattice::{view::BudgetCheck, AnalyzeLattice},
    paging,
};
use acdd_core::ports::code_client::analyze::{
    BoundaryAnalyzeView, BoundaryCallerView, BoundaryDepView, BoundaryInternalPublicView,
    BoundarySummaryView,
};
use acdd_core::response::QueryOptions;
use anyhow::Result;
use std::{
    cmp::Reverse,
    collections::{BTreeMap, BTreeSet, HashMap, HashSet},
};

#[derive(Default)]
struct OutboundGroup {
    edge_count: usize,
    kinds: BTreeSet<String>,
    targets: BTreeSet<String>,
}

pub(super) fn analyze_boundary(
    conn: &dyn AnalyzeLattice,
    target: &str,
    options: &QueryOptions,
    budget: &BudgetCheck<'_>,
) -> Result<BoundaryAnalyzeView> {
    budget()?;
    let generation = conn.generation(options)?;
    let scope = resolve_indexed_scope(conn, target)?;
    let scoped_nodes = NodeSummary::load_in_scope(conn, &scope, None, true, budget)?;

    let calls_kind = EdgeKind::Calls.as_str();
    let mut inbound_callers: Vec<(String, i64, String, String, String)> = Vec::new();
    let (mut externally_called, mut internal_callers) =
        (HashSet::new(), HashMap::<i64, usize>::new());
    let mut outbound_map: BTreeMap<(u8, String, String), OutboundGroup> = BTreeMap::new();
    for (src_h, src_id, src_p, src_l, src_d, dst_h, dst_id, dst_p, dst_d, kind) in
        conn.analyze_boundary_edges(&scope, budget)?
    {
        if is_non_prod_raw(&src_d) || is_non_prod_raw(&dst_d) {
            continue;
        }
        match (path_in_scope(&src_p, &scope), path_in_scope(&dst_p, &scope)) {
            (false, true) if kind == calls_kind => {
                externally_called.insert(dst_h);
                inbound_callers.push((src_p, src_l, src_id, kind, dst_id));
            }
            (true, false) => {
                let g = outbound_map
                    .entry((0, "internal".into(), dst_p))
                    .or_default();
                g.edge_count += 1;
                g.kinds.insert(kind);
                g.targets.insert(dst_id);
            }
            (true, true) if src_h != dst_h && kind == calls_kind => {
                *internal_callers.entry(dst_h).or_default() += 1;
            }
            _ => {}
        }
    }
    inbound_callers.sort();

    let ext_res = CoverageStatus::External.as_str();
    for (symbol, kind, resolution) in conn.analyze_boundary_deps(&scope, budget)? {
        let bucket = if resolution == ext_res { 1 } else { 2 };
        let g = outbound_map
            .entry((bucket, resolution, symbol))
            .or_default();
        g.edge_count += 1;
        g.kinds.insert(kind);
    }

    let mut outbound: Vec<_> = outbound_map.into_iter().collect();
    let count_bucket = |b: u8| outbound.iter().filter(|((k, _, _), _)| *k == b).count();
    let (out_int, out_ext, out_unres) = (count_bucket(0), count_bucket(1), count_bucket(2));
    outbound.sort_by(|(ka, ga), (kb, gb)| {
        ka.0.cmp(&kb.0)
            .then_with(|| Reverse(ga.edge_count).cmp(&Reverse(gb.edge_count)))
            .then_with(|| (&ka.1, &ka.2).cmp(&(&kb.1, &kb.2)))
    });

    let pub_syms: Vec<&NodeSummary> = scoped_nodes
        .iter()
        .filter(|n| n.is_public && is_symbol_kind(&n.kind))
        .collect();
    let mut internal_pub: Vec<&NodeSummary> = pub_syms
        .iter()
        .copied()
        .filter(|n| !externally_called.contains(&n.hash))
        .collect();
    internal_pub.sort_by(|a, b| (&a.path, a.line, &a.id).cmp(&(&b.path, b.line, &b.id)));

    let inbound_items: Vec<BoundaryCallerView> = page_slice(&inbound_callers, options)
        .iter()
        .map(|(p, l, src, kind, dst)| BoundaryCallerView {
            caller: src.clone(),
            caller_path: p.clone(),
            caller_line: *l,
            edge_kind: kind.clone(),
            target: dst.clone(),
        })
        .collect();
    let outbound_items: Vec<BoundaryDepView> = page_slice(&outbound, options)
        .iter()
        .map(|((_, label, t), g)| BoundaryDepView {
            target: t.clone(),
            scope: label.clone(),
            edge_count: g.edge_count as u64,
            kinds: g.kinds.iter().cloned().collect(),
            targets: g.targets.iter().take(10).cloned().collect(),
        })
        .collect();
    let pub_items: Vec<BoundaryInternalPublicView> = page_slice(&internal_pub, options)
        .iter()
        .map(|n| BoundaryInternalPublicView {
            id: n.id.clone(),
            kind: n.kind.clone(),
            name: n.name.clone(),
            qualname: n.qualname.clone(),
            path: n.path.clone(),
            line: n.line,
            end_line: Some(n.end_line),
            language: Some(n.language.clone()),
            external_caller_count: 0,
            internal_caller_count: internal_callers.get(&n.hash).copied().unwrap_or(0) as u64,
        })
        .collect();

    Ok(BoundaryAnalyzeView {
        mode: "boundary".to_owned(),
        target: scope,
        summary: BoundarySummaryView {
            scoped_symbols: scoped_nodes
                .iter()
                .filter(|n| is_symbol_kind(&n.kind))
                .count() as u64,
            public_symbols: pub_syms.len() as u64,
            inbound_external_callers: inbound_callers.len() as u64,
            outbound_internal_groups: out_int as u64,
            outbound_external_groups: out_ext as u64,
            outbound_unresolved_groups: out_unres as u64,
            internal_only_public_count: internal_pub.len() as u64,
        },
        inbound_callers: paging::page_view(
            inbound_items,
            inbound_callers.len(),
            options,
            &generation,
        ),
        outbound_dependencies: paging::page_view(
            outbound_items,
            outbound.len(),
            options,
            &generation,
        ),
        internal_only_public: paging::page_view(
            pub_items,
            internal_pub.len(),
            options,
            &generation,
        ),
        generation,
    })
}
