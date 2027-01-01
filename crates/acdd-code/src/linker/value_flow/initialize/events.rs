//! Scope owner ordering and the binding, return and replay events read from their facts.

use super::super::lookup::resolve_type;
use super::super::types::{
    flow_dependent, node_position, same_target, BindingEvent, Definitions, NamedNodes, Scope,
    ScopeFacts, SemanticLimits, SemanticResolver, TypeTarget,
};
use crate::linker::profile::ProfileLinker;
use crate::models::Node;
use crate::semantic::types::primitives::TypeMarker;
use crate::semantic::types::{
    model::{ValueExpr, ValueFlowFacts},
    primitives::SourcePosition,
};
use hashbrown::HashMap;

pub(super) struct WaveCtx<'a, 'd, R> {
    pub(super) resolver: &'d R,
    pub(super) definitions: &'d Definitions<'a>,
    pub(super) parallel: bool,
}

impl<R> Copy for WaveCtx<'_, '_, R> {}

impl<R> Clone for WaveCtx<'_, '_, R> {
    fn clone(&self) -> Self {
        *self
    }
}

pub(super) fn project_fields<'a>(
    fields: &mut HashMap<&'a str, HashMap<String, TypeTarget<'a>>>,
    owners: &[&'a Node],
    resolver: &impl SemanticResolver<'a>,
) {
    let mut seen = hashbrown::HashSet::new();
    for owner in owners {
        if seen.insert(owner.language) {
            if let Some(profile) = crate::languages::by_id(owner.language.as_str()) {
                profile.linker().project_fields(fields, owners, resolver);
            }
        }
    }
}

/// One scope's declared async and collection result types. Depends only on the resolver, never
/// on index state, so scopes are computed in any order and recorded in owner order.
#[derive(Default)]
pub(super) struct ScopeMetadata<'a, 'f> {
    pub(super) async_return: Option<TypeTarget<'a>>,
    pub(super) async_element: Option<TypeTarget<'a>>,
    pub(super) elements: Vec<(&'f str, SourcePosition, TypeTarget<'a>)>,
    pub(super) return_element: Option<TypeTarget<'a>>,
}

pub(super) fn scope_metadata<'a, 'f>(
    node: &'a Node,
    facts: &'f ValueFlowFacts,
    scope: &Scope<'a>,
    resolver: &impl SemanticResolver<'a>,
    limits: SemanticLimits,
) -> ScopeMetadata<'a, 'f> {
    let mut metadata = ScopeMetadata::default();
    let Some(linker) = crate::languages::by_id(node.language.as_str())
        .filter(|_| !scope.invalid)
        .map(|profile| profile.linker())
    else {
        return metadata;
    };
    if let Some(async_type) = facts
        .async_return_type
        .as_ref()
        .filter(|_| linker.supports_async_return(node))
    {
        let returned = resolve_type(node, async_type, node_position(node), resolver, limits);
        if !matches!(returned, TypeTarget::Unknown | TypeTarget::Ambiguous) {
            metadata.async_return = Some(returned);
        }
        metadata.async_element =
            linker.collection_return_element(node, async_type, resolver, limits);
    }
    if !linker.supports_collection_facts() {
        return metadata;
    }
    for fact in facts.collection_elements() {
        let element = resolve_type(node, &fact.element_type, fact.position, resolver, limits);
        if !matches!(element, TypeTarget::Unknown | TypeTarget::Ambiguous) {
            metadata
                .elements
                .push((fact.name.as_str(), fact.position, element));
        }
    }
    if matches!(
        node.kind,
        crate::models::tags::NodeKind::Function | crate::models::tags::NodeKind::Method
    ) {
        metadata.return_element = facts.return_type.as_ref().and_then(|return_type| {
            linker.collection_return_element(node, return_type, resolver, limits)
        });
    }
    metadata
}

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

pub(super) type ReplayGroup<'raw, 'a> = Vec<(&'a Node, BindingEvent<'raw, 'a>, usize)>;

pub(super) fn collect_replay_groups<'a, 'raw>(
    owners: &[&'a Node],
    ordered: &HashMap<&'a str, Vec<(BindingEvent<'raw, 'a>, usize)>>,
    scopes: &HashMap<&'a str, Scope<'a>>,
) -> Vec<ReplayGroup<'raw, 'a>> {
    owners
        .chunk_by(|left, right| left.path == right.path)
        .filter_map(|group| {
            let events: ReplayGroup<'raw, 'a> = group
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
                .collect();
            (!events.is_empty()).then_some(events)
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
