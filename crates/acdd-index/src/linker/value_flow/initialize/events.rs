//! Scope owner ordering and the binding, return and replay events read from their facts.

use super::super::types::{
    flow_dependent, node_position, same_target, BindingEvent, Definitions, NamedNodes, Scope,
    ScopeFacts, SemanticResolver, TypeTarget,
};
use crate::models::Node;
use crate::semantic::types::primitives::TypeMarker;
use crate::semantic::types::{
    model::{ValueExpr, ValueFlowFacts},
    primitives::SourcePosition,
};
use hashbrown::HashMap;

pub(super) fn index_nodes_by_name<'a>(nodes: &[&'a Node]) -> NamedNodes<'a> {
    let mut by_name: NamedNodes<'a> = HashMap::with_capacity(nodes.len());
    for node in nodes {
        by_name
            .entry((&node.path, &node.qualname))
            .or_default()
            .push(node);
    }
    by_name
}

pub(super) fn sort_owners(mut nodes: Vec<&Node>) -> Vec<&Node> {
    nodes.sort_by_cached_key(|node| {
        (
            node.path.as_str(),
            node.qualname.matches('.').count(),
            node.line,
            node.id.as_str(),
        )
    });
    nodes
}

pub(super) fn build_definitions<'a>(owners: &[&'a Node]) -> Definitions<'a> {
    owners
        .iter()
        .fold(HashMap::with_capacity(owners.len()), |mut map, node| {
            map.entry((node.path.as_str(), node_position(node)))
                .or_default()
                .push(*node);
            map
        })
}

pub(super) fn collect_binding_events<'a, 'raw>(
    owner: &'a Node,
    facts: &'raw ScopeFacts<'a>,
    typed: Option<&'a ValueFlowFacts>,
) -> Vec<BindingEvent<'raw, 'a>> {
    facts
        .bindings
        .iter()
        .enumerate()
        .map(|(event_index, binding)| BindingEvent {
            name: typed.map_or_else(
                || {
                    owner.detail_entry(crate::models::details::NodeDetailKey::VALUE_FLOW)
                        ["bindings"][event_index]["name"]
                        .as_str()
                        .expect("decoded binding name remains in arena")
                },
                |facts| facts.bindings[event_index].name.as_str(),
            ),
            position: binding.position,
            value: &binding.value,
            conditional: binding.conditional,
            immutable_initializer: facts
                .immutable_initializers
                .binary_search(&binding.position)
                .is_ok(),
        })
        .chain(
            facts
                .branch_joins
                .iter()
                .enumerate()
                .map(|(event_index, join)| BindingEvent {
                    name: typed.map_or_else(
                        || {
                            owner.detail_entry(crate::models::details::NodeDetailKey::VALUE_FLOW)
                                ["branch_joins"][event_index]["name"]
                                .as_str()
                                .expect("decoded branch-join name remains in arena")
                        },
                        |facts| facts.branch_joins[event_index].name.as_str(),
                    ),
                    position: join.position,
                    value: &join.value,
                    conditional: join.conditional,
                    immutable_initializer: false,
                }),
        )
        .collect()
}

pub(super) fn collect_inferred_returns<'a, 'raw>(
    owners: &[&'a Node],
    raw: &'raw HashMap<&'a str, ScopeFacts<'a>>,
    scopes: &HashMap<&'a str, Scope<'a>>,
) -> Vec<(&'a Node, &'raw ValueExpr, SourcePosition)> {
    owners
        .iter()
        .filter_map(|owner| {
            let facts = &raw[owner.id.as_str()];
            if facts.return_type.is_some() || scopes[owner.id.as_str()].invalid {
                return None;
            }
            facts
                .return_value
                .as_ref()
                .zip(facts.return_position)
                .map(|(value, position)| (*owner, value, position))
        })
        .collect()
}

pub(super) fn collect_replay_events<'a, 'raw>(
    owners: &[&'a Node],
    ordered: &HashMap<&'a str, Vec<(BindingEvent<'raw, 'a>, usize)>>,
    scopes: &HashMap<&'a str, Scope<'a>>,
) -> Vec<(&'a Node, BindingEvent<'raw, 'a>, usize)> {
    owners
        .iter()
        .filter(|owner| !scopes[owner.id.as_str()].invalid)
        .flat_map(|owner| {
            let scope_bindings = &scopes[owner.id.as_str()].bindings;
            ordered[owner.id.as_str()]
                .iter()
                .filter(move |(binding, _)| {
                    flow_dependent(binding.value)
                        || (binding.conditional
                            && !matches!(
                                binding.value,
                                ValueExpr::LoopElement { .. } | ValueExpr::Scoped { .. }
                            )
                            && scope_bindings
                                .get(binding.name)
                                .is_some_and(|writes| writes.len() > 1))
                })
                .map(move |(binding, event_index)| (*owner, *binding, *event_index))
        })
        .collect()
}

/// Where the branch ends, when the bound value is a guard proof rather than a write.
pub(super) fn guard_range_end(value: &ValueExpr) -> Option<SourcePosition> {
    match value {
        ValueExpr::Scoped { value, body_end } => matches!(value.as_ref(), ValueExpr::Annotated { type_expr } if type_expr.marked(TypeMarker::GuardProof).is_some())
            .then_some(*body_end),
        _ => None,
    }
}

/// The arms of a conditional initializer. Statement-level branch joins are excluded: their
/// alternatives stay possible targets.
pub(super) fn initializer_arms<'a, 'raw>(
    owner: &'a Node,
    binding: BindingEvent<'raw, 'a>,
    resolver: &impl SemanticResolver<'a>,
) -> Option<&'raw [ValueExpr]> {
    let ValueExpr::BranchJoin { alternatives } = binding.value else {
        return None;
    };
    let statement_join = resolver.value_flow(owner).is_none_or(|facts| {
        facts
            .branch_joins
            .iter()
            .any(|join| join.position == binding.position && join.name == binding.name)
    });
    (!statement_join).then_some(alternatives)
}

/// The one known type every arm evaluates to.
pub(super) fn converged<'a>(
    arms: &[ValueExpr],
    evaluate: impl Fn(&ValueExpr) -> TypeTarget<'a>,
) -> Option<TypeTarget<'a>> {
    let mut targets = arms.iter().map(evaluate);
    let first = targets
        .next()
        .filter(|first| !matches!(first, TypeTarget::Unknown))?;
    targets
        .all(|other| same_target(&first, &other))
        .then_some(first)
}
