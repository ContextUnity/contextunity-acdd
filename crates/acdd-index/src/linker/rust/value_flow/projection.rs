//! Structural Rust projections applied to closures, mapped adapters, and indexing.

use super::adapters::receiver_matches;
use super::members::{clone_shared_reference, deref_target, is_deref_smart_pointer, project};
use super::primitives::{iter_of, opt_wrap, reference, referent};
use crate::linker::value_flow::types::{
    import_path, RustWrapperKind, SemanticResolver, TypeTarget,
};

pub(in crate::linker) fn project_structural<'a>(
    receiver: &TypeTarget<'a>,
    operation: crate::semantic::types::model::RustProjection,
    resolver: &dyn SemanticResolver<'a>,
) -> Option<TypeTarget<'a>> {
    use crate::semantic::types::model::RustProjection;
    let (target, borrowed, mutable) = referent(receiver);
    let sees_through_deref = !matches!(
        operation,
        RustProjection::Vector
            | RustProjection::Some
            | RustProjection::Ok
            | RustProjection::ClosureMap
            | RustProjection::ClosureMapOr
            | RustProjection::ClosureAndThen
            | RustProjection::ClosureFilterMap
            | RustProjection::ClosureFlatMap
            | RustProjection::FlatMapItem
            | RustProjection::ClosureRow
            | RustProjection::IdentitySome
            | RustProjection::Dereference
    );
    if let TypeTarget::RustDeref {
        wrapper,
        target: inner,
    } = target
    {
        if sees_through_deref && (is_deref_smart_pointer(wrapper) || *wrapper == "Range") {
            return project_structural(inner, operation, resolver);
        }
    }
    match operation {
        RustProjection::Vector => Some(TypeTarget::RustCollection {
            item: Box::new(receiver.clone()),
        }),
        RustProjection::Some => Some(opt_wrap(receiver.clone())),
        RustProjection::Ok => Some(TypeTarget::RustWrapper {
            wrapper: RustWrapperKind::Result,
            ok: Box::new(receiver.clone()),
            err: None,
        }),
        RustProjection::ClosureMap | RustProjection::ClosureMapOr => match target {
            TypeTarget::RustTuple(items) => project_closure_tuple(items, operation),
            _ => None,
        },
        RustProjection::ClosureAndThen => Some(match target {
            TypeTarget::RustWrapper { .. } => target.clone(),
            _ => TypeTarget::Unknown,
        }),
        RustProjection::ClosureFilterMap => Some(iter_of(unwrap_filter_map_item(receiver))),
        RustProjection::ClosureFlatMap => Some(iter_of(unwrap_flat_map_item(receiver))),
        RustProjection::FlatMapItem => Some(unwrap_flat_map_item(receiver)),
        RustProjection::ClosureRow => Some(match target {
            TypeTarget::External { module, .. }
                if matches!(
                    module.replace("::", ".").as_str(),
                    "rusqlite.Connection" | "rusqlite.Statement" | "rusqlite.Transaction"
                ) =>
            {
                TypeTarget::External {
                    module: "rusqlite::Row".to_owned(),
                    import_line: 0,
                }
            }
            _ => TypeTarget::Unknown,
        }),
        RustProjection::FilterEntryItem
        | RustProjection::IteratorItem
        | RustProjection::LocalKey
        | RustProjection::ErrorPayload
        | RustProjection::IdentitySome => {
            project_item_or_payload(receiver, target, operation, borrowed, resolver)
        }
        RustProjection::Index
        | RustProjection::ElementIndex
        | RustProjection::RangeSlice
        | RustProjection::GetRange => project_index(target, operation),
        RustProjection::Dereference => {
            if let TypeTarget::RustReference { target, .. } = receiver {
                Some((**target).clone())
            } else {
                deref_target(target, resolver)
            }
        }
        _ => project_mapped(target, operation, borrowed, mutable),
    }
}

fn project_iterator_item<'a>(
    receiver: &TypeTarget<'a>,
    target: &TypeTarget<'a>,
    resolver: &dyn SemanticResolver<'a>,
) -> Option<TypeTarget<'a>> {
    match target {
        TypeTarget::RustIterator { item } | TypeTarget::RustWrapper { ok: item, .. } => {
            Some((**item).clone())
        }
        TypeTarget::RustCollection { item }
        | TypeTarget::RustSlice { item }
        | TypeTarget::RustTypedContainer { item, .. } => Some(reference(item, false)),
        _ => match project(receiver, "into_iter", resolver) {
            Some(TypeTarget::RustIterator { item }) => Some(*item),
            _ => None,
        },
    }
}

fn project_item_or_payload<'a>(
    receiver: &TypeTarget<'a>,
    target: &TypeTarget<'a>,
    operation: crate::semantic::types::model::RustProjection,
    borrowed: bool,
    resolver: &dyn SemanticResolver<'a>,
) -> Option<TypeTarget<'a>> {
    use crate::semantic::types::model::RustProjection;
    match operation {
        RustProjection::FilterEntryItem => match target {
            TypeTarget::RustIterator { item } => Some(match item.as_ref() {
                TypeTarget::RustWrapper { ok, .. } => (**ok).clone(),
                other => other.clone(),
            }),
            _ if receiver_matches(target, &["ignore::WalkBuilder"]) => Some(TypeTarget::External {
                module: "ignore::DirEntry".to_owned(),
                import_line: 0,
            }),
            _ => None,
        },
        RustProjection::IteratorItem => project_iterator_item(receiver, target, resolver),
        RustProjection::LocalKey => match target {
            TypeTarget::RustDeref {
                wrapper: "LocalKey",
                target: inner,
            } => match inner.as_ref() {
                TypeTarget::RustTuple(items) => items.first().map(|inner| reference(inner, false)),
                _ => None,
            },
            _ => None,
        },
        RustProjection::ErrorPayload => match target {
            TypeTarget::RustWrapper { err, .. } => {
                Some(err.as_deref().cloned().unwrap_or(TypeTarget::Unknown))
            }
            _ => None,
        },
        RustProjection::IdentitySome => Some(
            if !borrowed
                && matches!(
                    target,
                    TypeTarget::RustWrapper {
                        wrapper: RustWrapperKind::Option,
                        ..
                    }
                )
            {
                target.clone()
            } else {
                TypeTarget::Unknown
            },
        ),
        _ => None,
    }
}

fn project_mapped_scalar<'a>(
    target: &TypeTarget<'a>,
    operation: crate::semantic::types::model::RustProjection,
    borrowed: bool,
) -> Option<TypeTarget<'a>> {
    use crate::semantic::types::model::RustProjection;
    match operation {
        RustProjection::MapTrim | RustProjection::MapString => {
            let name = if operation == RustProjection::MapTrim {
                "str"
            } else {
                "String"
            };
            let result = TypeTarget::Builtin(name.to_owned());
            match target {
                TypeTarget::RustWrapper { wrapper, err, .. } => Some(TypeTarget::RustWrapper {
                    wrapper: *wrapper,
                    ok: Box::new(result),
                    err: err.clone(),
                }),
                TypeTarget::RustIterator { .. } => Some(iter_of(result)),
                _ => None,
            }
        }
        RustProjection::UnwrapOrStr | RustProjection::MapOrStr => match target {
            TypeTarget::RustWrapper { .. } if operation == RustProjection::MapOrStr => {
                Some(TypeTarget::Builtin("str".to_owned()))
            }
            TypeTarget::RustWrapper { ok, .. } if !borrowed => {
                Some(if matches!(ok.as_ref(), TypeTarget::Unknown) {
                    TypeTarget::Builtin("str".to_owned())
                } else {
                    (**ok).clone()
                })
            }
            _ => None,
        },
        RustProjection::MapAsStr
        | RustProjection::MapU64
        | RustProjection::MapI64
        | RustProjection::MapBool
        | RustProjection::MapPathStr => {
            let name = match operation {
                RustProjection::MapU64 => "u64",
                RustProjection::MapI64 => "i64",
                RustProjection::MapBool => "bool",
                _ => "str",
            };
            let result = TypeTarget::Builtin(name.to_owned());
            let result = if operation == RustProjection::MapPathStr {
                reference(&result, false)
            } else {
                result
            };
            match target {
                TypeTarget::RustWrapper { .. } => Some(opt_wrap(result)),
                TypeTarget::RustIterator { .. } => Some(iter_of(result)),
                _ => None,
            }
        }
        _ => None,
    }
}

fn project_mapped<'a>(
    target: &TypeTarget<'a>,
    operation: crate::semantic::types::model::RustProjection,
    borrowed: bool,
    mutable: bool,
) -> Option<TypeTarget<'a>> {
    use crate::semantic::types::model::RustProjection;
    match operation {
        RustProjection::MapTrim
        | RustProjection::MapString
        | RustProjection::UnwrapOrStr
        | RustProjection::MapOrStr
        | RustProjection::MapAsStr
        | RustProjection::MapU64
        | RustProjection::MapI64
        | RustProjection::MapBool
        | RustProjection::MapPathStr => project_mapped_scalar(target, operation, borrowed),
        RustProjection::MapPathBuf | RustProjection::MapCloned => match target {
            TypeTarget::RustWrapper { wrapper, ok, err } => Some(TypeTarget::RustWrapper {
                wrapper: *wrapper,
                ok: Box::new(if operation == RustProjection::MapCloned {
                    referent(ok).0.clone()
                } else {
                    TypeTarget::Builtin("PathBuf".to_owned())
                }),
                err: err.clone(),
            }),
            TypeTarget::RustIterator { item } => Some(if operation == RustProjection::MapPathBuf {
                iter_of(TypeTarget::Builtin("PathBuf".to_owned()))
            } else if !borrowed || mutable {
                clone_shared_reference(item).map_or(TypeTarget::Unknown, iter_of)
            } else {
                TypeTarget::Unknown
            }),
            _ => None,
        },
        RustProjection::FilterMapOk => match target {
            TypeTarget::RustIterator { item } => Some(match item.as_ref() {
                TypeTarget::RustWrapper {
                    wrapper: RustWrapperKind::Result,
                    ok,
                    ..
                } => iter_of((**ok).clone()),
                _ => TypeTarget::Unknown,
            }),
            _ => None,
        },
        RustProjection::MapArray | RustProjection::MapObject | RustProjection::MapTomlTable => {
            let TypeTarget::RustWrapper { .. } = target else {
                return None;
            };
            let json = TypeTarget::External {
                module: "serde_json::Value".to_owned(),
                import_line: 0,
            };
            let inner = match operation {
                RustProjection::MapArray => TypeTarget::RustCollection {
                    item: Box::new(json),
                },
                RustProjection::MapTomlTable => TypeTarget::External {
                    module: "toml::Table".to_owned(),
                    import_line: 0,
                },
                _ => TypeTarget::RustDeref {
                    wrapper: "HashMap",
                    target: Box::new(TypeTarget::RustTuple(vec![
                        TypeTarget::Builtin("String".to_owned()),
                        json,
                    ])),
                },
            };
            Some(opt_wrap(reference(&inner, false)))
        }
        _ => None,
    }
}

fn project_index<'a>(
    target: &TypeTarget<'a>,
    operation: crate::semantic::types::model::RustProjection,
) -> Option<TypeTarget<'a>> {
    use crate::semantic::types::model::RustProjection;
    let keyed = matches!(
        operation,
        RustProjection::Index | RustProjection::ElementIndex
    );
    match target {
        TypeTarget::RustDeref {
            wrapper: "HashMap" | "BTreeMap" | "IndexMap",
            target,
        } if keyed => match target.as_ref() {
            TypeTarget::RustTuple(pair) => pair.get(1).cloned(),
            _ => None,
        },
        TypeTarget::RustCollection { item }
        | TypeTarget::RustSlice { item }
        | TypeTarget::RustTypedContainer { item, .. } => match operation {
            RustProjection::ElementIndex => Some((**item).clone()),
            RustProjection::RangeSlice => Some(TypeTarget::RustSlice { item: item.clone() }),
            RustProjection::GetRange => {
                Some(opt_wrap(TypeTarget::RustSlice { item: item.clone() }))
            }
            _ => None,
        },
        TypeTarget::Builtin(name) if !keyed && matches!(name.as_str(), "str" | "String") => {
            let target = TypeTarget::Builtin("str".to_owned());
            Some(if operation == RustProjection::GetRange {
                opt_wrap(target)
            } else {
                target
            })
        }
        TypeTarget::External { module, .. } if keyed => match import_path(module).as_ref() {
            "std.collections.HashMap"
            | "hashbrown.HashMap"
            | "std.collections.BTreeMap"
            | "indexmap.IndexMap" => Some(TypeTarget::Unknown),
            "serde_json.Map" | "serde_json.map.Map" => Some(TypeTarget::External {
                module: "serde_json::Value".to_owned(),
                import_line: 0,
            }),
            "toml.Table" | "toml.map.Map" => Some(TypeTarget::External {
                module: "toml::Value".to_owned(),
                import_line: 0,
            }),
            "serde_json.Value" | "serde_yaml.Value" | "toml.Value" => Some(target.clone()),
            _ => None,
        },
        _ => None,
    }
}

fn project_closure_tuple<'a>(
    items: &[TypeTarget<'a>],
    operation: crate::semantic::types::model::RustProjection,
) -> Option<TypeTarget<'a>> {
    use crate::semantic::types::model::RustProjection;
    let mut recv = referent(items.first()?).0;
    while let TypeTarget::RustDeref {
        wrapper,
        target: inner,
    } = recv
    {
        if !is_deref_smart_pointer(wrapper) {
            break;
        }
        recv = referent(inner).0;
    }
    let mapped = items.get(1)?;
    let default = items.get(2);
    let is_seq = matches!(
        recv,
        TypeTarget::RustIterator { .. }
            | TypeTarget::RustCollection { .. }
            | TypeTarget::RustSlice { .. }
            | TypeTarget::RustDeref {
                wrapper: "Range",
                ..
            }
    ) || matches!(recv, TypeTarget::External { module, .. } if import_path(module).as_ref() == "std.fs.ReadDir");
    match operation {
        RustProjection::ClosureMap => match recv {
            TypeTarget::RustWrapper { wrapper, err, .. } => Some(TypeTarget::RustWrapper {
                wrapper: *wrapper,
                ok: Box::new(mapped.clone()),
                err: err.clone(),
            }),
            _ if is_seq => Some(TypeTarget::RustIterator {
                item: Box::new(mapped.clone()),
            }),
            _ => None,
        },
        RustProjection::ClosureMapOr if matches!(recv, TypeTarget::RustWrapper { .. }) => {
            if !matches!(mapped, TypeTarget::Unknown) {
                return Some(mapped.clone());
            }
            Some(
                default
                    .filter(|d| !matches!(d, TypeTarget::Unknown))
                    .cloned()
                    .unwrap_or(TypeTarget::Unknown),
            )
        }
        _ => None,
    }
}

fn unwrap_filter_map_item<'a>(mapped: &TypeTarget<'a>) -> TypeTarget<'a> {
    match mapped {
        TypeTarget::RustWrapper { ok, .. } => (**ok).clone(),
        _ => reference(&TypeTarget::Unknown, false),
    }
}

fn unwrap_flat_map_item<'a>(mapped: &TypeTarget<'a>) -> TypeTarget<'a> {
    match referent(mapped).0 {
        TypeTarget::RustIterator { item }
        | TypeTarget::RustCollection { item }
        | TypeTarget::RustSlice { item }
        | TypeTarget::RustWrapper { ok: item, .. } => (**item).clone(),
        TypeTarget::External { module, .. } if import_path(module).as_ref() == "std.fs.ReadDir" => {
            TypeTarget::RustWrapper {
                wrapper: RustWrapperKind::Result,
                ok: Box::new(TypeTarget::External {
                    module: "std::fs::DirEntry".to_owned(),
                    import_line: 0,
                }),
                err: Some(Box::new(TypeTarget::External {
                    module: "std::io::Error".to_owned(),
                    import_line: 0,
                })),
            }
        }
        _ => reference(&TypeTarget::Unknown, false),
    }
}
