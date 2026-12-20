//! Rust-only wrapper and reference projection rules used by the shared reducer.

use crate::linker::value_flow::types::{SemanticResolver, Symbol, TypeTarget};
use crate::{models::Node, semantic::types::model::ValueExpr};
use hashbrown::HashMap;

mod adapters;
mod applied;
mod constructors;
mod members;
mod primitives;
mod projection;

pub(in crate::linker) use adapters::{declared_adapter_result, is_adapter};
pub(in crate::linker) use applied::resolve_applied;
pub(in crate::linker) use constructors::{constructor_result, deserializer_result};
use members::is_deref_smart_pointer;
pub(in crate::linker) use members::{project, unwrap_payload};
pub(in crate::linker) use primitives::referent;
pub(in crate::linker) use projection::project_structural;

pub(in crate::linker) fn local_class<'a>(mut target: &TypeTarget<'a>) -> Option<&'a Node> {
    loop {
        match target {
            TypeTarget::RustReference { target: inner, .. } => target = inner,
            TypeTarget::RustDeref {
                wrapper,
                target: inner,
            } if is_deref_smart_pointer(wrapper) => target = inner,
            _ => break,
        }
    }
    match target {
        TypeTarget::Local(node) => Some(*node),
        _ => None,
    }
}

pub(in crate::linker) fn callback_receiver<'a>(
    mut receiver: &TypeTarget<'a>,
    method: &str,
    arg_index: usize,
) -> Option<TypeTarget<'a>> {
    let valid_arg =
        arg_index == 0 || (arg_index == 1 && matches!(method, "map_or" | "map_or_else"));
    if !valid_arg {
        return None;
    }
    while matches!(receiver, TypeTarget::RustReference { .. })
        || matches!(receiver, TypeTarget::RustDeref { wrapper, .. } if *wrapper != "LocalKey")
    {
        match receiver {
            TypeTarget::RustReference { target, .. } | TypeTarget::RustDeref { target, .. } => {
                receiver = target
            }
            _ => break,
        }
    }
    match receiver {
        TypeTarget::RustDeref {
            wrapper: "LocalKey",
            target,
        } if matches!(method, "with" | "try_with") => Some(match target.as_ref() {
            TypeTarget::RustTuple(items) => {
                items
                    .first()
                    .map_or(TypeTarget::Unknown, |inner| TypeTarget::RustReference {
                        mutable: false,
                        target: Box::new(inner.clone()),
                    })
            }
            _ => TypeTarget::Unknown,
        }),
        TypeTarget::Promise(inner) if matches!(method, "then" | "finally") => {
            Some(if method == "then" {
                (**inner).clone()
            } else {
                TypeTarget::Unknown
            })
        }
        TypeTarget::Collection { item, .. }
            if crate::languages::programming::rust::grammar::COLLECTION_CALLBACKS
                .contains(&method) =>
        {
            Some((**item).clone())
        }
        TypeTarget::RustIterator { item }
        | TypeTarget::RustCollection { item }
        | TypeTarget::RustSlice { item }
        | TypeTarget::RustTypedContainer { item, .. }
            if crate::languages::programming::rust::grammar::COLLECTION_CALLBACKS
                .contains(&method) =>
        {
            Some((**item).clone())
        }
        TypeTarget::RustWrapper { ok, .. }
            if matches!(
                method,
                "map"
                    | "and_then"
                    | "inspect"
                    | "filter"
                    | "is_some_and"
                    | "is_none_or"
                    | "ok_or_else"
                    | "map_or"
                    | "map_or_else"
            ) =>
        {
            Some((**ok).clone())
        }
        TypeTarget::RustWrapper { err: Some(err), .. }
            if matches!(method, "map_err" | "or_else" | "inspect_err") =>
        {
            Some((**err).clone())
        }
        _ => None,
    }
}

pub(in crate::linker) fn evaluate_language_value<'a>(
    linker: &dyn crate::languages::profile::LanguageLinker,
    eval: &crate::languages::profile::value_flow::CallEvalContext<'_, 'a, '_>,
    expression: &ValueExpr,
    limits: crate::linker::value_flow::SemanticLimits,
    evaluate: &dyn Fn(&ValueExpr) -> TypeTarget<'a>,
    payload: &dyn Fn(&ValueExpr) -> TypeTarget<'a>,
    join: &dyn Fn(Vec<TypeTarget<'a>>) -> TypeTarget<'a>,
) -> Option<TypeTarget<'a>> {
    use crate::languages::profile::value_flow::LanguageValueProjection as Projection;
    use crate::semantic::types::model::RustProjection;

    let (value, member, operation) = match expression {
        ValueExpr::RustClosure => return Some(TypeTarget::RustClosure),
        ValueExpr::RustField { value, member } => (
            value.as_ref(),
            member.as_str(),
            Projection::Field(member.clone()),
        ),
        ValueExpr::RustProject { value, operation } => {
            let projection = match operation {
                RustProjection::GenericCall => Projection::GenericCall,
                RustProjection::Array => Projection::Array,
                RustProjection::Tuple => Projection::Tuple,
                RustProjection::BranchJoin => Projection::BranchJoin,
                RustProjection::Reference { mutable } => {
                    Projection::Reference { mutable: *mutable }
                }
                special => {
                    if !linker.structural_operation_admitted(
                        eval.owner,
                        *special,
                        eval.at,
                        eval.resolver,
                    ) {
                        return Some(TypeTarget::Unknown);
                    }
                    return Some(
                        linker
                            .structural_value(&evaluate(value), *special, eval.resolver)
                            .unwrap_or(TypeTarget::Unknown),
                    );
                }
            };
            (value.as_ref(), "", projection)
        }
        ValueExpr::Project { value, member } => (
            value.as_ref(),
            member.as_str(),
            linker.value_projection(member)?,
        ),
        _ => return None,
    };
    match operation {
        Projection::GenericCall => {
            let ValueExpr::BranchJoin { alternatives } = value else {
                return Some(TypeTarget::Unknown);
            };
            let [call @ ValueExpr::Call { callee, .. }, ValueExpr::Annotated { type_expr }] =
                alternatives.as_slice()
            else {
                return Some(TypeTarget::Unknown);
            };
            Some(
                linker
                    .deserialize_value(
                        eval.owner,
                        callee,
                        type_expr,
                        eval.at,
                        eval.resolver,
                        limits,
                    )
                    .unwrap_or_else(|| evaluate(call)),
            )
        }
        Projection::Array | Projection::Tuple | Projection::BranchJoin => {
            let ValueExpr::BranchJoin { alternatives } = value else {
                return Some(TypeTarget::Unknown);
            };
            let mut items = alternatives.iter().map(evaluate);
            Some(match operation {
                Projection::Tuple => TypeTarget::RustTuple(items.collect()),
                Projection::BranchJoin => join(items.collect()),
                _ => {
                    let item = items.next().unwrap_or(TypeTarget::Unknown);
                    let same = items
                        .all(|other| crate::linker::value_flow::types::same_target(&item, &other));
                    TypeTarget::RustCollection {
                        item: Box::new(if same { item } else { TypeTarget::Unknown }),
                    }
                }
            })
        }
        Projection::Reference { mutable } => Some(TypeTarget::RustReference {
            target: Box::new(evaluate(value)),
            mutable,
        }),
        Projection::Field(field) => {
            let source = if matches!(value, ValueExpr::Alias { name } if name == "self")
                && linker.lexical_receiver_field(eval.owner, "self")
            {
                crate::linker::value_flow::types::symbol_type(eval.resolver.resolve_symbol(
                    eval.owner,
                    "Self",
                    eval.at,
                    crate::linker::value_flow::SymbolRole::Type,
                ))
            } else {
                evaluate(value)
            };
            if let TypeTarget::RustTuple(items) = linker.unwrap_reference(&source) {
                return Some(
                    field
                        .parse::<usize>()
                        .ok()
                        .and_then(|index| items.get(index))
                        .cloned()
                        .unwrap_or(TypeTarget::Unknown),
                );
            }
            let opaque = matches!(
                &source,
                TypeTarget::External { .. } | TypeTarget::Builtin(_)
            );
            Some(
                linker
                    .local_receiver_class(&source)
                    .and_then(|class| eval.index.field_type(class, &field, eval.trace))
                    .cloned()
                    .or_else(|| {
                        opaque
                            .then(|| {
                                eval.resolver
                                    .resolve_member_result(&source, &field, eval.owner, eval.at)
                            })
                            .flatten()
                    })
                    .unwrap_or(TypeTarget::Unknown),
            )
        }
        Projection::Adapter => Some(evaluate_member_call(
            linker, eval, value, member, evaluate, payload,
        )),
    }
}

fn evaluate_member_call<'a>(
    linker: &dyn crate::languages::profile::LanguageLinker,
    eval: &crate::languages::profile::value_flow::CallEvalContext<'_, 'a, '_>,
    value: &ValueExpr,
    member: &str,
    evaluate: &dyn Fn(&ValueExpr) -> TypeTarget<'a>,
    payload: &dyn Fn(&ValueExpr) -> TypeTarget<'a>,
) -> TypeTarget<'a> {
    let receiver = evaluate(value);
    let payload_or_unknown = || {
        let unwraps = matches!(member, "?" | "unwrap" | "expect");
        let wrapper = match &receiver {
            TypeTarget::Unknown => true,
            TypeTarget::Builtin(name) => name == "Option" || name == "Result",
            _ => false,
        };
        if unwraps && wrapper {
            payload(value)
        } else {
            TypeTarget::Unknown
        }
    };
    if let Some(projected) = linker.adapter_value(&receiver, member, eval.resolver) {
        return if matches!(projected, TypeTarget::Unknown) {
            payload_or_unknown()
        } else {
            projected
        };
    }
    let member_result =
        || linker.member_call_result(&receiver, member, eval.owner, eval.at, eval.resolver);
    if member != "?" {
        if let Symbol::Callable(callable) = eval
            .resolver
            .resolve_member(&receiver, member, eval.owner, eval.at)
        {
            if let Some(trace) = eval.trace {
                trace.returned(callable.id.as_str());
            }
            return eval
                .index
                .return_type(callable, None)
                .filter(|target| !matches!(target, TypeTarget::Unknown))
                .cloned()
                .or_else(member_result)
                .unwrap_or(TypeTarget::Unknown);
        }
    }
    member_result().unwrap_or_else(payload_or_unknown)
}

pub(in crate::linker) fn join_targets<'a>(
    targets: &[TypeTarget<'a>],
    join: &dyn Fn(Vec<TypeTarget<'a>>) -> TypeTarget<'a>,
) -> Option<TypeTarget<'a>> {
    use crate::linker::value_flow::RustWrapperKind;
    if let TypeTarget::RustTuple(first) = targets.first()? {
        if targets.iter().all(
            |target| matches!(target, TypeTarget::RustTuple(items) if items.len() == first.len()),
        ) {
            let joined = (0..first.len())
                .map(|index| {
                    join(
                        targets
                            .iter()
                            .filter_map(|target| match target {
                                TypeTarget::RustTuple(items) => Some(items[index].clone()),
                                _ => None,
                            })
                            .collect(),
                    )
                })
                .collect();
            return Some(TypeTarget::RustTuple(joined));
        }
    }
    let is_option = |target: &TypeTarget<'a>| {
        matches!(
            target,
            TypeTarget::RustWrapper {
                wrapper: RustWrapperKind::Option,
                ..
            }
        )
    };
    if targets.iter().any(is_option)
        && targets.iter().all(|target| {
            is_option(target)
                || matches!(target, TypeTarget::Unknown)
                || matches!(target, TypeTarget::Builtin(name) if name == "Option")
        })
    {
        let payloads = targets
            .iter()
            .filter_map(|target| match target {
                TypeTarget::RustWrapper { ok, .. } => Some((**ok).clone()),
                _ => None,
            })
            .collect();
        return Some(TypeTarget::RustWrapper {
            wrapper: RustWrapperKind::Option,
            ok: Box::new(join(payloads)),
            err: None,
        });
    }
    if targets.iter().all(|target| {
        matches!(
            target,
            TypeTarget::RustWrapper {
                wrapper: RustWrapperKind::Result,
                ..
            }
        )
    }) {
        let mut oks = Vec::with_capacity(targets.len());
        let mut errs = Vec::with_capacity(targets.len());
        for target in targets {
            if let TypeTarget::RustWrapper { ok, err, .. } = target {
                oks.push((**ok).clone());
                errs.extend(err.as_deref().cloned());
            }
        }
        let err = (errs.len() == oks.len()).then(|| Box::new(join(errs)));
        return Some(TypeTarget::RustWrapper {
            wrapper: RustWrapperKind::Result,
            ok: Box::new(join(oks)),
            err,
        });
    }
    None
}

pub(in crate::linker) fn project_deref_fields<'a>(
    fields: &mut HashMap<&'a str, HashMap<String, TypeTarget<'a>>>,
    owners: &[&'a Node],
    resolver: &dyn SemanticResolver<'a>,
) {
    let mut projected = Vec::new();
    for owner in owners.iter().filter(|owner| {
        owner.language == crate::models::tags::LanguageId::Rust
            && owner.kind == crate::models::tags::NodeKind::Struct
    }) {
        let mut target = *owner;
        for _ in 0..64 {
            let Some(next) = resolver.deref_target(target) else {
                break;
            };
            if let Some(inherited) = fields.get(next.id.as_str()) {
                for (name, value) in inherited {
                    projected.push((owner.id.as_str(), name.clone(), value.clone()));
                }
            }
            target = next;
        }
    }
    for (owner, name, value) in projected {
        fields
            .entry(owner)
            .or_default()
            .entry(name)
            .or_insert(value);
    }
}

pub(in crate::linker) fn rust_visible(owner: &Node, candidate: &Node) -> Option<bool> {
    if candidate.language == crate::models::tags::LanguageId::Rust
        && candidate.kind == crate::models::tags::NodeKind::Impl
    {
        Some(false)
    } else if owner.language == crate::models::tags::LanguageId::Rust {
        Some(true)
    } else {
        None
    }
}

pub(in crate::linker) fn reference_target<'target, 'node>(
    target: &'target TypeTarget<'node>,
) -> Option<&'target TypeTarget<'node>> {
    match target {
        TypeTarget::RustReference { target, .. } => Some(target),
        _ => None,
    }
}
