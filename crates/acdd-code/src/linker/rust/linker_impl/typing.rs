//! Rust type-annotation, applied-type, and adapter-result resolution used by `RustLinker`.

use crate::languages::profile::language_profile::LanguageProfile;
use crate::linker::profile::traits::LanguageLinker;
use crate::linker::value_flow::{
    resolve_type, RustWrapperKind, SemanticLimits, SemanticResolver, Symbol, TypeTarget,
};
use crate::models::Node;
use crate::semantic::types::primitives::{SourcePosition, TypeAnnotation, TypeExpr};

pub(super) fn member_call_result<'a>(
    linker: &impl LanguageLinker,
    receiver: &TypeTarget<'a>,
    member: &str,
    owner: &'a Node,
    at: SourcePosition,
    resolver: &dyn SemanticResolver<'a>,
) -> Option<TypeTarget<'a>> {
    match resolver.resolve_member_result(receiver, member, owner, at) {
        Some(
            target @ (TypeTarget::RustWrapper { .. }
            | TypeTarget::RustIterator { .. }
            | TypeTarget::RustTuple(_)),
        ) => Some(target),
        _ => linker
            .declared_adapter_value(receiver, member, owner, at, resolver)
            .or_else(|| {
                let base = match receiver {
                    TypeTarget::RustReference { target, .. } => target.as_ref(),
                    other => other,
                };
                let TypeTarget::Local(_) = base else {
                    return None;
                };
                let Symbol::Callable(callable) = resolver.resolve_member(base, member, owner, at)
                else {
                    return None;
                };
                resolver
                    .value_flow(callable)
                    .and_then(|flow| flow.return_type.as_ref())
                    .filter(|ret| matches!(ret, TypeExpr::Named { name } if name == "Self"))
                    .map(|_| base.clone())
            }),
    }
}

pub(super) fn project_applied_return<'a>(
    name: &str,
    first: &TypeTarget<'a>,
    second: &mut dyn FnMut() -> Option<TypeTarget<'a>>,
) -> Option<TypeTarget<'a>> {
    Some(match name {
        "Option" => TypeTarget::RustWrapper {
            wrapper: RustWrapperKind::Option,
            ok: Box::new(first.clone()),
            err: None,
        },
        "Result" => TypeTarget::RustWrapper {
            wrapper: RustWrapperKind::Result,
            ok: Box::new(first.clone()),
            err: second().map(Box::new),
        },
        "Iterator" => TypeTarget::RustIterator {
            item: Box::new(first.clone()),
        },
        "Vec" => TypeTarget::RustCollection {
            item: Box::new(first.clone()),
        },
        "Box" | "Arc" | "Rc" | "Cow" => TypeTarget::RustDeref {
            wrapper: match name {
                "Box" => "Box",
                "Arc" => "Arc",
                "Rc" => "Rc",
                _ => "Cow",
            },
            target: Box::new(first.clone()),
        },
        "VecDeque" | "HashSet" | "BTreeSet" => TypeTarget::RustTypedContainer {
            base: match name {
                "VecDeque" => "VecDeque",
                "HashSet" => "HashSet",
                _ => "BTreeSet",
            },
            item: Box::new(first.clone()),
        },
        "Slice" => TypeTarget::RustSlice {
            item: Box::new(first.clone()),
        },
        _ => return None,
    })
}

pub(super) fn admits_external_generic_annotation(
    profile: Option<&dyn LanguageProfile>,
    annotation: &TypeExpr,
    head: &str,
    module: &str,
) -> bool {
    !(has_generic_args(annotation)
        && !matches!(module.split("::").next(), Some("std" | "core" | "alloc"))
        && !profile.is_some_and(|p| p.builtin_generic(head)))
}

pub(in crate::linker::rust) fn has_generic_args(annotation: &TypeExpr) -> bool {
    matches!(annotation, TypeExpr::Path { args, .. } if !args.is_empty())
}

pub(super) fn resolve_special_type_expr<'a>(
    owner: &'a Node,
    expression: &TypeExpr,
    at: SourcePosition,
    resolver: &dyn SemanticResolver<'a>,
    limits: SemanticLimits,
) -> Option<TypeTarget<'a>> {
    match expression {
        TypeExpr::Range { item } => Some(TypeTarget::RustDeref {
            wrapper: "Range",
            target: Box::new(TypeTarget::RustIterator {
                item: Box::new(resolve_type(owner, item, at, resolver, limits)),
            }),
        }),
        TypeExpr::Array { item } => Some(TypeTarget::RustSlice {
            item: Box::new(resolve_type(owner, item, at, resolver, limits)),
        }),
        TypeExpr::Applied { base, args } if base == "()" => Some(TypeTarget::RustTuple(
            args.iter()
                .map(|i| resolve_type(owner, i, at, resolver, limits))
                .collect(),
        )),
        TypeExpr::Applied { base, args } if matches!(base.as_str(), "&" | "&mut") => {
            Some(match args.as_slice() {
                [target] => match resolve_type(owner, target, at, resolver, limits) {
                    inner @ TypeTarget::External { .. } => inner,
                    inner => TypeTarget::RustReference {
                        mutable: base == "&mut",
                        target: Box::new(inner),
                    },
                },
                _ => TypeTarget::Unknown,
            })
        }
        _ => None,
    }
}

/// The declared type of a parameter in the shape `resolve_type` reads: references wrap the
/// referent, and generic arguments stay applied so wrapper payloads and elements resolve.
pub(super) fn stored_type_expr(annotation: &TypeAnnotation) -> Option<TypeExpr> {
    match &annotation.expr {
        TypeExpr::Path {
            reference: true,
            mutable,
            ..
        } => Some(TypeExpr::Applied {
            base: if *mutable { "&mut" } else { "&" }.to_owned(),
            args: vec![applied_path(&annotation.expr)],
        }),
        TypeExpr::Path { args, .. } if !args.is_empty() => Some(applied_path(&annotation.expr)),
        TypeExpr::Applied { base, .. } if matches!(base.as_str(), "&" | "&mut") => {
            Some(TypeExpr::Applied {
                base: base.clone(),
                args: vec![TypeExpr::Unknown],
            })
        }
        _ => None,
    }
}

fn applied_path(expr: &TypeExpr) -> TypeExpr {
    match expr {
        TypeExpr::Path { segments, args, .. } if args.is_empty() => TypeExpr::Named {
            name: segments.join("."),
        },
        TypeExpr::Path { segments, args, .. } => TypeExpr::Applied {
            base: segments.join("."),
            args: args.iter().map(applied_path).collect(),
        },
        other => other.clone(),
    }
}
