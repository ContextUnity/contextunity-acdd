//! Per-scope value-flow fact decoding, validation, and initial return-type resolution.

use super::lookup::{resolve_type, stored_type_expr};
use super::types::{
    node_position, Binding, BindingList, InitializedScope, NamedNodes, Scope, ScopeFacts,
    SemanticLimits, SemanticResolver, Symbol, SymbolRole, TypeTarget, EMPTY_SCOPE_FACTS,
};
use super::validation::valid_scope;
use crate::languages::profile::ProfileLinker;
use crate::models::Node;
use crate::semantic::types::model::ValueFlowFacts;
use hashbrown::HashMap;
use std::borrow::Cow;

pub(super) fn initialize_scope<'a>(
    node: &'a Node,
    by_name: &NamedNodes<'a>,
    resolver: &impl SemanticResolver<'a>,
    limits: SemanticLimits,
) -> InitializedScope<'a> {
    let (facts, mut invalid) = decode_scope_facts(node, resolver, limits);
    let mut parents = Vec::new();
    let mut parent = node
        .qualname
        .rsplit_once('.')
        .map_or("", |(parent, _)| parent);
    while !parent.is_empty() {
        if let Some([owner]) = by_name
            .get(&(node.path.as_str(), parent))
            .map(Vec::as_slice)
        {
            if crate::languages::by_id(node.language.as_str())
                .is_none_or(|profile| profile.linker().inherits_scope(node, owner))
            {
                parents.push(owner.id.as_str());
            }
        }
        parent = parent.rsplit_once('.').map_or("", |(parent, _)| parent);
    }
    invalid |= parents.len() > limits.alias_depth;
    let mut bindings = HashMap::new();
    if matches!(
        node.kind.as_str(),
        "function" | "method" | "lambda" | "template_scope"
    ) {
        for name in node.binding_names() {
            if name.len() <= limits.name_bytes {
                bindings.insert(
                    name,
                    BindingList::One(Binding {
                        position: node_position(node),
                        target: TypeTarget::Unknown,
                        valid_until: None,
                        restores_previous: false,
                        immutable_initializer: false,
                    }),
                );
            }
        }
    }
    for (name, annotation) in node.parameter_types() {
        let position = node_position(node);
        let target = if invalid || name.len() > limits.name_bytes {
            TypeTarget::Unknown
        } else {
            annotation
                .filter(|name| !name.is_empty() && name.len() <= limits.name_bytes)
                .map_or(TypeTarget::Unknown, |name| {
                    resolve_type(
                        node,
                        &stored_type_expr(name, node.language.as_str()),
                        position,
                        resolver,
                        limits,
                    )
                })
        };
        bindings.insert(
            name,
            BindingList::One(Binding {
                position,
                target,
                valid_until: None,
                restores_previous: false,
                immutable_initializer: false,
            }),
        );
    }
    let returned = resolve_scope_return_type(node, &facts, by_name, invalid, resolver, limits);
    (
        node,
        facts,
        Scope {
            parents,
            bindings,
            invalid,
            module: node.kind == crate::models::tags::NodeKind::Module,
        },
        returned,
    )
}

fn decode_scope_facts<'a>(
    node: &'a Node,
    resolver: &impl SemanticResolver<'a>,
    limits: SemanticLimits,
) -> (ScopeFacts<'a>, bool) {
    let encoded = &node.detail_entry(crate::models::details::NodeDetailKey::VALUE_FLOW);
    let typed = resolver.value_flow(node);
    let oversized = typed
        .is_some_and(|facts| crate::typed_facts::scope_fact_count(facts) > limits.facts_per_scope)
        || crate::typed_facts::encoded_scope_fact_count(encoded) > limits.facts_per_scope;
    let decoded = if oversized {
        Ok(ScopeFacts::Borrowed(&EMPTY_SCOPE_FACTS))
    } else if let Some(facts) = typed {
        Ok(ScopeFacts::Borrowed(facts))
    } else if resolver.has_typed_flows() || encoded.is_null() {
        Ok(ScopeFacts::Borrowed(&EMPTY_SCOPE_FACTS))
    } else {
        ValueFlowFacts::deserialize_for_scope(
            encoded,
            crate::languages::by_id(node.language.as_str())
                .is_some_and(|profile| profile.linker().classic_global_scope(node)),
        )
        .map(|facts| ScopeFacts::Decoded(Box::new(facts)))
    };
    let (facts, mut invalid) = match decoded {
        Ok(facts) => (facts, false),
        Err(_) => (ScopeFacts::Borrowed(&EMPTY_SCOPE_FACTS), true),
    };
    invalid |= oversized || resolver.invalid_value_flow(node) || !valid_scope(node, &facts, limits);
    (facts, invalid)
}

fn resolve_scope_return_type<'a>(
    node: &'a Node,
    facts: &ValueFlowFacts,
    by_name: &NamedNodes<'a>,
    invalid: bool,
    resolver: &impl SemanticResolver<'a>,
    limits: SemanticLimits,
) -> TypeTarget<'a> {
    if invalid {
        return TypeTarget::Unknown;
    }
    if crate::languages::by_id(node.language.as_str())
        .is_some_and(|profile| profile.linker().returns_parent_enum(node))
    {
        return node
            .qualname
            .rsplit_once('.')
            .and_then(|(enum_qual, _)| by_name.get(&(node.path.as_str(), enum_qual)))
            .and_then(|nodes| {
                let mut enums = nodes
                    .iter()
                    .copied()
                    .filter(|cand| cand.kind == crate::models::tags::NodeKind::Enum);
                let first = enums.next()?;
                enums.next().is_none().then_some(TypeTarget::Local(first))
            })
            .unwrap_or(TypeTarget::Unknown);
    }
    let ty = if node.kind == crate::models::tags::NodeKind::Constant {
        facts.alias_type.as_ref()
    } else {
        facts.return_type.as_ref()
    };
    ty.map_or(TypeTarget::Unknown, |ty| {
        resolve_type(node, ty, node_position(node), resolver, limits)
    })
}

pub(super) fn field_owner<'a>(
    owner: &'a Node,
    names: &NamedNodes<'a>,
    resolver: &impl SemanticResolver<'a>,
) -> Option<&'a Node> {
    if matches!(owner.kind.as_str(), "class" | "struct" | "interface") {
        return Some(owner);
    }
    if crate::languages::by_id(owner.language.as_str()).is_some_and(|profile| {
        crate::languages::profile::ProfileLinker::linker(profile).owns_module_fields(owner)
    }) {
        return Some(owner);
    }
    let mut parent = owner
        .qualname
        .rsplit_once('.')
        .map_or("", |(parent, _)| parent);
    while !parent.is_empty() {
        if let Some([node]) = names.get(&(owner.path.as_str(), parent)).map(Vec::as_slice) {
            if matches!(node.kind.as_str(), "class" | "struct" | "interface") {
                return Some(*node);
            }
        }
        parent = parent.rsplit_once('.').map_or("", |(parent, _)| parent);
    }
    owner
        .detail_entry(crate::models::details::NodeDetailKey::RECEIVER_TYPE)
        .as_str()
        .and_then(|name| {
            let clean = crate::linker::model::types::receiver_type_name(name)
                .unwrap_or(Cow::Borrowed(name));
            match resolver.resolve_symbol(
                owner,
                clean.as_ref(),
                node_position(owner),
                SymbolRole::Type,
            ) {
                Symbol::Type(TypeTarget::Local(node)) => Some(node),
                _ => None,
            }
        })
}
