use crate::interner::LinkerInterner;
use crate::languages::{dependency_registry::DependencyRegistry, LanguageFamily, LanguageProfile};
use crate::linker::model::types::NodeBindingIndex;
use crate::linker::semantic_context::Context;
use crate::linker::traits::ModulesByNamespace;
use crate::linker::value_flow::resolve_type;
use crate::linker::value_flow::types::{SemanticLimits, Symbol, TypeTarget};
use crate::models::{Facts, Node};
use crate::semantic::types::primitives::{SourcePosition, TypeExpr};

pub(in crate::linker) fn is_nullable_generic(
    owner: &Node,
    clean_base: &str,
    nominal: &Symbol<'_>,
) -> bool {
    owner.language == crate::models::tags::LanguageId::Python
        && match nominal {
            Symbol::Type(TypeTarget::Builtin(wrapper)) => {
                matches!(wrapper.as_str(), "Optional" | "Union")
            }
            Symbol::Unknown => matches!(clean_base, "Union" | "Optional"),
            _ => false,
        }
}

pub(in crate::linker) fn collect_union_members<'a>(
    expr: &'a TypeExpr,
    out: &mut Vec<&'a TypeExpr>,
    depth: usize,
) {
    if depth >= crate::languages::MAX_VALUE_FLOW_TYPE_DEPTH {
        return;
    }
    match expr {
        TypeExpr::Named { name } if name == "None" => {}
        TypeExpr::Applied { base, args } => {
            let clean = base.rsplit_once('.').map_or(base.as_str(), |(_, n)| n);
            if matches!(clean, "Union" | "Optional") {
                for arg in args {
                    collect_union_members(arg, out, depth + 1);
                }
            } else {
                out.push(expr);
            }
        }
        _ => out.push(expr),
    }
}

pub(in crate::linker) fn resolve_applied<'a>(
    context: &Context<'a>,
    owner: &'a Node,
    base: &str,
    args: &[TypeExpr],
    nominal: &Symbol<'a>,
    at: SourcePosition,
) -> Option<TypeTarget<'a>> {
    if owner.language != crate::models::tags::LanguageId::Python {
        return None;
    }
    let clean_base = base.rsplit_once('.').map_or(base, |(_, name)| name);
    if is_nullable_generic(owner, clean_base, nominal) {
        return Some(resolve_nullable_applied(
            context, owner, clean_base, args, at,
        ));
    }
    let typing_symbol = matches!(
        nominal,
        Symbol::Type(TypeTarget::Builtin(name)) if name == clean_base
    ) || matches!(
        nominal,
        Symbol::Type(TypeTarget::External { module, .. })
            if matches!(module.as_str(), "typing" | "typing_extensions" | "collections.abc")
    );
    if let Some(special) =
        resolve_python_typing_applied(context, owner, clean_base, args, nominal, typing_symbol, at)
    {
        return Some(special);
    }
    if let Symbol::Type(TypeTarget::Local(node)) = nominal {
        let is_generic = node.kind == crate::models::tags::NodeKind::Class
            && node
                .detail_entry(crate::models::details::NodeDetailKey::BASES)
                .as_str()
                .is_some_and(|bases| {
                    bases.contains("Generic") || bases.contains("Protocol") || bases.contains('[')
                });
        return Some(if is_generic {
            TypeTarget::Local(node)
        } else {
            TypeTarget::Unknown
        });
    }
    None
}

fn resolve_python_typing_applied<'a>(
    context: &Context<'a>,
    owner: &'a Node,
    clean_base: &str,
    args: &[TypeExpr],
    nominal: &Symbol<'a>,
    typing_symbol: bool,
    at: SourcePosition,
) -> Option<TypeTarget<'a>> {
    if clean_base == "Callable" && typing_symbol {
        return Some(match args {
            [_, ret] => {
                let ret_target = resolve_type(owner, ret, at, context, SemanticLimits::default());
                let inner = if matches!(ret_target, TypeTarget::Ambiguous) {
                    TypeTarget::Unknown
                } else {
                    ret_target
                };
                TypeTarget::CallableReturn(Box::new(inner))
            }
            _ => TypeTarget::Unknown,
        });
    }
    if matches!(clean_base, "type" | "Type")
        && (typing_symbol || (clean_base == "type" && matches!(nominal, Symbol::Unknown)))
    {
        if let [inner] = args {
            let inner_target = resolve_type(owner, inner, at, context, SemanticLimits::default());
            if !matches!(inner_target, TypeTarget::Unknown | TypeTarget::Ambiguous) {
                return Some(TypeTarget::ClassType(Box::new(inner_target)));
            }
        }
        return Some(TypeTarget::Unknown);
    }
    None
}

fn resolve_nullable_applied<'a>(
    context: &Context<'a>,
    owner: &'a Node,
    clean_base: &str,
    args: &[TypeExpr],
    at: SourcePosition,
) -> TypeTarget<'a> {
    if owner.kind == crate::models::tags::NodeKind::Type
        || (clean_base == "Optional" && args.len() != 1)
    {
        return TypeTarget::Unknown;
    }
    let mut members = Vec::new();
    for arg in args {
        collect_union_members(arg, &mut members, 0);
    }
    match members.as_slice() {
        [] => TypeTarget::Unknown,
        [single] => resolve_type(owner, single, at, context, SemanticLimits::default()),
        many => match TypeTarget::join(
            many.iter()
                .map(|member| resolve_type(owner, member, at, context, SemanticLimits::default())),
        ) {
            TypeTarget::Candidates {
                exhausted: true, ..
            } => TypeTarget::Candidates {
                targets: Vec::new(),
                complete: false,
                exhausted: true,
            },
            TypeTarget::Candidates {
                targets,
                complete: true,
                exhausted: false,
            } if targets.len() >= 2 => TypeTarget::Candidates {
                targets,
                complete: true,
                exhausted: false,
            },
            _ => TypeTarget::Unknown,
        },
    }
}

pub(in crate::linker) fn has_proven_type_checking(
    path: &str,
    facts: &Facts,
    modules_by_namespace: &ModulesByNamespace<'_>,
    dependencies: &DependencyRegistry,
    family: LanguageFamily,
    interner: &LinkerInterner<'_>,
    node_rebindings: &NodeBindingIndex,
) -> bool {
    let rebound = facts
        .nodes
        .iter()
        .find(|node| node.kind == crate::models::tags::NodeKind::Module && node.path == path)
        .is_some_and(|module| {
            module.rebinding_names().any(|name| name == "TYPE_CHECKING")
                || crate::linker::indexing::has_indexed_name(
                    interner,
                    node_rebindings,
                    module,
                    "TYPE_CHECKING",
                )
        });
    if rebound {
        return false;
    }

    let (workspace, _) = crate::languages::workspace_path(path);
    let is_shadowed = |module_name: &str| {
        modules_by_namespace
            .get(&family)
            .and_then(|namespaces| namespaces.get(module_name))
            .is_some_and(|modules| {
                modules
                    .iter()
                    .any(|module| crate::languages::workspace_path(&module.path).0 == workspace)
            })
    };

    facts.references.iter().any(|reference| {
        if reference.kind != "imports" {
            return false;
        }
        let proves = |module: &str| {
            (module == "typing" && !is_shadowed("typing"))
                || (module == "typing_extensions"
                    && !is_shadowed("typing_extensions")
                    && (dependencies.declares_for_path(family, path, "typing-extensions")
                        || dependencies.declares_for_path(family, path, "typing_extensions")))
        };
        if reference.expression == "TYPE_CHECKING" {
            return reference.module.as_deref().is_some_and(proves);
        }
        reference
            .module
            .as_deref()
            .is_some_and(|module| reference.expression == module && proves(module))
    })
}

pub(in crate::linker) fn type_only_import_is_unproven(
    profile: &dyn LanguageProfile,
    path: &str,
    facts: &Facts,
    modules_by_namespace: &ModulesByNamespace<'_>,
    dependencies: &DependencyRegistry,
    interner: &LinkerInterner<'_>,
    node_rebindings: &NodeBindingIndex,
) -> bool {
    profile.id() == "python"
        && !has_proven_type_checking(
            path,
            facts,
            modules_by_namespace,
            dependencies,
            profile.family(),
            interner,
            node_rebindings,
        )
}
