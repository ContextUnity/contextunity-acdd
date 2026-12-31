//! Resolution of applied generic Rust types such as wrappers, smart pointers, and containers.

use super::primitives::iter_of;
use crate::linker::value_flow::resolve_type;
use crate::linker::value_flow::types::{
    import_path, node_position, RustWrapperKind, SemanticLimits, SemanticResolver, Symbol,
    SymbolRole, TypeTarget,
};
use crate::{
    models::Node,
    semantic::types::primitives::{SourcePosition, TypeExpr},
};

fn resolve_applied_result_alias<'a>(
    owner: &'a Node,
    base: &str,
    args: &[TypeExpr],
    nominal: &Symbol<'a>,
    at: SourcePosition,
    resolver: &impl SemanticResolver<'a>,
) -> Option<TypeTarget<'a>> {
    let result_alias = matches!(
        base,
        "anyhow::Result"
            | "anyhow.Result"
            | "std::io::Result"
            | "std.io.Result"
            | "std::fmt::Result"
            | "std.fmt.Result"
    ) || matches!(
        nominal,
        Symbol::Type(TypeTarget::External { module, .. })
            if matches!(
                import_path(module).as_ref(),
                "anyhow.Result" | "std.io.Result" | "std.fmt.Result"
            )
    );
    if !result_alias || args.len() != 1 {
        return None;
    }
    let mut res = wrapper_type(owner, RustWrapperKind::Result, args, at, resolver, true);
    let ext_mod = match nominal {
        Symbol::Type(TypeTarget::External { module, .. }) => Some(import_path(module)),
        _ => None,
    };
    let err_module = if matches!(base, "std::io::Result" | "std.io.Result")
        || ext_mod.as_deref() == Some("std.io.Result")
    {
        Some("std::io::Error")
    } else if matches!(base, "anyhow::Result" | "anyhow.Result")
        || ext_mod.as_deref() == Some("anyhow.Result")
    {
        Some("anyhow::Error")
    } else if matches!(base, "std::fmt::Result" | "std.fmt.Result")
        || ext_mod.as_deref() == Some("std.fmt.Result")
    {
        Some("std::fmt::Error")
    } else {
        None
    };
    if let (Some(err_module), TypeTarget::RustWrapper { err, .. }) = (err_module, &mut res) {
        *err = Some(Box::new(TypeTarget::External {
            module: err_module.to_owned(),
            import_line: 0,
        }));
    }
    Some(res)
}

fn resolve_applied_external<'a>(
    owner: &'a Node,
    base: &str,
    args: &[TypeExpr],
    nominal: &Symbol<'a>,
    at: SourcePosition,
    resolver: &impl SemanticResolver<'a>,
) -> Option<TypeTarget<'a>> {
    if matches!(nominal, Symbol::Type(TypeTarget::Local(_))) {
        return None;
    }
    let module = generic_external_container(base, nominal)?;
    let resolve_arg = |idx: usize| {
        args.get(idx)
            .map(|arg| resolve_type(owner, arg, at, resolver, SemanticLimits::default()))
            .unwrap_or(TypeTarget::Unknown)
    };
    match module {
        "std::collections::HashMap"
        | "hashbrown::HashMap"
        | "std::collections::BTreeMap"
        | "indexmap::IndexMap"
        | "serde_json::Map" => {
            let (k, v) = if module == "serde_json::Map" && args.is_empty() {
                (
                    TypeTarget::Builtin("String".to_owned()),
                    TypeTarget::External {
                        module: "serde_json::Value".to_owned(),
                        import_line: 0,
                    },
                )
            } else if args.len() >= 2 {
                (resolve_arg(0), resolve_arg(1))
            } else {
                (TypeTarget::Unknown, TypeTarget::Unknown)
            };
            let wrapper = match module {
                "std::collections::BTreeMap" => "BTreeMap",
                "indexmap::IndexMap" => "IndexMap",
                _ => "HashMap",
            };
            return Some(TypeTarget::RustDeref {
                wrapper,
                target: Box::new(TypeTarget::RustTuple(vec![k, v])),
            });
        }
        "std::sync::OnceLock"
        | "std::sync::Mutex"
        | "parking_lot::Mutex"
        | "tokio::sync::Mutex"
        | "std::sync::RwLock"
        | "parking_lot::RwLock"
        | "tokio::sync::RwLock"
        | "std::cell::RefCell"
        | "std::thread::LocalKey"
        | "tokio::task::JoinHandle"
            if args.len() == 1 =>
        {
            let wrapper = match module {
                "std::sync::OnceLock" => "OnceLock",
                "std::sync::Mutex" | "parking_lot::Mutex" | "tokio::sync::Mutex" => "Mutex",
                "std::sync::RwLock" | "parking_lot::RwLock" | "tokio::sync::RwLock" => "RwLock",
                "std::cell::RefCell" => "RefCell",
                "std::thread::LocalKey" => "LocalKey",
                _ => "JoinHandle",
            };
            return Some(TypeTarget::RustDeref {
                wrapper,
                target: Box::new(TypeTarget::RustTuple(vec![resolve_arg(0)])),
            });
        }
        _ => {}
    }
    Some(TypeTarget::External {
        module: module.to_owned(),
        import_line: 0,
    })
}

fn resolve_applied_smart_ptr<'a>(
    owner: &'a Node,
    args: &[TypeExpr],
    nominal: &Symbol<'a>,
    at: SourcePosition,
    resolver: &impl SemanticResolver<'a>,
) -> Option<TypeTarget<'a>> {
    let Symbol::Type(target) = nominal else {
        return None;
    };
    if args.len() != 1 {
        return None;
    }
    let wrapper = deref_wrapper(target)?;
    let mut pointee = resolve_type(owner, &args[0], at, resolver, SemanticLimits::default());
    if matches!(pointee, TypeTarget::Unknown) {
        if let TypeExpr::Applied { base, .. } = &args[0] {
            if let Symbol::Type(TypeTarget::External {
                module,
                import_line,
            }) = resolver.resolve_symbol(owner, base, at, SymbolRole::Type)
            {
                if matches!(
                    import_path(&module).split('.').next(),
                    Some("std" | "alloc" | "core")
                ) {
                    pointee = TypeTarget::External {
                        module,
                        import_line,
                    };
                }
            }
        }
    }
    Some(TypeTarget::RustDeref {
        wrapper,
        target: Box::new(pointee),
    })
}

pub(in crate::linker) fn resolve_applied<'a>(
    owner: &'a Node,
    base: &str,
    args: &[TypeExpr],
    nominal: &Symbol<'a>,
    at: SourcePosition,
    resolver: &impl SemanticResolver<'a>,
) -> Option<TypeTarget<'a>> {
    if owner.language != crate::models::tags::LanguageId::Rust {
        return None;
    }
    let resolve_item = |item: &TypeExpr| {
        Box::new(resolve_type(
            owner,
            item,
            at,
            resolver,
            SemanticLimits::default(),
        ))
    };
    if matches!(
        base,
        "Iterator"
            | "std::iter::Iterator"
            | "core::iter::Iterator"
            | "std.iter.Iterator"
            | "core.iter.Iterator"
            | "DoubleEndedIterator"
            | "std::iter::DoubleEndedIterator"
            | "ExactSizeIterator"
            | "std::iter::ExactSizeIterator"
    ) && args.len() == 1
    {
        return Some(iter_of(*resolve_item(&args[0])));
    }
    let single_arg = |build: &dyn Fn(Box<TypeTarget<'a>>) -> TypeTarget<'a>| {
        Some(match args {
            [item] => build(resolve_item(item)),
            _ => TypeTarget::Unknown,
        })
    };
    if matches!(base, "[]" | "Slice") {
        return single_arg(&|item| TypeTarget::RustSlice { item });
    }
    let typed_container = match base {
        "VecDeque"
        | "std::collections::VecDeque"
        | "std.collections.VecDeque"
        | "alloc::collections::VecDeque"
        | "alloc.collections.VecDeque" => Some("VecDeque"),
        "HashSet" | "std::collections::HashSet" | "std.collections.HashSet" => Some("HashSet"),
        "BTreeSet" | "std::collections::BTreeSet" | "std.collections.BTreeSet" => Some("BTreeSet"),
        _ => None,
    };
    if let Some(container_base) = typed_container {
        return single_arg(&|item| TypeTarget::RustTypedContainer {
            base: container_base,
            item,
        });
    }
    if let Some(res) = resolve_applied_result_alias(owner, base, args, nominal, at, resolver) {
        return Some(res);
    }
    let is_collection = matches!(
        base,
        "Vec" | "std::vec::Vec" | "alloc::vec::Vec" | "std.vec.Vec" | "alloc.vec.Vec"
    ) || matches!(nominal, Symbol::Type(target) if standard_collection(target));
    if is_collection {
        return single_arg(&|item| TypeTarget::RustCollection { item });
    }
    if let Some(wrapped) =
        resolve_applied_standard_wrapper(owner, base, args, nominal, at, resolver)
    {
        return Some(wrapped);
    }
    if let Some(smart_ptr) = resolve_applied_smart_ptr(owner, args, nominal, at, resolver) {
        return Some(smart_ptr);
    }
    if matches!(
        base,
        "Cow" | "std::borrow::Cow" | "alloc::borrow::Cow" | "std.borrow.Cow" | "alloc.borrow.Cow"
    ) && !args.is_empty()
    {
        return Some(TypeTarget::RustDeref {
            wrapper: "Cow",
            target: resolve_item(args.last().expect("non-empty Cow args")),
        });
    }
    if let Some(ext) = resolve_applied_external(owner, base, args, nominal, at, resolver) {
        return Some(ext);
    }
    resolve_applied_local_type(owner, nominal, resolver)
}

fn resolve_applied_standard_wrapper<'a>(
    owner: &'a Node,
    base: &str,
    args: &[TypeExpr],
    nominal: &Symbol<'a>,
    at: SourcePosition,
    resolver: &impl SemanticResolver<'a>,
) -> Option<TypeTarget<'a>> {
    let wrapper = match base {
        "Option"
        | "std::option::Option"
        | "core::option::Option"
        | "std.option.Option"
        | "core.option.Option" => Some(RustWrapperKind::Option),
        "Result"
        | "std::result::Result"
        | "core::result::Result"
        | "std.result.Result"
        | "core.result.Result" => Some(RustWrapperKind::Result),
        _ => match nominal {
            Symbol::Type(target) => standard_wrapper(target),
            _ => None,
        },
    }?;
    let valid_arity = match wrapper {
        RustWrapperKind::Option => args.len() == 1,
        RustWrapperKind::Result => args.len() == 2 || (args.len() == 1 && base == "Result"),
    };
    if !valid_arity {
        return Some(TypeTarget::Unknown);
    }
    Some(wrapper_type(
        owner,
        wrapper,
        args,
        at,
        resolver,
        args.len() == 1,
    ))
}

fn resolve_applied_local_type<'a>(
    owner: &'a Node,
    nominal: &Symbol<'a>,
    resolver: &impl SemanticResolver<'a>,
) -> Option<TypeTarget<'a>> {
    let Symbol::Type(TypeTarget::Local(node)) = nominal else {
        return None;
    };
    if node.kind == crate::models::tags::NodeKind::Type {
        let alias = resolver
            .value_flow(node)
            .and_then(|facts| facts.alias_type.as_ref())?;
        return Some(resolve_type(
            node,
            alias,
            node_position(node),
            resolver,
            SemanticLimits::default(),
        ));
    }
    (owner.language == crate::models::tags::LanguageId::Rust
        && matches!(node.kind.as_str(), "struct" | "enum"))
    .then_some(TypeTarget::Local(node))
}

fn generic_external_container(base: &str, nominal: &Symbol<'_>) -> Option<&'static str> {
    let from_name = |name: &str| -> Option<&'static str> {
        match import_path(name).as_ref() {
            "HashMap" | "std.collections.HashMap" => Some("std::collections::HashMap"),
            "BTreeMap" | "std.collections.BTreeMap" => Some("std::collections::BTreeMap"),
            "hashbrown.HashMap" => Some("hashbrown::HashMap"),
            "hashbrown.HashSet" => Some("hashbrown::HashSet"),
            "indexmap.IndexMap" | "IndexMap" => Some("indexmap::IndexMap"),
            "indexmap.IndexSet" | "IndexSet" => Some("indexmap::IndexSet"),
            "serde_json.Map" | "serde_json.map.Map" => Some("serde_json::Map"),
            "OnceLock" | "std.sync.OnceLock" => Some("std::sync::OnceLock"),
            "std.sync.Mutex" => Some("std::sync::Mutex"),
            "parking_lot.Mutex" => Some("parking_lot::Mutex"),
            "tokio.sync.Mutex" => Some("tokio::sync::Mutex"),
            "std.sync.RwLock" => Some("std::sync::RwLock"),
            "parking_lot.RwLock" => Some("parking_lot::RwLock"),
            "tokio.sync.RwLock" => Some("tokio::sync::RwLock"),
            "RefCell" | "std.cell.RefCell" => Some("std::cell::RefCell"),
            "LocalKey" | "std.thread.LocalKey" => Some("std::thread::LocalKey"),
            "petgraph.Graph" | "petgraph.graph.Graph" => Some("petgraph::Graph"),
            "petgraph.DiGraph" | "petgraph.graph.DiGraph" => Some("petgraph::DiGraph"),
            "tokio.sync.mpsc.Sender" => Some("tokio::sync::mpsc::Sender"),
            "tokio.sync.mpsc.Receiver" => Some("tokio::sync::mpsc::Receiver"),
            "crossbeam.channel.Sender" => Some("crossbeam::channel::Sender"),
            "crossbeam.channel.Receiver" => Some("crossbeam::channel::Receiver"),
            "JoinHandle" | "tokio.task.JoinHandle" => Some("tokio::task::JoinHandle"),
            _ => None,
        }
    };
    from_name(base).or_else(|| match nominal {
        Symbol::Type(TypeTarget::External { module, .. }) => from_name(module),
        _ => None,
    })
}

fn wrapper_type<'a>(
    owner: &'a Node,
    wrapper: RustWrapperKind,
    args: &[TypeExpr],
    at: SourcePosition,
    resolver: &impl SemanticResolver<'a>,
    aliased_error: bool,
) -> TypeTarget<'a> {
    let ok = resolve_type(owner, &args[0], at, resolver, SemanticLimits::default());
    let err = match wrapper {
        RustWrapperKind::Option => None,
        RustWrapperKind::Result if aliased_error => Some(Box::new(TypeTarget::Unknown)),
        RustWrapperKind::Result => Some(Box::new(resolve_type(
            owner,
            &args[1],
            at,
            resolver,
            SemanticLimits::default(),
        ))),
    };
    TypeTarget::RustWrapper {
        wrapper,
        ok: Box::new(ok),
        err,
    }
}

fn standard_wrapper(target: &TypeTarget<'_>) -> Option<RustWrapperKind> {
    match target {
        TypeTarget::Builtin(name) => match name.as_str() {
            "Option" => Some(RustWrapperKind::Option),
            "Result" => Some(RustWrapperKind::Result),
            _ => None,
        },
        TypeTarget::External { module, .. } => match import_path(module).as_ref() {
            "std.option.Option" | "core.option.Option" => Some(RustWrapperKind::Option),
            "std.result.Result" | "core.result.Result" => Some(RustWrapperKind::Result),
            _ => None,
        },
        _ => None,
    }
}

pub(super) fn standard_collection(target: &TypeTarget<'_>) -> bool {
    match target {
        TypeTarget::Builtin(name) => {
            matches!(name.as_str(), "Vec" | "VecDeque" | "HashSet" | "BTreeSet")
        }
        TypeTarget::External { module, .. } => {
            matches!(
                import_path(module).as_ref(),
                "std.vec.Vec"
                    | "alloc.vec.Vec"
                    | "std.collections.VecDeque"
                    | "alloc.collections.VecDeque"
                    | "std.collections.HashSet"
                    | "std.collections.BTreeSet"
            )
        }
        _ => false,
    }
}

fn deref_wrapper(target: &TypeTarget<'_>) -> Option<&'static str> {
    match target {
        TypeTarget::Builtin(name) if name == "Box" => Some("Box"),
        TypeTarget::External { module, .. } => match import_path(module).as_ref() {
            "std.boxed.Box" | "alloc.boxed.Box" => Some("Box"),
            "std.sync.Arc" | "alloc.sync.Arc" => Some("Arc"),
            "std.rc.Rc" | "alloc.rc.Rc" => Some("Rc"),
            _ => None,
        },
        _ => None,
    }
}
