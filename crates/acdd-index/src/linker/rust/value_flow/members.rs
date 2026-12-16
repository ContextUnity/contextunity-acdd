//! Member projections over Rust strings, sequences, wrappers, iterators, and smart pointers.

use super::adapters::is_str_slice_method;
use super::applied::standard_collection;
use super::primitives::{iter_of, opt_wrap, reference, referent};

pub(super) fn is_deref_smart_pointer(wrapper: &str) -> bool {
    matches!(
        wrapper,
        "Box"
            | "Arc"
            | "Rc"
            | "Cow"
            | "MutexGuard"
            | "RwLockReadGuard"
            | "RwLockWriteGuard"
            | "Ref"
            | "RefMut"
    )
}

pub(super) fn clone_shared_reference<'a>(target: &TypeTarget<'a>) -> Option<TypeTarget<'a>> {
    match target {
        TypeTarget::RustReference {
            mutable: false,
            target,
        } => Some((**target).clone()),
        _ => None,
    }
}

pub(super) fn deref_target<'a>(
    target: &TypeTarget<'a>,
    resolver: &dyn SemanticResolver<'a>,
) -> Option<TypeTarget<'a>> {
    match target {
        TypeTarget::RustReference { target, .. } => Some((**target).clone()),
        TypeTarget::RustDeref { wrapper, target } if is_deref_smart_pointer(wrapper) => {
            Some((**target).clone())
        }
        TypeTarget::Local(node) => resolver.deref_target(node).map(TypeTarget::Local),
        TypeTarget::Builtin(name) if name == "String" => {
            Some(TypeTarget::Builtin("str".to_owned()))
        }
        TypeTarget::Builtin(name) if name == "PathBuf" => {
            Some(TypeTarget::Builtin("Path".to_owned()))
        }
        TypeTarget::External { module, .. }
            if matches!(
                import_path(module).as_ref(),
                "std.string.String" | "alloc.string.String"
            ) =>
        {
            Some(TypeTarget::Builtin("str".to_owned()))
        }
        TypeTarget::RustCollection { item } => Some(TypeTarget::RustSlice { item: item.clone() }),
        _ => None,
    }
}
use crate::linker::value_flow::types::{
    import_path, RustWrapperKind, SemanticResolver, TypeTarget,
};

fn project_sequence_member<'a>(
    item: &TypeTarget<'a>,
    receiver: &TypeTarget<'a>,
    member: &str,
    borrowed: bool,
    mutable: bool,
) -> Option<TypeTarget<'a>> {
    match member {
        "as_slice" | "as_mut_slice" => Some(TypeTarget::RustSlice {
            item: Box::new(item.clone()),
        }),
        "windows" | "chunks" | "chunks_exact" | "rchunks" | "split" | "rsplit" | "splitn"
        | "rsplitn" => Some(TypeTarget::RustIterator {
            item: Box::new(TypeTarget::RustSlice {
                item: Box::new(item.clone()),
            }),
        }),
        "split_first" | "split_last" => Some(TypeTarget::RustWrapper {
            wrapper: RustWrapperKind::Option,
            ok: Box::new(TypeTarget::RustTuple(vec![
                reference(item, false),
                TypeTarget::RustSlice {
                    item: Box::new(item.clone()),
                },
            ])),
            err: None,
        }),
        "pop_if" if !borrowed || mutable => Some(TypeTarget::RustWrapper {
            wrapper: RustWrapperKind::Option,
            ok: Box::new(item.clone()),
            err: None,
        }),
        "as_ref" => Some(if matches!(receiver, TypeTarget::RustSlice { .. }) {
            reference(receiver, false)
        } else {
            reference(
                &TypeTarget::RustSlice {
                    item: Box::new(item.clone()),
                },
                false,
            )
        }),
        "first" | "last" | "get" => Some(TypeTarget::RustWrapper {
            wrapper: RustWrapperKind::Option,
            ok: Box::new(reference(item, false)),
            err: None,
        }),
        "first_mut" | "last_mut" | "get_mut" if !borrowed || mutable => {
            Some(TypeTarget::RustWrapper {
                wrapper: RustWrapperKind::Option,
                ok: Box::new(reference(item, true)),
                err: None,
            })
        }
        "pop" if !borrowed || mutable => Some(TypeTarget::RustWrapper {
            wrapper: RustWrapperKind::Option,
            ok: Box::new(item.clone()),
            err: None,
        }),
        "remove" | "swap_remove" if !borrowed || mutable => Some(item.clone()),
        "iter" => Some(TypeTarget::RustIterator {
            item: Box::new(reference(item, false)),
        }),
        "iter_mut" if !borrowed || mutable => Some(TypeTarget::RustIterator {
            item: Box::new(reference(item, true)),
        }),
        "into_iter" if borrowed => Some(TypeTarget::RustIterator {
            item: Box::new(reference(item, mutable)),
        }),
        "into_iter" => Some(TypeTarget::RustIterator {
            item: Box::new(item.clone()),
        }),
        "join" => match referent(item).0 {
            TypeTarget::Builtin(name) if matches!(name.as_str(), "str" | "String") => {
                Some(TypeTarget::Builtin("String".to_owned()))
            }
            TypeTarget::External { module, .. }
                if matches!(
                    import_path(module).as_ref(),
                    "std.string.String" | "alloc.string.String"
                ) =>
            {
                Some(TypeTarget::Builtin("String".to_owned()))
            }
            TypeTarget::RustSlice { item: inner } | TypeTarget::RustCollection { item: inner } => {
                Some(TypeTarget::RustCollection {
                    item: inner.clone(),
                })
            }
            _ => None,
        },
        "cmp" => Some(TypeTarget::External {
            module: "std::cmp::Ordering".to_owned(),
            import_line: 0,
        }),
        _ => None,
    }
}

pub(in crate::linker) fn project<'a>(
    receiver: &TypeTarget<'a>,
    member: &str,
    resolver: &dyn SemanticResolver<'a>,
) -> Option<TypeTarget<'a>> {
    let (receiver, borrowed, mutable) = referent(receiver);
    if member == "clone"
        && matches!(
            receiver,
            TypeTarget::Builtin(_)
                | TypeTarget::RustCollection { .. }
                | TypeTarget::RustTypedContainer { .. }
                | TypeTarget::RustSlice { .. }
                | TypeTarget::RustIterator { .. }
                | TypeTarget::RustWrapper { .. }
                | TypeTarget::RustDeref { .. }
                | TypeTarget::RustTuple(_)
        )
    {
        return Some(receiver.clone());
    }
    match receiver {
        TypeTarget::Builtin(name) if matches!(name.as_str(), "str" | "String") => {
            project_string_member(member)
        }
        TypeTarget::RustDeref { wrapper, target } => project_deref_wrapper(
            wrapper, target, receiver, member, borrowed, mutable, resolver,
        ),
        TypeTarget::Builtin(name) if name == "char" => project_char_member(member),
        TypeTarget::Builtin(name) if name == "bool" => match member {
            "then" | "then_some" => Some(opt_wrap(TypeTarget::Unknown)),
            _ => None,
        },
        TypeTarget::Builtin(name)
            if matches!(
                name.as_str(),
                "u8" | "u16"
                    | "u32"
                    | "u64"
                    | "u128"
                    | "usize"
                    | "i8"
                    | "i16"
                    | "i32"
                    | "i64"
                    | "i128"
                    | "isize"
            ) =>
        {
            match member {
                "checked_add" | "checked_sub" | "checked_mul" | "checked_div" | "checked_rem" => {
                    Some(opt_wrap(TypeTarget::Builtin(name.clone())))
                }
                "saturating_add" | "saturating_sub" | "saturating_mul" => {
                    Some(TypeTarget::Builtin(name.clone()))
                }
                "cmp" | "partial_cmp" => Some(TypeTarget::External {
                    module: "std::cmp::Ordering".to_owned(),
                    import_line: 0,
                }),
                "to_string" => Some(TypeTarget::Builtin("String".to_owned())),
                _ => None,
            }
        }
        TypeTarget::Builtin(_) if matches!(member, "cmp" | "partial_cmp") => {
            Some(TypeTarget::External {
                module: "std::cmp::Ordering".to_owned(),
                import_line: 0,
            })
        }
        TypeTarget::Builtin(_) if member == "to_string" => {
            Some(TypeTarget::Builtin("String".to_owned()))
        }
        TypeTarget::External { module, .. } => {
            project_external_member(receiver, module, member, borrowed, mutable, resolver)
        }
        TypeTarget::RustWrapper { .. } => Some(project_wrapper_member(
            receiver, member, borrowed, mutable, resolver,
        )),
        TypeTarget::RustIterator { item } => Some(project_iterator_member(
            receiver, item, member, borrowed, mutable,
        )),
        TypeTarget::RustTypedContainer { base, item } => match (*base, member) {
            ("VecDeque", "pop_front" | "pop_back") | ("HashSet" | "BTreeSet", "take") => {
                Some(opt_wrap((**item).clone()))
            }
            ("VecDeque", "front" | "back") => Some(opt_wrap(reference(item, false))),
            _ => project_sequence_member(item, receiver, member, borrowed, mutable),
        },
        TypeTarget::RustCollection { item } | TypeTarget::RustSlice { item } => {
            project_sequence_member(item, receiver, member, borrowed, mutable)
        }
        _ if standard_collection(receiver) => {
            let item = match member {
                "iter" => reference(&TypeTarget::Unknown, false),
                "iter_mut" if !borrowed || mutable => reference(&TypeTarget::Unknown, true),
                "into_iter" if borrowed => reference(&TypeTarget::Unknown, mutable),
                "into_iter" => TypeTarget::Unknown,
                _ => return None,
            };
            Some(iter_of(item))
        }
        _ => None,
    }
}

fn project_string_member<'a>(member: &str) -> Option<TypeTarget<'a>> {
    match member {
        _ if is_str_slice_method(member) => Some(TypeTarget::Builtin("str".to_owned())),
        "as_str" | "as_ref" => Some(TypeTarget::Builtin("str".to_owned())),
        "is_empty"
        | "contains"
        | "starts_with"
        | "ends_with"
        | "is_ascii"
        | "eq_ignore_ascii_case" => Some(TypeTarget::Builtin("bool".to_owned())),
        "to_owned" | "to_string" | "replace" | "replacen" | "to_lowercase" | "to_uppercase"
        | "repeat" | "into" => Some(TypeTarget::Builtin("String".to_owned())),
        "as_bytes" | "into_bytes" => Some(TypeTarget::RustSlice {
            item: Box::new(TypeTarget::Builtin("u8".to_owned())),
        }),
        "split" | "rsplit" | "splitn" | "rsplitn" | "split_inclusive" | "split_terminator"
        | "rsplit_terminator" | "lines" | "split_whitespace" => {
            Some(iter_of(TypeTarget::Builtin("str".to_owned())))
        }
        "chars" => Some(iter_of(TypeTarget::Builtin("char".to_owned()))),
        "char_indices" => Some(iter_of(TypeTarget::RustTuple(vec![
            TypeTarget::Builtin("usize".to_owned()),
            TypeTarget::Builtin("char".to_owned()),
        ]))),
        "bytes" => Some(iter_of(TypeTarget::Builtin("u8".to_owned()))),
        "find" | "rfind" => Some(opt_wrap(TypeTarget::Builtin("usize".to_owned()))),
        "strip_prefix" | "strip_suffix" => Some(opt_wrap(TypeTarget::Builtin("str".to_owned()))),
        "split_once" | "rsplit_once" => Some(opt_wrap(TypeTarget::RustTuple(vec![
            TypeTarget::Builtin("str".to_owned()),
            TypeTarget::Builtin("str".to_owned()),
        ]))),
        "cmp" | "partial_cmp" => Some(TypeTarget::External {
            module: "std::cmp::Ordering".to_owned(),
            import_line: 0,
        }),
        _ => None,
    }
}

fn project_char_member<'a>(member: &str) -> Option<TypeTarget<'a>> {
    match member {
        "len_utf8" | "len_utf16" => Some(TypeTarget::Builtin("usize".to_owned())),
        "to_lowercase" | "to_uppercase" | "escape_debug" | "escape_default" | "escape_unicode" => {
            Some(iter_of(TypeTarget::Builtin("char".to_owned())))
        }
        "to_digit" => Some(opt_wrap(TypeTarget::Builtin("u32".to_owned()))),
        "is_control"
        | "is_graphic"
        | "is_digit"
        | "is_whitespace"
        | "is_alphanumeric"
        | "is_alphabetic"
        | "is_numeric"
        | "is_ascii"
        | "is_ascii_digit"
        | "is_ascii_alphabetic"
        | "is_ascii_alphanumeric"
        | "is_ascii_whitespace"
        | "is_ascii_hexdigit"
        | "is_ascii_punctuation"
        | "is_ascii_graphic"
        | "is_ascii_control" => Some(TypeTarget::Builtin("bool".to_owned())),
        "to_string" => Some(TypeTarget::Builtin("String".to_owned())),
        _ => None,
    }
}

fn project_external_member<'a>(
    receiver: &TypeTarget<'a>,
    module: &str,
    member: &str,
    borrowed: bool,
    mutable: bool,
    resolver: &dyn SemanticResolver<'a>,
) -> Option<TypeTarget<'a>> {
    let ext_path = import_path(module);
    if matches!(
        ext_path.as_ref(),
        "std.collections.HashMap"
            | "hashbrown.HashMap"
            | "std.collections.BTreeMap"
            | "indexmap.IndexMap"
            | "serde_json.Map"
            | "serde_json.map.Map"
    ) {
        let wrapper = match ext_path.as_ref() {
            "std.collections.BTreeMap" => "BTreeMap",
            "indexmap.IndexMap" => "IndexMap",
            _ => "HashMap",
        };
        let pair = if matches!(ext_path.as_ref(), "serde_json.Map" | "serde_json.map.Map") {
            TypeTarget::RustTuple(vec![
                TypeTarget::Builtin("String".to_owned()),
                TypeTarget::External {
                    module: "serde_json::Value".to_owned(),
                    import_line: 0,
                },
            ])
        } else {
            TypeTarget::RustTuple(vec![TypeTarget::Unknown, TypeTarget::Unknown])
        };
        return project_deref_wrapper(
            wrapper, &pair, receiver, member, borrowed, mutable, resolver,
        );
    }
    if matches!(
        ext_path.as_ref(),
        "std.sync.OnceLock"
            | "std.sync.Mutex"
            | "parking_lot.Mutex"
            | "tokio.sync.Mutex"
            | "std.sync.RwLock"
            | "parking_lot.RwLock"
            | "tokio.sync.RwLock"
            | "std.cell.RefCell"
            | "tokio.task.JoinHandle"
    ) {
        let wrapper = match ext_path.as_ref() {
            "std.sync.OnceLock" => "OnceLock",
            "std.sync.Mutex" | "parking_lot.Mutex" | "tokio.sync.Mutex" => "Mutex",
            "std.sync.RwLock" | "parking_lot.RwLock" | "tokio.sync.RwLock" => "RwLock",
            "std.cell.RefCell" => "RefCell",
            _ => "JoinHandle",
        };
        return project_deref_wrapper(
            wrapper,
            &TypeTarget::RustTuple(vec![TypeTarget::Unknown]),
            receiver,
            member,
            borrowed,
            mutable,
            resolver,
        );
    }
    if ext_path.as_ref() == "std.cmp.Ordering" {
        return match member {
            "then" | "then_with" | "reverse" => Some(TypeTarget::External {
                module: "std::cmp::Ordering".to_owned(),
                import_line: 0,
            }),
            "is_eq" | "is_ne" | "is_lt" | "is_le" | "is_gt" | "is_ge" => {
                Some(TypeTarget::Builtin("bool".to_owned()))
            }
            _ => None,
        };
    }
    if ext_path.as_ref() == "std.fs.OpenOptions" {
        return match member {
            "read" | "write" | "append" | "truncate" | "create" | "create_new" | "mode"
            | "custom_flags" => Some(receiver.clone()),
            "open" => Some(TypeTarget::RustWrapper {
                wrapper: RustWrapperKind::Result,
                ok: Box::new(TypeTarget::External {
                    module: "std::fs::File".to_owned(),
                    import_line: 0,
                }),
                err: Some(Box::new(TypeTarget::External {
                    module: "std::io::Error".to_owned(),
                    import_line: 0,
                })),
            }),
            _ => None,
        };
    }
    if ext_path.as_ref() == "std.fs.ReadDir" {
        let entry = TypeTarget::External {
            module: "std::fs::DirEntry".to_owned(),
            import_line: 0,
        };
        let result_entry = TypeTarget::RustWrapper {
            wrapper: RustWrapperKind::Result,
            ok: Box::new(entry.clone()),
            err: Some(Box::new(TypeTarget::External {
                module: "std::io::Error".to_owned(),
                import_line: 0,
            })),
        };
        return match member {
            "flatten" => Some(iter_of(entry)),
            "into_iter" => Some(iter_of(result_entry)),
            "next" => Some(opt_wrap(result_entry)),
            _ => None,
        };
    }
    if member == "to_string"
        && matches!(
            ext_path.as_ref(),
            "std.io.Error"
                | "anyhow.Error"
                | "serde_json.Value"
                | "serde_json.Error"
                | "serde_yaml.Error"
                | "toml.de.Error"
                | "toml.ser.Error"
                | "ignore.Error"
                | "std.fmt.Arguments"
        )
    {
        return Some(TypeTarget::Builtin("String".to_owned()));
    }
    None
}

fn project_wrapper_member<'a>(
    receiver: &TypeTarget<'a>,
    member: &str,
    borrowed: bool,
    mutable: bool,
    resolver: &dyn SemanticResolver<'a>,
) -> TypeTarget<'a> {
    let TypeTarget::RustWrapper { wrapper, ok, err } = receiver else {
        return TypeTarget::Unknown;
    };
    let (wrapper, ok) = (*wrapper, ok.as_ref());
    match member {
        "?" | "unwrap" | "expect" | "unwrap_or" | "unwrap_or_else" | "unwrap_or_default"
            if !borrowed =>
        {
            ok.clone()
        }
        "ok" if wrapper == RustWrapperKind::Result && !borrowed => opt_wrap(ok.clone()),
        "err" if wrapper == RustWrapperKind::Result && !borrowed => {
            opt_wrap(err.as_deref().cloned().unwrap_or(TypeTarget::Unknown))
        }
        "ok_or" | "ok_or_else" if wrapper == RustWrapperKind::Option && !borrowed => {
            TypeTarget::RustWrapper {
                wrapper: RustWrapperKind::Result,
                ok: Box::new(ok.clone()),
                err: Some(Box::new(TypeTarget::Unknown)),
            }
        }
        "transpose" if !borrowed => match (wrapper, ok) {
            (
                RustWrapperKind::Option,
                TypeTarget::RustWrapper {
                    wrapper: RustWrapperKind::Result,
                    ok: inner_ok,
                    err: inner_err,
                },
            ) => TypeTarget::RustWrapper {
                wrapper: RustWrapperKind::Result,
                ok: Box::new(opt_wrap((**inner_ok).clone())),
                err: inner_err.clone(),
            },
            (
                RustWrapperKind::Result,
                TypeTarget::RustWrapper {
                    wrapper: RustWrapperKind::Option,
                    ok: inner_ok,
                    ..
                },
            ) => opt_wrap(TypeTarget::RustWrapper {
                wrapper: RustWrapperKind::Result,
                ok: inner_ok.clone(),
                err: err.clone(),
            }),
            _ => TypeTarget::Unknown,
        },
        "flatten" if !borrowed => match (wrapper, ok) {
            (
                RustWrapperKind::Option,
                TypeTarget::RustWrapper {
                    wrapper: RustWrapperKind::Option,
                    ok: inner_ok,
                    ..
                },
            ) => opt_wrap((**inner_ok).clone()),
            _ => TypeTarget::Unknown,
        },
        "or" | "or_else" if wrapper == RustWrapperKind::Option && !borrowed => receiver.clone(),
        "context" | "with_context" if !borrowed => TypeTarget::RustWrapper {
            wrapper: RustWrapperKind::Result,
            ok: Box::new(ok.clone()),
            err: Some(Box::new(TypeTarget::External {
                module: "anyhow::Error".to_owned(),
                import_line: 0,
            })),
        },
        "get_or_insert" | "get_or_insert_with"
            if wrapper == RustWrapperKind::Option && (!borrowed || mutable) =>
        {
            reference(ok, true)
        }
        "as_ref" => TypeTarget::RustWrapper {
            wrapper,
            ok: Box::new(reference(ok, false)),
            err: err
                .as_deref()
                .map(|error| Box::new(reference(error, false))),
        },
        "as_mut" if !borrowed || mutable => TypeTarget::RustWrapper {
            wrapper,
            ok: Box::new(reference(ok, true)),
            err: err.as_deref().map(|error| Box::new(reference(error, true))),
        },
        "as_deref" => deref_target(ok, resolver).map_or(TypeTarget::Unknown, |target| {
            TypeTarget::RustWrapper {
                wrapper,
                ok: Box::new(reference(&target, false)),
                err: err
                    .as_deref()
                    .map(|error| Box::new(reference(error, false))),
            }
        }),
        "as_deref_mut" if !borrowed || mutable => {
            deref_target(ok, resolver).map_or(TypeTarget::Unknown, |target| {
                TypeTarget::RustWrapper {
                    wrapper,
                    ok: Box::new(reference(&target, true)),
                    err: err.as_deref().map(|error| Box::new(reference(error, true))),
                }
            })
        }
        "cloned" | "copied" if !borrowed || wrapper == RustWrapperKind::Option => {
            clone_shared_reference(ok).map_or(TypeTarget::Unknown, |ok| TypeTarget::RustWrapper {
                wrapper,
                ok: Box::new(ok),
                err: err.clone(),
            })
        }
        "filter" | "map_err" | "inspect" | "inspect_err" => TypeTarget::RustWrapper {
            wrapper,
            ok: Box::new(ok.clone()),
            err: err.clone(),
        },
        "is_some" | "is_none" | "is_ok" | "is_err" | "is_some_and" | "is_none_or" | "is_ok_and"
        | "is_err_and" => TypeTarget::Builtin("bool".to_owned()),
        "iter" => iter_of(reference(ok, false)),
        "into_iter" => iter_of(if borrowed {
            reference(ok, mutable)
        } else {
            ok.clone()
        }),
        _ => TypeTarget::Unknown,
    }
}

fn project_iterator_member<'a>(
    receiver: &TypeTarget<'a>,
    item: &TypeTarget<'a>,
    member: &str,
    borrowed: bool,
    mutable: bool,
) -> TypeTarget<'a> {
    match member {
        "next" | "find" | "peek" | "peek_mut" | "max_by" | "min_by" | "max_by_key"
        | "min_by_key" | "reduce"
            if !borrowed || mutable =>
        {
            opt_wrap(item.clone())
        }
        "position" | "rposition" if !borrowed || mutable => {
            opt_wrap(TypeTarget::Builtin("usize".to_owned()))
        }
        "cloned" | "copied" if !borrowed || mutable => {
            clone_shared_reference(item).map_or(TypeTarget::Unknown, iter_of)
        }
        "into_iter" | "filter" | "take" | "skip" | "take_while" | "skip_while" | "step_by"
        | "inspect" | "fuse" | "rev" | "peekable" => receiver.clone(),
        "find_map" if !borrowed || mutable => opt_wrap(TypeTarget::Unknown),
        "partition" if !borrowed || mutable => TypeTarget::RustTuple(vec![
            TypeTarget::RustCollection {
                item: Box::new(item.clone()),
            },
            TypeTarget::RustCollection {
                item: Box::new(item.clone()),
            },
        ]),
        "chain" => iter_of(item.clone()),
        "zip" => iter_of(TypeTarget::RustTuple(vec![
            item.clone(),
            TypeTarget::Unknown,
        ])),
        "flatten" => match referent(item).0 {
            TypeTarget::RustWrapper {
                wrapper: RustWrapperKind::Option | RustWrapperKind::Result,
                ok,
                ..
            }
            | TypeTarget::RustCollection { item: ok }
            | TypeTarget::RustSlice { item: ok }
            | TypeTarget::RustIterator { item: ok } => iter_of((**ok).clone()),
            _ => TypeTarget::Unknown,
        },
        "enumerate" => iter_of(TypeTarget::RustTuple(vec![
            TypeTarget::Builtin("usize".to_owned()),
            item.clone(),
        ])),
        "filter_entry" => iter_of(item.clone()),
        "map" | "filter_map" | "flat_map" => iter_of(reference(&TypeTarget::Unknown, false)),
        "collect" => TypeTarget::RustCollection {
            item: Box::new(item.clone()),
        },
        _ => TypeTarget::Unknown,
    }
}

pub(in crate::linker) fn unwrap_payload<'a>(target: &TypeTarget<'a>) -> Option<TypeTarget<'a>> {
    match target {
        TypeTarget::RustWrapper { ok, .. } => Some((**ok).clone()),
        _ => None,
    }
}

fn project_deref_wrapper<'a>(
    wrapper: &str,
    target: &TypeTarget<'a>,
    receiver: &TypeTarget<'a>,
    member: &str,
    borrowed: bool,
    mutable: bool,
    resolver: &dyn SemanticResolver<'a>,
) -> Option<TypeTarget<'a>> {
    let opt = opt_wrap;
    let res = |ok: TypeTarget<'a>| TypeTarget::RustWrapper {
        wrapper: RustWrapperKind::Result,
        ok: Box::new(ok),
        err: None,
    };
    if is_deref_smart_pointer(wrapper) {
        return match member {
            "into_owned" if wrapper == "Cow" => Some(match target {
                TypeTarget::Builtin(name) if name == "str" => {
                    TypeTarget::Builtin("String".to_owned())
                }
                TypeTarget::RustSlice { item } => TypeTarget::RustCollection { item: item.clone() },
                other => other.clone(),
            }),
            "to_mut" if wrapper == "Cow" && (!borrowed || mutable) => Some(reference(target, true)),
            "as_ref" => Some(reference(target, false)),
            "as_mut" if wrapper == "Box" && (!borrowed || mutable) => Some(reference(target, true)),
            _ => project(target, member, resolver),
        };
    }
    match wrapper {
        "Range" => match member {
            "contains" | "is_empty" => Some(TypeTarget::Builtin("bool".to_owned())),
            "start" | "end" => match target {
                TypeTarget::RustIterator { item } => Some((**item).clone()),
                _ => None,
            },
            _ => project(target, member, resolver),
        },
        "HashMap" | "BTreeMap" | "IndexMap" => {
            let TypeTarget::RustTuple(pair) = target else {
                return None;
            };
            let (k, v) = (pair.first()?, pair.get(1)?);
            match member {
                "get" => Some(opt(reference(v, false))),
                "get_mut" if !borrowed || mutable => Some(opt(reference(v, true))),
                "get_key_value" => Some(opt(TypeTarget::RustTuple(vec![
                    reference(k, false),
                    reference(v, false),
                ]))),
                "insert" | "remove" | "swap_remove" | "shift_remove" if !borrowed || mutable => {
                    Some(opt(v.clone()))
                }
                "iter" | "par_iter" => Some(TypeTarget::RustIterator {
                    item: Box::new(TypeTarget::RustTuple(vec![
                        reference(k, false),
                        reference(v, false),
                    ])),
                }),
                "iter_mut" | "par_iter_mut" if !borrowed || mutable => {
                    Some(TypeTarget::RustIterator {
                        item: Box::new(TypeTarget::RustTuple(vec![
                            reference(k, false),
                            reference(v, true),
                        ])),
                    })
                }
                "into_iter" => {
                    let item = if borrowed {
                        TypeTarget::RustTuple(vec![reference(k, false), reference(v, mutable)])
                    } else {
                        TypeTarget::RustTuple(vec![k.clone(), v.clone()])
                    };
                    Some(TypeTarget::RustIterator {
                        item: Box::new(item),
                    })
                }
                "keys" => Some(TypeTarget::RustIterator {
                    item: Box::new(reference(k, false)),
                }),
                "into_keys" if !borrowed => Some(TypeTarget::RustIterator {
                    item: Box::new(k.clone()),
                }),
                "values" => Some(TypeTarget::RustIterator {
                    item: Box::new(reference(v, false)),
                }),
                "values_mut" if !borrowed || mutable => Some(TypeTarget::RustIterator {
                    item: Box::new(reference(v, true)),
                }),
                "into_values" if !borrowed => Some(TypeTarget::RustIterator {
                    item: Box::new(v.clone()),
                }),
                "entry" if !borrowed || mutable => Some(TypeTarget::RustDeref {
                    wrapper: "MapEntry",
                    target: Box::new(TypeTarget::RustTuple(vec![v.clone(), k.clone()])),
                }),
                _ => None,
            }
        }
        "MapEntry" => {
            let TypeTarget::RustTuple(items) = target else {
                return None;
            };
            let v = items.first()?;
            match member {
                "or_insert" | "or_insert_with" | "or_insert_with_key" | "or_default" | "insert"
                | "insert_entry" => Some(reference(v, true)),
                "key" => items.get(1).map(|k| reference(k, false)),
                "get" => Some(reference(v, false)),
                "get_mut" | "into_mut" => Some(reference(v, true)),
                "remove" => Some(v.clone()),
                "remove_entry" => items
                    .get(1)
                    .map(|k| TypeTarget::RustTuple(vec![k.clone(), v.clone()])),
                "and_modify" => Some(receiver.clone()),
                _ => None,
            }
        }
        "OnceLock" => {
            let TypeTarget::RustTuple(items) = target else {
                return None;
            };
            let inner = items.first()?;
            match member {
                "get" => Some(opt(reference(inner, false))),
                "get_mut" if !borrowed || mutable => Some(opt(reference(inner, true))),
                "get_or_init" => Some(reference(inner, false)),
                "get_or_try_init" => Some(res(reference(inner, false))),
                "take" | "into_inner" => Some(opt(inner.clone())),
                _ => None,
            }
        }
        "Mutex" | "RwLock" | "RefCell" | "JoinHandle" => {
            let TypeTarget::RustTuple(items) = target else {
                return None;
            };
            let inner = items.first()?;
            match (wrapper, member) {
                ("Mutex", "lock" | "try_lock") => Some(res(TypeTarget::RustDeref {
                    wrapper: "MutexGuard",
                    target: Box::new(reference(inner, true)),
                })),
                ("RwLock", "read" | "try_read") => Some(res(TypeTarget::RustDeref {
                    wrapper: "RwLockReadGuard",
                    target: Box::new(reference(inner, false)),
                })),
                ("RwLock", "write" | "try_write") => Some(res(TypeTarget::RustDeref {
                    wrapper: "RwLockWriteGuard",
                    target: Box::new(reference(inner, true)),
                })),
                ("Mutex" | "RwLock", "into_inner") | ("JoinHandle", "join") => {
                    Some(res(inner.clone()))
                }
                ("Mutex" | "RwLock", "get_mut") if !borrowed || mutable => {
                    Some(res(reference(inner, true)))
                }
                ("RefCell", "borrow") => Some(TypeTarget::RustDeref {
                    wrapper: "Ref",
                    target: Box::new(reference(inner, false)),
                }),
                ("RefCell", "try_borrow") => Some(res(TypeTarget::RustDeref {
                    wrapper: "Ref",
                    target: Box::new(reference(inner, false)),
                })),
                ("RefCell", "borrow_mut") => Some(TypeTarget::RustDeref {
                    wrapper: "RefMut",
                    target: Box::new(reference(inner, true)),
                }),
                ("RefCell", "try_borrow_mut") => Some(res(TypeTarget::RustDeref {
                    wrapper: "RefMut",
                    target: Box::new(reference(inner, true)),
                })),
                ("RefCell", "into_inner" | "take" | "replace" | "replace_with") => {
                    Some(inner.clone())
                }
                _ => None,
            }
        }
        _ => None,
    }
}
