use super::context::FileResolver;
use crate::models::tags::{EdgeKind, ReferenceKind};
use crate::models::ReceiverHint;

mod candidates;
mod context;
mod dispatch;
mod inferred;
mod lexical_candidates;
mod members;
mod parameters;
mod relation_edges;
mod scope_state;

fn is_tracked_reference_kind(kind: &str) -> bool {
    [
        EdgeKind::Calls.as_str(),
        EdgeKind::Inherits.as_str(),
        EdgeKind::Implements.as_str(),
        EdgeKind::Bases.as_str(),
        EdgeKind::Decorates.as_str(),
        EdgeKind::Mutates.as_str(),
        EdgeKind::Handles.as_str(),
        EdgeKind::References.as_str(),
        ReferenceKind::Injects.as_str(),
    ]
    .contains(&kind)
}

fn apply_value_position_outcome(
    ctx: &context::PhaseContext<'_, '_, '_>,
    graph: &mut crate::models::compact_graph::CompactGraph,
    r: &crate::models::Reference,
    edges: usize,
    coverage: usize,
) {
    use crate::models::tags::NodeKind;
    let added = graph.coverage.split_off(coverage);
    graph.coverage.extend(
        added
            .into_iter()
            .filter(|row| row.status.as_str() == "resolved"),
    );
    if r.kind != EdgeKind::Calls.as_str() {
        return;
    }
    let mut kept = false;
    let mut tail = graph.edges.split_off(edges);
    tail.retain_mut(|e| {
        if e.kind != EdgeKind::Calls {
            return true;
        }
        let ok = ctx
            .input
            .interner
            .lookup_symbol(e.dst.as_ref())
            .and_then(|s| ctx.input.by_id.get(&s))
            .is_some_and(|n| {
                matches!(
                    n.kind,
                    NodeKind::Function | NodeKind::Method | NodeKind::Constructor
                )
            });
        if ok {
            e.kind = EdgeKind::PossibleCalls;
            kept = true;
        }
        ok
    });
    graph.edges.extend(tail);
    if !kept {
        graph.coverage.truncate(coverage);
    }
}

type RefKey = (
    usize,
    std::sync::Arc<str>,
    std::sync::Arc<str>,
    crate::models::compact_graph::CompactTag,
);

fn dedup_reference_edges(
    graph: &mut crate::models::compact_graph::CompactGraph,
    edges: usize,
    is_vp: bool,
    seen: &mut std::collections::HashMap<RefKey, bool>,
) {
    let mut tail = graph.edges.split_off(edges);
    tail.retain(|e| {
        if e.kind != EdgeKind::References {
            return true;
        }
        let key = (e.line, e.src.clone(), e.dst.clone(), e.evidence.clone());
        match seen.get(&key).copied() {
            Some(prev) if is_vp || prev => false,
            Some(_) => true,
            None => {
                seen.insert(key, is_vp);
                true
            }
        }
    });
    graph.edges.extend(tail);
}

pub(super) fn phase_value_flow<'a, 'file>(
    resolver: &mut FileResolver<'a, 'file>,
) -> std::collections::HashSet<(usize, usize)>
where
    'a: 'file,
{
    let mut lookup_key = String::new();
    let (ctx, graph) = context::PhaseContext::from_resolver(resolver);
    let typed_parameters = parameters::collect_typed_parameters(&ctx, &mut lookup_key);
    let mut candidates = Vec::new();
    let mut shadowed_args = std::collections::HashSet::new();
    let mut seen_refs = std::collections::HashMap::new();
    for r in ctx
        .references
        .iter()
        .filter(|r| is_tracked_reference_kind(r.kind.as_str()))
    {
        let is_value_pos = matches!(r.receiver_hint, Some(ReceiverHint::ValuePosition));
        let (edges, coverage) = (graph.edges.len(), graph.coverage.len());
        let shadowed = dispatch::resolve_reference(
            &ctx,
            graph,
            &typed_parameters,
            r,
            &mut candidates,
            &mut lookup_key,
        );
        if shadowed && is_value_pos && r.kind == EdgeKind::Calls.as_str() {
            shadowed_args.insert((r.line, r.column));
        }
        if r.in_loop {
            graph.edges[edges..]
                .iter_mut()
                .for_each(|e| e.in_loop = true);
            graph.coverage[coverage..]
                .iter_mut()
                .for_each(|c| c.in_loop = true);
        }
        if is_value_pos {
            apply_value_position_outcome(&ctx, graph, r, edges, coverage);
        }
        if r.kind == EdgeKind::References.as_str() {
            dedup_reference_edges(graph, edges, is_value_pos, &mut seen_refs);
        }
    }
    shadowed_args
}
