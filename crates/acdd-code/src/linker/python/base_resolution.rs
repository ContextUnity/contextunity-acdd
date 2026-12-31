use super::profile_linker::PYTHON_LINKER;
use crate::languages::{
    dependency_registry::DependencyRegistry,
    types::{self as languages, LanguageFamily},
};
use crate::linker::model::types::{qualified, LinkerIndex, NodeBindingIndex};
use crate::linker::profile::imports::ImportLinker;
use crate::linker::profile::traits::ImportContext;
use crate::models::interner::LinkerInterner;
use crate::models::{
    tags::{EdgeKind, LanguageId, NodeKind},
    Node, Reference,
};
use hashbrown::HashMap;

fn nodes_by_qualname<'index, 'node>(
    by_qual: &'index HashMap<&'node str, Vec<&'node Node>>,
    qualname: &str,
) -> impl Iterator<Item = &'node Node> + 'index {
    by_qual.get(qualname).into_iter().flatten().copied()
}

fn scope_has_binding(
    by_qual: &HashMap<&str, Vec<&Node>>,
    interner: &LinkerInterner<'_>,
    index: &NodeBindingIndex,
    path: &str,
    scope: &str,
    head_id: crate::models::interner::SymbolId,
) -> bool {
    by_qual.get(scope).is_some_and(|nodes| {
        nodes.iter().any(|node| {
            node.path == path
                && interner
                    .lookup_symbol(&node.id)
                    .and_then(|node_id| index.get(&node_id))
                    .is_some_and(|bindings| bindings.binary_search(&head_id).is_ok())
        })
    })
}

fn collect_python_inheritance_imports<'a>(
    all: &'a (dyn crate::FactsLookup + Sync),
    interner: &LinkerInterner<'a>,
    by_id: &HashMap<crate::models::interner::SymbolId, &'a Node>,
) -> HashMap<(&'a str, &'a str, &'a str), Vec<&'a Reference>> {
    let mut inheritance_imports: HashMap<(&str, &str, &str), Vec<&Reference>> = HashMap::new();
    for (path, facts) in all.iter_facts() {
        if !facts
            .nodes
            .iter()
            .any(|node| node.language == LanguageId::Python && node.kind == NodeKind::Class)
        {
            continue;
        }
        for import in facts
            .references
            .iter()
            .filter(|reference| reference.kind == EdgeKind::Imports.as_str())
        {
            if let (Some(alias), Some(owner)) = (
                import.alias.as_deref(),
                interner.lookup_node(by_id, import.source.as_str()),
            ) {
                inheritance_imports
                    .entry((path, owner.qualname.as_str(), alias))
                    .or_default()
                    .push(import);
            }
        }
    }
    inheritance_imports
}

struct PythonBaseLookupCtx<'index, 'a> {
    interner: &'index LinkerInterner<'a>,
    index: LinkerIndex<'a>,
    dependency_registry: &'a DependencyRegistry,
    inheritance_imports: &'index HashMap<(&'a str, &'a str, &'a str), Vec<&'a Reference>>,
}

fn resolve_python_imported_base<'a>(
    ctx: &PythonBaseLookupCtx<'_, 'a>,
    class: &Node,
    import: &'a Reference,
    tail: &str,
    key: &mut String,
) -> crate::linker::python::receivers::Base<'a> {
    use crate::linker::python::receivers::Base;
    let Some(_profile) = ctx.index.profiles.get(class.path.as_str()).copied() else {
        return Base::Unknown;
    };
    let normalized = ctx
        .index
        .normalized_imports
        .get(&(
            class.path.as_str(),
            import.module.as_deref().unwrap_or(&import.expression),
        ))
        .and_then(Option::as_ref);
    let Some(normalized) = normalized else {
        return Base::Unknown;
    };
    let mut modules: Vec<_> = ctx
        .index
        .modules_by_namespace
        .get(&LanguageFamily("python"))
        .and_then(|all_namespaces| all_namespaces.get(&normalized.namespace))
        .into_iter()
        .flatten()
        .copied()
        .collect();
    let workspace = languages::workspace_path(&class.path).0;
    if modules
        .iter()
        .any(|module| languages::workspace_path(&module.path).0 == workspace)
    {
        modules.retain(|module| languages::workspace_path(&module.path).0 == workspace);
    } else if normalized.relative {
        modules.clear();
    }
    let mut targets = Vec::new();
    PYTHON_LINKER.resolve_import(&mut ImportContext {
        path: &class.path,
        interner: ctx.interner,
        dependencies: ctx.dependency_registry,
        reference: import,
        language_state: None,
        normalized: Some(normalized),
        selected_namespace: &normalized.namespace,
        family: LanguageFamily("python"),
        modules: &mut modules,
        candidates: &mut targets,
        modules_by_namespace: ctx.index.modules_by_namespace,
        by_module: ctx.index.by_module,
        by_qual: ctx.index.by_qual,
        package_exports: &ctx.index.package_exports["python"],
        lookup_key: key,
    });
    if !tail.is_empty() {
        targets = targets
            .iter()
            .flat_map(|target| {
                nodes_by_qualname(ctx.index.by_qual, &format!("{}.{}", target.qualname, tail))
                    .filter(move |node| node.path == target.path)
            })
            .collect();
    }
    targets.retain(|target| target.kind == NodeKind::Class);
    targets.sort_by_key(|target| &target.id);
    targets.dedup_by_key(|target| &target.id);
    if targets.len() == 1 {
        return Base::Local(&targets[0].id);
    }
    if targets.is_empty() && modules.is_empty() && !normalized.relative {
        let module = import.module.as_deref().unwrap_or(&import.expression);
        let candidate = if import.expression == module {
            tail
        } else if tail.is_empty() {
            import.expression.as_str()
        } else {
            ""
        };
        let canonical = (!candidate.is_empty())
            .then(|| {
                crate::languages::profile::vocabularies::resolve_class(
                    crate::languages::profile::vocabularies::ClassVocab::PythonClass,
                    module,
                    candidate,
                )
            })
            .flatten()
            .map(str::to_owned)
            .unwrap_or_else(|| {
                let mut canonical = module.to_owned();
                if import.expression != module {
                    canonical.push('.');
                    canonical.push_str(&import.expression);
                }
                if !tail.is_empty() {
                    canonical.push('.');
                    canonical.push_str(tail);
                }
                canonical
            });
        return Base::External(canonical, module, import.line);
    }
    Base::Unknown
}

fn resolve_python_base<'a>(
    ctx: &PythonBaseLookupCtx<'_, 'a>,
    class: &Node,
    expression: &str,
) -> crate::linker::python::receivers::Base<'a> {
    use crate::linker::python::receivers::Base;
    let (head, tail) = expression.split_once('.').unwrap_or((expression, ""));
    let Some(head_id) = ctx.interner.lookup_symbol(head) else {
        return Base::Unknown;
    };
    let mut scope = class
        .qualname
        .rsplit_once('.')
        .map_or("", |(parent, _)| parent);
    let mut key = String::new();
    while !scope.is_empty() {
        if let Some(resolved) = resolve_python_base_in_scope(
            ctx,
            class,
            (scope, expression, head, head_id, tail),
            &mut key,
        ) {
            return resolved;
        }
        scope = scope.rsplit_once('.').map_or("", |(parent, _)| parent);
    }
    if expression == "object" {
        Base::External("builtins.object".into(), "builtins", 0)
    } else {
        Base::Unknown
    }
}

fn resolve_python_base_in_scope<'a>(
    ctx: &PythonBaseLookupCtx<'_, 'a>,
    class: &Node,
    (scope, expression, head, head_id, tail): (
        &str,
        &str,
        &str,
        crate::models::interner::SymbolId,
        &str,
    ),
    key: &mut String,
) -> Option<crate::linker::python::receivers::Base<'a>> {
    use crate::linker::python::receivers::Base;
    let imports = ctx
        .inheritance_imports
        .get(&(class.path.as_str(), scope, head))
        .map(Vec::as_slice)
        .unwrap_or(&[]);
    if scope_has_binding(
        ctx.index.by_qual,
        ctx.interner,
        ctx.index.node_rebindings,
        &class.path,
        scope,
        head_id,
    ) {
        return Some(Base::Unknown);
    }
    let local: Vec<_> = nodes_by_qualname(ctx.index.by_qual, qualified(key, scope, expression))
        .filter(|node| node.path == class.path && node.kind == NodeKind::Class)
        .collect();
    if local.len() == 1 {
        let shadowed = imports
            .iter()
            .any(|import| import.line > local[0].line && import.line <= class.line);
        return Some(if shadowed {
            Base::Unknown
        } else {
            Base::Local(&local[0].id)
        });
    }
    if local.len() > 1 {
        return Some(Base::Unknown);
    }
    if !imports.is_empty() {
        let import = match imports {
            [single] => *single,
            many => {
                let mut runtime = many.iter().copied().filter(|import| {
                    !matches!(
                        import.receiver_hint,
                        Some(crate::models::ReceiverHint::TypeOnlyImport)
                    )
                });
                match (runtime.next(), runtime.next()) {
                    (Some(single), None) => single,
                    _ => return Some(Base::Unknown),
                }
            }
        };
        if import.line > class.line {
            return Some(Base::Unknown);
        }
        return Some(resolve_python_imported_base(ctx, class, import, tail, key));
    }
    scope_has_binding(
        ctx.index.by_qual,
        ctx.interner,
        ctx.index.node_bindings,
        &class.path,
        scope,
        head_id,
    )
    .then_some(Base::Unknown)
}

/// Builds Python class-hierarchy receiver lookups using indexed imports and workspace bindings.
pub(in crate::linker) fn build_python_members<'a>(
    all: &'a (dyn crate::FactsLookup + Sync),
    interner: &LinkerInterner<'a>,
    index: LinkerIndex<'a>,
    dependency_registry: &'a DependencyRegistry,
) -> crate::linker::python::receivers::PythonMembers<'a> {
    use crate::linker::python::receivers::PythonMembers;

    let inheritance_imports = collect_python_inheritance_imports(all, interner, index.by_id);
    let lookup_ctx = PythonBaseLookupCtx {
        interner,
        index,
        dependency_registry,
        inheritance_imports: &inheritance_imports,
    };

    PythonMembers::build(
        all,
        |class, expression| resolve_python_base(&lookup_ctx, class, expression),
        |path, base| {
            let (pack, rule) =
                dependency_registry.class_hierarchy_authority_for_path(path, base, None)?;
            Some((rule.provider.as_str(), pack, rule))
        },
    )
}
