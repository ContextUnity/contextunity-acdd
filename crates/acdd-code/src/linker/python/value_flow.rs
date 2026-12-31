use crate::linker::value_flow::types::{
    node_position, symbol_type, ConfiguredReceiverAuthority, ReadTrace, SemanticLimits,
    SemanticResolver, Symbol, SymbolRole, TypeTarget, ValueFlowLookup,
};
use crate::linker::value_flow::{resolve_type, third_party_origin};
use crate::models::Node;
use crate::semantic::types::primitives::{SourcePosition, TypeExpr};

pub(in crate::linker) fn literal_type<'a>(
    owner: &Node,
    expression: &str,
) -> Option<TypeTarget<'a>> {
    if owner.language != crate::models::tags::LanguageId::Python {
        return None;
    }
    match expression {
        "\"\"" => Some(TypeTarget::Builtin("str".to_owned())),
        "b\"\"" => Some(TypeTarget::Builtin("bytes".to_owned())),
        _ => crate::semantic::python_literal_type(expression)
            .map(|name| TypeTarget::Builtin(name.to_owned())),
    }
}

fn is_self_receiver_call(owner: &Node, callee: &str) -> bool {
    callee == "self"
        && owner
            .detail_entry(crate::models::details::NodeDetailKey::RECEIVER_NAME)
            .as_str()
            == Some("self")
}

pub(in crate::linker) fn constructor_result<'a>(
    owner: &'a Node,
    callee: &str,
    at: SourcePosition,
    resolver: &dyn SemanticResolver<'a>,
) -> Option<TypeTarget<'a>> {
    if owner.language != crate::models::tags::LanguageId::Python {
        return None;
    }
    if is_self_receiver_call(owner, callee) {
        return None;
    }
    if let Symbol::Type(target @ (TypeTarget::Local(_) | TypeTarget::Builtin(_))) =
        resolver.resolve_symbol(owner, callee, at, SymbolRole::Constructor)
    {
        return Some(target);
    }
    resolver.resolve_external_factory(owner, callee, at)
}

pub(in crate::linker) fn constructor_symbol<'a>(
    owner: &'a Node,
    expression: &str,
    at: SourcePosition,
    resolver: &dyn SemanticResolver<'a>,
) -> Option<Symbol<'a>> {
    if owner.language != crate::models::tags::LanguageId::Python
        || is_self_receiver_call(owner, expression)
    {
        return None;
    }
    Some(resolver.resolve_symbol(owner, expression, at, SymbolRole::Constructor))
}

pub(in crate::linker) fn dotted_member_result<'a>(
    index: &(impl ValueFlowLookup<'a> + ?Sized),
    owner: &'a Node,
    callee: &str,
    at: SourcePosition,
    resolver: &dyn SemanticResolver<'a>,
    trace: Option<&ReadTrace<'a, '_>>,
) -> Option<TypeTarget<'a>> {
    if owner.language != crate::models::tags::LanguageId::Python {
        return None;
    }
    let mut split = callee.rsplit_once('.');
    while let Some((prefix, _member)) = split {
        let receiver = index
            .lookup(owner, prefix, at, trace)
            .cloned()
            .unwrap_or_else(|| {
                symbol_type(resolver.resolve_symbol(owner, prefix, at, SymbolRole::Type))
            });
        if !matches!(receiver, TypeTarget::Unknown | TypeTarget::Ambiguous) {
            let result =
                resolver.resolve_member_result(&receiver, &callee[prefix.len() + 1..], owner, at);
            return Some(
                result
                    .or_else(|| third_party_origin(owner, &receiver))
                    .unwrap_or(TypeTarget::Unknown),
            );
        }
        split = prefix.rsplit_once('.');
    }
    None
}

pub(in crate::linker) fn collection_return_element<'a>(
    owner: &'a Node,
    expression: &TypeExpr,
    resolver: &dyn SemanticResolver<'a>,
    limits: SemanticLimits,
) -> Option<TypeTarget<'a>> {
    let TypeExpr::Applied { base, args } = expression else {
        return None;
    };
    if !matches!(base.as_str(), "list" | "List" | "Sequence" | "Iterable") || args.len() != 1 {
        return None;
    }
    let element = resolve_type(owner, &args[0], node_position(owner), resolver, limits);
    (!matches!(element, TypeTarget::Unknown | TypeTarget::Ambiguous)).then_some(element)
}

fn is_pathlib_target(target: &TypeTarget<'_>) -> bool {
    match target {
        TypeTarget::Builtin(name) | TypeTarget::External { module: name, .. } => {
            name.starts_with("pathlib.")
        }
        _ => false,
    }
}

pub(in crate::linker) fn callable_target_return<'s, 'a>(
    index: &'s (impl ValueFlowLookup<'a> + ?Sized),
    target: &'s TypeTarget<'a>,
    owner: &'a Node,
    at: SourcePosition,
    resolver: &dyn SemanticResolver<'a>,
    trace: Option<&ReadTrace<'a, '_>>,
) -> Option<&'s TypeTarget<'a>> {
    match target {
        TypeTarget::Callable(callable) => index.return_type(callable, trace),
        TypeTarget::CallableReturn(ret) => Some(ret.as_ref()),
        TypeTarget::ClassType(inner) => Some(inner.as_ref()),
        TypeTarget::Local(class)
            if owner.language == crate::models::tags::LanguageId::Python
                && class.kind == crate::models::tags::NodeKind::Class =>
        {
            match resolver.resolve_member(target, "__call__", owner, at) {
                Symbol::Callable(call_fn) => index.return_type(call_fn, trace),
                _ => None,
            }
        }
        _ => None,
    }
}

pub(in crate::linker) fn synthetic_property_result<'a>(
    owner: &'a Node,
    receiver: &TypeTarget<'a>,
    member: &str,
) -> Option<TypeTarget<'a>> {
    if owner.language != crate::models::tags::LanguageId::Python {
        return None;
    }
    if is_pathlib_target(receiver) && member == "parent" {
        return Some(receiver.clone());
    }
    if let TypeTarget::ConfiguredReceiver {
        authority,
        origin,
        fallback,
        evidence,
    } = receiver
    {
        if let ConfiguredReceiverAuthority::Hierarchy { pack, rule } = authority.as_ref() {
            let prefix = format!("{member}.");
            let members: Vec<String> = rule
                .members
                .iter()
                .filter_map(|m| m.strip_prefix(&prefix).map(str::to_owned))
                .collect();
            if !members.is_empty() {
                let returns = rule
                    .returns
                    .iter()
                    .filter_map(|(k, v)| {
                        k.strip_prefix(&prefix)
                            .map(|rest| (rest.to_owned(), v.clone()))
                    })
                    .collect();
                let sub_rule = crate::languages::manifests::ClassHierarchyReceiverRule {
                    bases: rule.bases.clone(),
                    provider: rule.provider.clone(),
                    members,
                    returns,
                    ..Default::default()
                };
                return Some(TypeTarget::ConfiguredReceiver {
                    authority: std::sync::Arc::new(ConfiguredReceiverAuthority::Hierarchy {
                        pack: pack.clone(),
                        rule: std::sync::Arc::new(sub_rule),
                    }),
                    origin: origin.clone(),
                    fallback: fallback.clone(),
                    evidence: evidence.clone(),
                });
            }
        }
    }
    None
}

fn chained_field_member_result<'a>(
    index: &(impl ValueFlowLookup<'a> + ?Sized),
    owner: &'a Node,
    mut class: &'a Node,
    callee: &str,
    at: SourcePosition,
    resolver: &dyn SemanticResolver<'a>,
    trace: Option<&ReadTrace<'a, '_>>,
) -> Option<TypeTarget<'a>> {
    let (fields, member) = callee.rsplit_once('.')?;
    let mut parts = fields.split('.').peekable();
    let mut current = None;
    for _ in 0..crate::languages::types::MAX_VALUE_FLOW_TYPE_DEPTH {
        let Some(field) = parts.next() else {
            break;
        };
        let next = index.field_type(class, field, trace)?;
        if let TypeTarget::Local(next_class) = next {
            class = next_class;
            current = Some(next);
            continue;
        }
        return parts
            .peek()
            .is_none()
            .then(|| synthetic_member_result(index, owner, next, member, at, resolver, trace))
            .flatten();
    }
    if parts.peek().is_some() {
        return None;
    }
    let target = current?;
    if let Symbol::Callable(callable) = resolver.resolve_member(target, member, owner, at) {
        if let Some(ret) = index.return_type(callable, trace) {
            return Some(ret.clone());
        }
    }
    resolver.resolve_member_result(target, member, owner, at)
}

fn enter_member_result<'a>(
    index: &(impl ValueFlowLookup<'a> + ?Sized),
    owner: &'a Node,
    receiver: &TypeTarget<'a>,
    callee: &str,
    at: SourcePosition,
    resolver: &dyn SemanticResolver<'a>,
    trace: Option<&ReadTrace<'a, '_>>,
) -> TypeTarget<'a> {
    let Symbol::Callable(enter_fn) = resolver.resolve_member(receiver, callee, owner, at) else {
        return receiver.clone();
    };
    let returned = if callee == "__aenter__" {
        index.async_return_type(enter_fn)
    } else {
        index.return_type(enter_fn, trace)
    };
    returned.cloned().unwrap_or(TypeTarget::Unknown)
}

pub(in crate::linker) fn synthetic_member_result<'a>(
    index: &(impl ValueFlowLookup<'a> + ?Sized),
    owner: &'a Node,
    receiver: &TypeTarget<'a>,
    callee: &str,
    at: SourcePosition,
    resolver: &dyn SemanticResolver<'a>,
    trace: Option<&ReadTrace<'a, '_>>,
) -> Option<TypeTarget<'a>> {
    if owner.language != crate::models::tags::LanguageId::Python {
        return None;
    }
    if callee == "__truediv__" && is_pathlib_target(receiver) {
        return Some(receiver.clone());
    }
    if callee == "__slice__"
        && matches!(
            receiver,
            TypeTarget::Builtin(name)
                if matches!(name.as_str(), "str" | "bytes" | "bytearray" | "list" | "tuple")
        )
    {
        return Some(receiver.clone());
    }
    if callee == "__call__" {
        return callable_target_return(index, receiver, owner, at, resolver, trace).cloned();
    }
    if matches!(callee, "__enter__" | "__aenter__")
        && !matches!(receiver, TypeTarget::Unknown | TypeTarget::Ambiguous)
    {
        return Some(enter_member_result(
            index, owner, receiver, callee, at, resolver, trace,
        ));
    }
    if is_pathlib_target(receiver) {
        let mut method = callee;
        while let Some(rest) = method.strip_prefix("parent.") {
            method = rest;
        }
        return match method {
            "parent" | "resolve" | "absolute" | "expanduser" | "joinpath" | "with_name"
            | "with_stem" | "with_suffix" => Some(receiver.clone()),
            "read_text" | "as_posix" | "as_uri" => Some(TypeTarget::Builtin("str".to_owned())),
            "read_bytes" => Some(TypeTarget::Builtin("bytes".to_owned())),
            _ => None,
        };
    }
    if let TypeTarget::Local(class) = receiver {
        if let Some(target) =
            chained_field_member_result(index, owner, class, callee, at, resolver, trace)
        {
            return Some(target);
        }
    }
    synthetic_property_result(owner, receiver, callee)
        .or_else(|| third_party_origin(owner, receiver))
}
