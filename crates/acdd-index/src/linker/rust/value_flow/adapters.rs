//! Rust adapter vocabulary and declared standard-library adapter results.

use super::primitives::{iter_of, opt_wrap, reference, referent};

pub(super) fn synth_return_target<'a>(
    ret: &str,
    self_target: &TypeTarget<'a>,
) -> Option<TypeTarget<'a>> {
    match ret {
        "Self" => Some(self_target.clone()),
        "Result<Self>" => Some(TypeTarget::RustWrapper {
            wrapper: RustWrapperKind::Result,
            ok: Box::new(self_target.clone()),
            err: None,
        }),
        "Option<Self>" => Some(TypeTarget::RustWrapper {
            wrapper: RustWrapperKind::Option,
            ok: Box::new(self_target.clone()),
            err: None,
        }),
        "str" | "String" | "bool" | "usize" => Some(TypeTarget::Builtin(ret.to_owned())),
        _ => None,
    }
}

pub(super) fn is_str_slice_method(member: &str) -> bool {
    matches!(
        member,
        "trim"
            | "trim_start"
            | "trim_end"
            | "trim_matches"
            | "trim_start_matches"
            | "trim_end_matches"
    )
}
use crate::linker::value_flow::types::{
    import_path, ConfiguredReceiverAuthority, RustWrapperKind, SemanticResolver, Symbol, TypeTarget,
};
use crate::{models::Node, semantic::types::primitives::SourcePosition};

pub(in crate::linker) fn is_adapter(member: &str) -> bool {
    is_str_slice_method(member)
        || matches!(
            member,
            "?" | "unwrap"
                | "expect"
                | "ok"
                | "as_ref"
                | "as_mut"
                | "as_deref"
                | "cloned"
                | "copied"
                | "clone"
                | "iter"
                | "iter_mut"
                | "into_iter"
                | "par_iter"
                | "par_iter_mut"
                | "into_par_iter"
                | "next"
                | "map"
                | "map_or"
                | "map_or_else"
                | "filter"
                | "filter_entry"
                | "enumerate"
                | "take"
                | "skip"
                | "step_by"
                | "zip"
                | "chain"
                | "rev"
                | "peekable"
                | "flatten"
                | "collect"
                | "strip_prefix"
                | "strip_suffix"
                | "replace"
                | "replacen"
                | "to_lowercase"
                | "to_uppercase"
                | "repeat"
                | "rsplit"
                | "rsplitn"
                | "splitn"
                | "find"
                | "rfind"
                | "args"
                | "to_owned"
                | "to_string"
                | "into_owned"
                | "into_bytes"
                | "into_inner"
                | "file_type"
                | "elapsed"
                | "prefix"
                | "suffix"
                | "tempdir"
                | "tempdir_in"
                | "tempfile"
                | "tempfile_in"
                | "head"
                | "peel_to_commit"
                | "peel_to_tree"
                | "tree"
                | "index"
                | "path"
                | "depth"
                | "timestamp"
                | "into"
                | "as_bytes"
                | "lines"
                | "split"
                | "split_inclusive"
                | "split_terminator"
                | "rsplit_terminator"
                | "chars"
                | "bytes"
                | "join"
                | "to_str"
                | "to_string_lossy"
                | "to_path_buf"
                | "as_path"
                | "as_os_str"
                | "with_extension"
                | "with_file_name"
                | "components"
                | "ancestors"
                | "canonicalize"
                | "file_name"
                | "extension"
                | "current_dir"
                | "output"
                | "status"
                | "get"
                | "get_ref"
                | "get_or_insert"
                | "get_or_insert_with"
                | "get_or_init"
                | "as_str"
                | "as_array"
                | "as_array_mut"
                | "as_object"
                | "as_object_mut"
                | "as_u64"
                | "as_i64"
                | "as_bool"
                | "arg"
                | "and_then"
                | "or"
                | "or_else"
                | "and"
                | "transpose"
                | "ok_or"
                | "ok_or_else"
                | "filter_map"
                | "flat_map"
                | "inspect"
                | "fuse"
                | "as_slice"
                | "query_row"
                | "prepare"
                | "prepare_cached"
                | "transaction"
                | "unchecked_transaction"
                | "transaction_with_behavior"
                | "query"
                | "parse"
                | "parse_with"
                | "child"
                | "named_child"
                | "child_by_field_name"
                | "parent"
                | "next_sibling"
                | "prev_sibling"
                | "next_named_sibling"
                | "prev_named_sibling"
                | "children"
                | "named_children"
                | "split_whitespace"
                | "split_once"
                | "rsplit_once"
                | "first"
                | "first_mut"
                | "last"
                | "last_mut"
                | "get_mut"
                | "pop"
                | "pop_front"
                | "pop_back"
                | "front"
                | "back"
                | "remove"
                | "swap_remove"
                | "shift_remove"
                | "insert"
                | "get_key_value"
                | "entry"
                | "keys"
                | "values"
                | "values_mut"
                | "into_keys"
                | "into_values"
                | "or_insert"
                | "or_insert_with"
                | "or_insert_with_key"
                | "or_default"
                | "and_modify"
                | "lock"
                | "try_lock"
                | "read"
                | "try_read"
                | "write"
                | "try_write"
                | "borrow"
                | "try_borrow"
                | "borrow_mut"
                | "try_borrow_mut"
                | "get_or_try_init"
                | "context"
                | "with_context"
                | "then_some"
                | "unwrap_or"
                | "unwrap_or_else"
                | "unwrap_or_default"
                | "map_err"
                | "inspect_err"
                | "as_deref_mut"
                | "err"
                | "position"
                | "rposition"
                | "is_none"
                | "is_some"
                | "is_ok"
                | "is_err"
                | "is_empty"
                | "is_some_and"
                | "is_none_or"
                | "is_ok_and"
                | "is_err_and"
                | "then"
                | "cmp"
                | "partial_cmp"
                | "then_with"
                | "reverse"
                | "is_eq"
                | "is_ne"
                | "is_lt"
                | "is_le"
                | "is_gt"
                | "is_ge"
                | "checked_add"
                | "checked_sub"
                | "checked_mul"
                | "checked_div"
                | "checked_rem"
                | "saturating_add"
                | "saturating_sub"
                | "saturating_mul"
                | "append"
                | "truncate"
                | "create"
                | "create_new"
                | "mode"
                | "custom_flags"
                | "open"
                | "metadata"
                | "symlink_metadata"
                | "permissions"
                | "file_stem"
                | "is_file"
                | "is_dir"
                | "is_symlink"
                | "exists"
                | "contains"
                | "contains_key"
                | "starts_with"
                | "ends_with"
                | "is_ascii"
                | "eq_ignore_ascii_case"
                | "find_map"
                | "partition"
                | "try_fold"
                | "try_for_each"
                | "peek"
                | "peek_mut"
                | "next_if"
                | "next_if_eq"
                | "as_mut_slice"
                | "windows"
                | "chunks"
                | "chunks_exact"
                | "rchunks"
                | "split_first"
                | "split_last"
                | "take_while"
                | "skip_while"
                | "max_by"
                | "min_by"
                | "max_by_key"
                | "min_by_key"
                | "reduce"
                | "scan"
                | "to_vec"
                | "as_file"
                | "key"
                | "insert_entry"
                | "char_indices"
                | "into_mut"
                | "remove_entry"
        )
}

pub(super) fn receiver_matches(receiver: &TypeTarget<'_>, expected: &[&str]) -> bool {
    let (receiver, _, _) = referent(receiver);
    let matches = |name: &str| {
        expected
            .iter()
            .any(|expected| import_path(name) == import_path(expected))
    };
    match receiver {
        TypeTarget::External { module, .. } | TypeTarget::Builtin(module) => matches(module),
        TypeTarget::ConfiguredReceiver { authority, .. } => match authority.as_ref() {
            ConfiguredReceiverAuthority::Hierarchy { rule, .. } => {
                rule.bases.iter().any(|base| matches(base))
            }
            _ => false,
        },
        _ => false,
    }
}

pub(in crate::linker) fn declared_adapter_result<'a>(
    receiver: &TypeTarget<'a>,
    member: &str,
    owner: &'a Node,
    at: SourcePosition,
    resolver: &dyn SemanticResolver<'a>,
) -> Option<TypeTarget<'a>> {
    let (receiver, _, _) = referent(receiver);
    let builtin_receiver = match receiver {
        TypeTarget::Builtin(name)
            if matches!(
                name.as_str(),
                "str"
                    | "String"
                    | "Vec"
                    | "HashMap"
                    | "BTreeMap"
                    | "HashSet"
                    | "BTreeSet"
                    | "Option"
                    | "Result"
                    | "Box"
                    | "Rc"
                    | "Arc"
                    | "Cow"
                    | "VecDeque"
                    | "OsStr"
                    | "OsString"
                    | "Path"
                    | "PathBuf"
                    | "Iterator"
                    | "Slice"
                    | "u8"
                    | "u16"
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
                    | "f32"
                    | "f64"
                    | "bool"
                    | "char"
            ) || name.starts_with("std::")
                || name.starts_with("std.") =>
        {
            Some(TypeTarget::External {
                module: name.clone(),
                import_line: 0,
            })
        }
        _ => None,
    };
    if matches!(receiver, TypeTarget::Local(_)) {
        if let Symbol::Callable(callable) = resolver.resolve_member(receiver, member, owner, at) {
            if let Some(synth) = callable
                .detail_entry(crate::models::details::NodeDetailKey::RUST_SYNTH_RETURN)
                .as_str()
            {
                if let Some(resolved) = synth_return_target(synth, receiver) {
                    return Some(resolved);
                }
            }
        }
    }
    let is_stdlib_receiver = matches!(
        receiver,
        TypeTarget::Builtin(_)
            | TypeTarget::RustCollection { .. }
            | TypeTarget::RustTypedContainer { .. }
            | TypeTarget::RustSlice { .. }
            | TypeTarget::RustIterator { .. }
            | TypeTarget::RustWrapper { .. }
            | TypeTarget::RustDeref { .. }
            | TypeTarget::RustReference { .. }
    ) || matches!(
        receiver,
        TypeTarget::External { module, .. }
            if matches!(
                import_path(module).split('.').next(),
                Some("std" | "core" | "alloc")
            )
    );
    let target = resolver
        .resolve_member_result(receiver, member, owner, at)
        .or_else(|| {
            builtin_receiver
                .as_ref()
                .and_then(|receiver| resolver.resolve_member_result(receiver, member, owner, at))
        })
        .or_else(|| {
            (is_stdlib_receiver && !matches!(receiver, TypeTarget::ConfiguredReceiver { .. }))
                .then(|| stdlib_cross_pack_return(receiver, member))
                .flatten()
        })?;
    if !matches!(receiver, TypeTarget::ConfiguredReceiver { .. }) {
        if let Some(refined) = stdlib_cross_pack_return(receiver, member) {
            return Some(refined);
        }
    }
    if matches!(
        target,
        TypeTarget::RustWrapper { .. } | TypeTarget::RustIterator { .. }
    ) {
        return Some(target);
    }
    // Wrap unwrapped custom/test overrides (e.g., SuppliedResolver or custom TOML base types).
    Some(wrap_unwrapped_adapter_override(receiver, member, target))
}

fn wrap_unwrapped_adapter_override<'a>(
    receiver: &TypeTarget<'a>,
    member: &str,
    target: TypeTarget<'a>,
) -> TypeTarget<'a> {
    if member == "into_iter" && receiver_matches(receiver, &["walkdir::WalkDir"]) {
        return TypeTarget::RustIterator {
            item: Box::new(TypeTarget::RustWrapper {
                wrapper: RustWrapperKind::Result,
                ok: Box::new(target),
                err: None,
            }),
        };
    }
    if member == "next" && receiver_matches(receiver, &["rusqlite::Rows"]) {
        return TypeTarget::RustWrapper {
            wrapper: RustWrapperKind::Result,
            ok: Box::new(TypeTarget::RustWrapper {
                wrapper: RustWrapperKind::Option,
                ok: Box::new(target),
                err: None,
            }),
            err: None,
        };
    }
    if matches!(member, "get" | "get_ref") && receiver_matches(receiver, &["rusqlite::Row"]) {
        let ok = if receiver_matches(
            &target,
            &["Result", "std::result::Result", "core::result::Result"],
        ) {
            TypeTarget::Unknown
        } else {
            target
        };
        return TypeTarget::RustWrapper {
            wrapper: RustWrapperKind::Result,
            ok: Box::new(ok),
            err: None,
        };
    }
    let result_override = (member == "output"
        && receiver_matches(receiver, &["std::process::Command"]))
        || (matches!(
            member,
            "prepare"
                | "prepare_cached"
                | "transaction"
                | "unchecked_transaction"
                | "transaction_with_behavior"
        ) && receiver_matches(receiver, &["rusqlite::Connection", "rusqlite::Transaction"]))
        || (member == "query" && receiver_matches(receiver, &["rusqlite::Statement"]));
    if result_override {
        return TypeTarget::RustWrapper {
            wrapper: RustWrapperKind::Result,
            ok: Box::new(target),
            err: None,
        };
    }
    target
}

fn ext<'a>(module: &str) -> TypeTarget<'a> {
    TypeTarget::External {
        module: module.to_owned(),
        import_line: 0,
    }
}

fn io_result(ok: TypeTarget<'_>) -> TypeTarget<'_> {
    TypeTarget::RustWrapper {
        wrapper: RustWrapperKind::Result,
        ok: Box::new(ok),
        err: Some(Box::new(ext("std::io::Error"))),
    }
}

fn stdlib_cross_pack_return<'a>(receiver: &TypeTarget<'a>, member: &str) -> Option<TypeTarget<'a>> {
    let builtin = |name: &str| TypeTarget::Builtin(name.to_owned());
    if receiver_matches(receiver, &["tempfile::TempDir", "tempfile::NamedTempFile"]) {
        return match member {
            "path" => Some(ext("std::path::Path")),
            "as_file" => Some(ext("std::fs::File")),
            _ => None,
        };
    }
    if receiver_matches(receiver, &["std::process::Output", "Output"]) {
        return match member {
            "status" => Some(ext("std::process::ExitStatus")),
            "stdout" | "stderr" => Some(TypeTarget::RustCollection {
                item: Box::new(builtin("u8")),
            }),
            _ => None,
        };
    }
    if receiver_matches(receiver, &["walkdir::DirEntry", "ignore::DirEntry"]) {
        return match member {
            "path" => Some(ext("std::path::Path")),
            "into_path" => Some(builtin("PathBuf")),
            "file_name" => Some(ext("std::ffi::OsStr")),
            "file_type" if !receiver_matches(receiver, &["walkdir::DirEntry"]) => {
                Some(opt_wrap(ext("std::fs::FileType")))
            }
            "file_type" => Some(ext("std::fs::FileType")),
            "metadata" => Some(io_result(ext("std::fs::Metadata"))),
            _ => None,
        };
    }
    if receiver_matches(receiver, &["std::fs::Metadata", "Metadata"]) {
        return match member {
            "file_type" => Some(ext("std::fs::FileType")),
            "permissions" => Some(ext("std::fs::Permissions")),
            "len" => Some(builtin("u64")),
            "is_dir" | "is_file" | "is_symlink" => Some(builtin("bool")),
            _ => None,
        };
    }
    if receiver_matches(receiver, &["std::fs::DirEntry"]) {
        return match member {
            "path" => Some(builtin("PathBuf")),
            "file_name" => Some(builtin("OsString")),
            "file_type" => Some(io_result(ext("std::fs::FileType"))),
            "metadata" => Some(io_result(ext("std::fs::Metadata"))),
            _ => None,
        };
    }
    let is_os = receiver_matches(
        receiver,
        &["std::ffi::OsStr", "OsStr", "std::ffi::OsString", "OsString"],
    );
    if is_os
        || receiver_matches(
            receiver,
            &["std::path::Path", "Path", "std::path::PathBuf", "PathBuf"],
        )
    {
        return stdlib_path_or_os_return(member, is_os);
    }
    stdlib_structured_data_return(receiver, member)
}

fn stdlib_path_or_os_return<'a>(member: &str, is_os: bool) -> Option<TypeTarget<'a>> {
    let builtin = |name: &str| TypeTarget::Builtin(name.to_owned());
    match member {
        "to_str" => Some(opt_wrap(reference(&builtin("str"), false))),
        "to_string_lossy" => Some(TypeTarget::RustDeref {
            wrapper: "Cow",
            target: Box::new(builtin("str")),
        }),
        "as_os_str" => Some(ext("std::ffi::OsStr")),
        "cmp" => Some(ext("std::cmp::Ordering")),
        _ if is_os => None,
        "as_path" => Some(ext("std::path::Path")),
        "parent" => Some(opt_wrap(ext("std::path::Path"))),
        "file_name" | "file_stem" | "extension" => Some(opt_wrap(ext("std::ffi::OsStr"))),
        "join" | "to_path_buf" | "with_extension" | "with_file_name" => Some(builtin("PathBuf")),
        "canonicalize" | "read_link" => Some(io_result(builtin("PathBuf"))),
        "ancestors" => Some(TypeTarget::RustIterator {
            item: Box::new(ext("std::path::Path")),
        }),
        "components" => Some(TypeTarget::RustIterator {
            item: Box::new(TypeTarget::Unknown),
        }),
        "strip_prefix" => Some(TypeTarget::RustWrapper {
            wrapper: RustWrapperKind::Result,
            ok: Box::new(ext("std::path::Path")),
            err: None,
        }),
        "metadata" | "symlink_metadata" => Some(io_result(ext("std::fs::Metadata"))),
        "read_dir" => Some(io_result(ext("std::fs::ReadDir"))),
        _ => None,
    }
}

fn stdlib_structured_data_return<'a>(
    receiver: &TypeTarget<'a>,
    member: &str,
) -> Option<TypeTarget<'a>> {
    let builtin = |name: &str| TypeTarget::Builtin(name.to_owned());
    if receiver_matches(receiver, &["toml::Value"]) {
        return match member {
            "as_str" => Some(opt_wrap(builtin("str"))),
            "as_integer" => Some(opt_wrap(builtin("i64"))),
            "as_float" => Some(opt_wrap(builtin("f64"))),
            "as_bool" => Some(opt_wrap(builtin("bool"))),
            "as_array" => Some(opt_wrap(TypeTarget::RustCollection {
                item: Box::new(ext("toml::Value")),
            })),
            "as_table" => Some(opt_wrap(ext("toml::Table"))),
            "get" | "get_mut" => Some(opt_wrap(ext("toml::Value"))),
            _ => None,
        };
    }
    if receiver_matches(receiver, &["toml::Table", "toml::map::Map"]) {
        return string_map_member(member, ext("toml::Value"));
    }
    if receiver_matches(receiver, &["std::time::Instant"]) && member == "elapsed" {
        return Some(ext("std::time::Duration"));
    }
    if receiver_matches(receiver, &["serde_json::Value"]) {
        return match member {
            "as_str" => Some(opt_wrap(builtin("str"))),
            "as_u64" => Some(opt_wrap(builtin("u64"))),
            "as_i64" => Some(opt_wrap(builtin("i64"))),
            "as_bool" => Some(opt_wrap(builtin("bool"))),
            "as_array" | "as_array_mut" => Some(opt_wrap(TypeTarget::RustCollection {
                item: Box::new(ext("serde_json::Value")),
            })),
            "as_object" | "as_object_mut" => Some(opt_wrap(ext("serde_json::Map"))),
            "get" | "get_mut" => Some(opt_wrap(ext("serde_json::Value"))),
            _ => None,
        };
    }
    if receiver_matches(receiver, &["serde_json::Map", "serde_json::map::Map"]) {
        return string_map_member(member, ext("serde_json::Value"));
    }
    if receiver_matches(receiver, &["tree_sitter::Node"]) {
        return match member {
            "kind" => Some(builtin("str")),
            "utf8_text" => Some(TypeTarget::RustWrapper {
                wrapper: RustWrapperKind::Result,
                ok: Box::new(builtin("str")),
                err: Some(Box::new(ext("std::str::Utf8Error"))),
            }),
            _ => None,
        };
    }
    if receiver_matches(receiver, &["std::process::Command", "Command"]) {
        return match member {
            "output" => Some(io_result(ext("std::process::Output"))),
            "status" => Some(io_result(ext("std::process::ExitStatus"))),
            _ => None,
        };
    }
    None
}

fn string_map_member<'a>(member: &str, value: TypeTarget<'a>) -> Option<TypeTarget<'a>> {
    let item = match member {
        "get" | "get_mut" => return Some(opt_wrap(value)),
        "iter" | "iter_mut" => {
            TypeTarget::RustTuple(vec![TypeTarget::Builtin("String".to_owned()), value])
        }
        "keys" => TypeTarget::Builtin("String".to_owned()),
        "values" | "values_mut" => value,
        _ => return None,
    };
    Some(iter_of(item))
}
