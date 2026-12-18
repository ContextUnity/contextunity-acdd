//! Rust constructor and deserializer return-type evaluation.

use super::adapters::{receiver_matches, synth_return_target};
use super::primitives::{reference, referent};
use crate::linker::value_flow::resolve_type;
use crate::linker::value_flow::types::{
    import_path, ConfiguredReceiverAuthority, ReadTrace, RustWrapperKind, SemanticLimits,
    SemanticResolver, Symbol, SymbolRole, TypeTarget, ValueFlowLookup,
};
use crate::models::Node;
use crate::semantic::types::primitives::{SourcePosition, TypeExpr};

pub(in crate::linker) fn deserializer_result<'a>(
    owner: &'a Node,
    callee: &str,
    payload: &TypeExpr,
    at: SourcePosition,
    resolver: &dyn SemanticResolver<'a>,
    limits: SemanticLimits,
) -> Option<TypeTarget<'a>> {
    let callee = callee.replace("::", ".");
    let origin = if let Some((base, member)) = callee.rsplit_once('.') {
        let Symbol::Type(TypeTarget::External { module, .. }) =
            resolver.resolve_symbol(owner, base, at, SymbolRole::Type)
        else {
            return None;
        };
        format!("{}.{member}", module.replace("::", "."))
    } else {
        let Symbol::Type(TypeTarget::External { module, .. }) =
            resolver.resolve_symbol(owner, &callee, at, SymbolRole::Callable)
        else {
            return None;
        };
        module.replace("::", ".")
    };
    let (package, member) = origin.rsplit_once('.')?;
    if !matches!(
        (package, member),
        (
            "serde_json" | "serde_yaml",
            "from_str" | "from_slice" | "from_reader"
        ) | ("serde_json", "from_value")
            | ("toml", "from_str")
    ) {
        return None;
    }
    let authority = resolver.resolve_member_result(
        &TypeTarget::External {
            module: package.to_owned(),
            import_line: 0,
        },
        member,
        owner,
        at,
    )?;
    if !matches!(
        authority,
        TypeTarget::RustWrapper {
            wrapper: RustWrapperKind::Result,
            ..
        }
    ) && !receiver_matches(
        &authority,
        &["Result", "std::result::Result", "core::result::Result"],
    ) {
        return None;
    }
    let payload = match payload {
        TypeExpr::RustCallArguments { args } => match (member, args.as_slice()) {
            ("from_reader", [_, payload]) => payload,
            ("from_str" | "from_slice" | "from_value", [payload]) => payload,
            _ => &TypeExpr::Unknown,
        },
        _ => &TypeExpr::Unknown,
    };
    Some(TypeTarget::RustWrapper {
        wrapper: RustWrapperKind::Result,
        ok: Box::new(resolve_type(owner, payload, at, resolver, limits)),
        err: Some(Box::new(TypeTarget::External {
            module: format!("{package}::Error"),
            import_line: 0,
        })),
    })
}

fn string_utf8_result(member: &str, owned: bool) -> Option<TypeTarget<'static>> {
    match member {
        "from_utf8" => Some(TypeTarget::RustWrapper {
            wrapper: RustWrapperKind::Result,
            ok: Box::new(if owned {
                TypeTarget::Builtin("String".to_owned())
            } else {
                reference(&TypeTarget::Builtin("str".to_owned()), false)
            }),
            err: Some(Box::new(TypeTarget::External {
                module: if owned {
                    "std::string::FromUtf8Error".to_owned()
                } else {
                    "std::str::Utf8Error".to_owned()
                },
                import_line: 0,
            })),
        }),
        "from_utf8_lossy" => Some(TypeTarget::Builtin("String".to_owned())),
        "from_utf8_unchecked" => Some(if owned {
            TypeTarget::Builtin("String".to_owned())
        } else {
            reference(&TypeTarget::Builtin("str".to_owned()), false)
        }),
        _ => None,
    }
}

fn constructor_local_result<'a>(
    index: &(impl ValueFlowLookup<'a> + ?Sized),
    target: &TypeTarget<'a>,
    (member, callee_clean): (&str, &str),
    owner: &'a Node,
    at: SourcePosition,
    resolver: &dyn SemanticResolver<'a>,
    trace: Option<&ReadTrace<'a, '_>>,
) -> Option<TypeTarget<'a>> {
    let TypeTarget::Local(node) = target else {
        return None;
    };
    if let Some(result) = resolver.resolve_member_result(target, member, owner, at) {
        if !matches!(result, TypeTarget::Unknown) {
            return Some(result);
        }
    }
    let callable = match resolver.resolve_associated_member(target, member, owner, at) {
        Symbol::Callable(callable) => callable,
        _ => match resolver.resolve_symbol(owner, callee_clean, at, SymbolRole::Callable) {
            Symbol::Callable(callable) => callable,
            _ => return None,
        },
    };
    if let Some(result) = index.return_type(callable, trace) {
        if !matches!(result, TypeTarget::Unknown) {
            return Some(result.clone());
        }
    }
    if node.kind == crate::models::tags::NodeKind::Enum
        && callable.kind == crate::models::tags::NodeKind::Constant
        && callable.detail_entry(crate::models::details::NodeDetailKey::RUST_ENUM_VARIANT) == true
    {
        return Some(target.clone());
    }
    if let Some(synth) = callable
        .detail_entry(crate::models::details::NodeDetailKey::RUST_SYNTH_RETURN)
        .as_str()
    {
        if let Some(resolved) = synth_return_target(synth, target) {
            return Some(resolved);
        }
    }
    resolver
        .value_flow(callable)
        .and_then(|flow| flow.return_type.as_ref())
        .filter(|returned| matches!(returned, TypeExpr::Named { name } if name == "Self"))
        .map(|_| target.clone())
}

fn constructor_builtin_result<'a>(
    target: &TypeTarget<'a>,
    name: &str,
    member: &str,
    owner: &'a Node,
    at: SourcePosition,
    resolver: &dyn SemanticResolver<'a>,
) -> Option<TypeTarget<'a>> {
    if matches!(member, "new" | "from" | "with_capacity" | "default") {
        return Some(target.clone());
    }
    if name == "String" {
        if let Some(res) = string_utf8_result(member, true) {
            return Some(res);
        }
    } else if name == "str" {
        if let Some(res) = string_utf8_result(member, false) {
            return Some(res);
        }
    }
    if matches!(member, "from_utf8" | "from_utf8_lossy" | "try_from" | "now") {
        let external = TypeTarget::External {
            module: name.to_owned(),
            import_line: 0,
        };
        if let Some(result) = resolver.resolve_member_result(&external, member, owner, at) {
            return Some(result);
        }
    }
    None
}

pub(in crate::linker) fn constructor_result<'a>(
    index: &(impl ValueFlowLookup<'a> + ?Sized),
    owner: &'a Node,
    callee: &str,
    at: SourcePosition,
    resolver: &dyn SemanticResolver<'a>,
    trace: Option<&ReadTrace<'a, '_>>,
) -> Option<TypeTarget<'a>> {
    if owner.language != crate::models::tags::LanguageId::Rust {
        return None;
    }
    let callee_clean = callee.replace("::", ".");
    let returned = index
        .type_of_expression_tracked(owner, &callee_clean, at, resolver, trace)
        .cloned()
        .unwrap_or(TypeTarget::Unknown);
    if !matches!(returned, TypeTarget::Unknown) {
        return Some(returned);
    }
    let (receiver, member) = callee_clean.rsplit_once('.')?;
    let target = if let Some(t) = index.lookup(owner, receiver, at, trace) {
        referent(t).0.clone()
    } else {
        let Symbol::Type(target) = resolver.resolve_symbol(owner, receiver, at, SymbolRole::Type)
        else {
            return None;
        };
        target
    };
    match &target {
        TypeTarget::Local(_) => {
            return constructor_local_result(
                index,
                &target,
                (member, &callee_clean),
                owner,
                at,
                resolver,
                trace,
            );
        }
        TypeTarget::Builtin(name) => {
            if let Some(res) =
                constructor_builtin_result(&target, name, member, owner, at, resolver)
            {
                return Some(res);
            }
        }
        TypeTarget::External { module, .. } => {
            if let Some(res) =
                external_constructor_result(module, &target, member, owner, at, resolver)
            {
                return res;
            }
        }
        TypeTarget::ConfiguredReceiver {
            authority, origin, ..
        } => {
            let module = match origin.as_ref() {
                TypeTarget::External { module, .. } => Some(module.as_str()),
                _ => match authority.as_ref() {
                    ConfiguredReceiverAuthority::Hierarchy { rule, .. } => {
                        rule.bases.first().map(String::as_str)
                    }
                    _ => None,
                },
            };
            if let Some(module) = module {
                if let Some(res) =
                    external_constructor_result(module, &target, member, owner, at, resolver)
                {
                    return res;
                }
            }
        }
        _ => return None,
    }
    match member {
        "open" | "open_in_memory" | "open_with_flags" | "from_str" | "parse" | "connect"
        | "build" | "try_new" => Some(TypeTarget::RustWrapper {
            wrapper: RustWrapperKind::Result,
            ok: Box::new(target),
            err: None,
        }),
        "new" | "default" | "create" | "current" | "none" => Some(target),
        _ => None,
    }
}

/// Returns `Some(res)` to short-circuit `constructor_result`, or `None` to fall back
/// to generic Rust constructor suffixes for workspace/registered external types.
fn external_constructor_result<'a>(
    module: &str,
    target: &TypeTarget<'a>,
    member: &str,
    owner: &'a Node,
    at: SourcePosition,
    resolver: &dyn SemanticResolver<'a>,
) -> Option<Option<TypeTarget<'a>>> {
    let module_ref = import_path(module.trim_start_matches("::"));
    let Some(crate_name) = module_ref.split('.').next().filter(|s| !s.is_empty()) else {
        return Some(None);
    };
    if matches!(crate_name, "std" | "alloc" | "core") {
        if matches!(member, "new" | "from" | "with_capacity" | "default") {
            return Some(Some(target.clone()));
        }
    } else if !super::super::forwarding::is_registered_cargo_crate(crate_name) {
        // Reject unregistered Cargo crate homonyms before TOML or suffix fallbacks.
        return Some(None);
    }
    if let Some(resolved) = resolver.resolve_member_result(target, member, owner, at) {
        return Some(Some(resolved));
    }
    (!module_ref.contains('.')).then_some(None)
}
