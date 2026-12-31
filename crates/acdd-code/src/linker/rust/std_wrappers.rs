use crate::languages;
use crate::linker::value_flow::types::{import_path, Symbol, TypeTarget};
use crate::models::Node;

pub(in crate::linker) fn nominal_application<'a>(
    owner: &Node,
    nominal: &Symbol<'a>,
) -> Option<TypeTarget<'a>> {
    if owner.language != crate::models::tags::LanguageId::Rust {
        return None;
    }
    match nominal {
        Symbol::Type(TypeTarget::Local(node))
            if matches!(node.kind.as_str(), "struct" | "enum") =>
        {
            Some(TypeTarget::Local(node))
        }
        _ => None,
    }
}

pub(in crate::linker) fn rust_admits_payload(
    owner: &Node,
    wrapper: &TypeTarget<'_>,
    argument_count: usize,
) -> bool {
    owner.language == crate::models::tags::LanguageId::Rust
        && matches!(wrapper, TypeTarget::Builtin(name)
            if (name == "Option" && argument_count == 1)
                || (name == "Result" && argument_count <= 2))
}

pub(in crate::linker) fn standard_member(module: &str, member: &str) -> bool {
    if matches!(member, "new" | "from" | "with_capacity" | "default") {
        return false;
    }
    let module = import_path(module);
    let nominal = match module.as_ref() {
        "std.collections.HashMap"
        | "std.collections.HashSet"
        | "std.collections.BTreeMap"
        | "std.collections.BTreeSet"
        | "std.collections.VecDeque" => module.rsplit_once('.').map_or("", |(_, name)| name),
        "std.string.String" | "alloc.string.String" => "String",
        "std.vec.Vec" | "alloc.vec.Vec" => "Vec",
        "std.path.Path" => "Path",
        "std.path.PathBuf" => "PathBuf",
        "std.option.Option" | "core.option.Option" => "Option",
        "std.result.Result" | "core.result.Result" => "Result",
        "std.borrow.Cow" | "alloc.borrow.Cow" => "Cow",
        "std.ffi.OsStr" => "OsStr",
        "std.ffi.OsString" => "OsString",
        "std.fs.File" => "std::fs::File",
        "std.io.Error" => "std::io::Error",
        "std.sync.OnceLock" => "std::sync::OnceLock",
        "std.sync.Mutex" => "std::sync::Mutex",
        "std.sync.RwLock" => "std::sync::RwLock",
        "std.cell.RefCell" => "std::cell::RefCell",
        "std.thread.LocalKey" => "std::thread::LocalKey",
        "std.fmt.Formatter" | "core.fmt.Formatter" => "std::fmt::Formatter",
        _ => return false,
    };
    languages::by_id("rust").is_some_and(|profile| profile.builtin_member(nominal, member))
}

pub(in crate::linker) fn wrapper_value_member(wrapper: &str, member: &str) -> bool {
    match wrapper {
        "Box" => matches!(member, "as_ref" | "as_mut"),
        "Arc" | "Rc" => matches!(member, "clone" | "as_ref"),
        "Cow" => matches!(member, "into_owned" | "as_ref" | "to_mut" | "clone"),
        "HashMap" | "BTreeMap" | "Range" => {
            languages::by_id("rust").is_some_and(|profile| profile.builtin_member(wrapper, member))
        }
        "IndexMap" => {
            languages::by_id("rust")
                .is_some_and(|profile| profile.builtin_member("HashMap", member))
                || matches!(
                    member,
                    "get_index"
                        | "get_index_mut"
                        | "sort_keys"
                        | "shift_remove"
                        | "swap_remove"
                        | "pop"
                )
        }
        "MapEntry" => matches!(
            member,
            "or_insert"
                | "or_insert_with"
                | "or_insert_with_key"
                | "or_default"
                | "and_modify"
                | "key"
                | "insert"
                | "insert_entry"
                | "get"
                | "get_mut"
                | "into_mut"
                | "remove"
                | "remove_entry"
        ),
        "OnceLock" => matches!(
            member,
            "get" | "get_mut" | "get_or_init" | "get_or_try_init" | "set" | "take" | "into_inner"
        ),
        "LocalKey" => matches!(member, "with" | "try_with"),
        "Mutex" => matches!(
            member,
            "lock" | "try_lock" | "into_inner" | "get_mut" | "is_poisoned" | "clear_poison"
        ),
        "RwLock" => matches!(
            member,
            "read"
                | "write"
                | "try_read"
                | "try_write"
                | "into_inner"
                | "get_mut"
                | "is_poisoned"
                | "clear_poison"
        ),
        "RefCell" => matches!(
            member,
            "borrow"
                | "borrow_mut"
                | "try_borrow"
                | "try_borrow_mut"
                | "into_inner"
                | "replace"
                | "replace_with"
                | "take"
                | "swap"
        ),
        "JoinHandle" => matches!(member, "join" | "abort" | "is_finished"),
        _ => false,
    }
}
