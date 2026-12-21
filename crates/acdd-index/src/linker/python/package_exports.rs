use crate::interner::LinkerInterner;
use crate::languages::{
    dependency_registry::DependencyRegistry,
    programming::python::common::normalize_python_import,
    types::{self as languages, LanguageFamily},
};
use crate::linker::model::types::NodeBindingIndex;
use crate::linker::traits::{insert_package_export, package_export, PackageExports};
use crate::models::{Facts, Node};
use hashbrown::{HashMap, HashSet};
use std::collections::BTreeSet;

pub(super) fn prefer_live_declaration(candidates: &mut Vec<&Node>) -> bool {
    let latest_assignment = candidates
        .iter()
        .filter(|node| node.kind == crate::models::tags::NodeKind::Variable)
        .map(|node| node.line)
        .max();
    let latest_declaration = candidates
        .iter()
        .filter(|node| node.kind != crate::models::tags::NodeKind::Variable)
        .map(|node| node.line)
        .max();
    if let (Some(assignment), Some(declaration)) = (latest_assignment, latest_declaration) {
        if assignment > declaration {
            candidates.clear();
            return true;
        } else {
            candidates.retain(|node| node.kind != crate::models::tags::NodeKind::Variable);
        }
    }
    false
}

pub(super) fn python_required_full_facts(
    facts: &dyn crate::models::FactsLookup,
    affected: &BTreeSet<String>,
    catalog: &[(&str, &str)],
) -> BTreeSet<String> {
    let (requested, cross_workspace) = collect_requested_python_imports(facts, affected);
    catalog
        .iter()
        .filter(|&&(path, language)| {
            language == "python"
                && matches_requested_python_module(path, &requested, &cross_workspace)
        })
        .map(|&(path, _)| path.to_owned())
        .collect()
}

fn collect_requested_python_imports<'a>(
    facts: &'a dyn crate::models::FactsLookup,
    affected: &BTreeSet<String>,
) -> (HashMap<&'a str, HashSet<String>>, HashSet<String>) {
    let mut requested = HashMap::<&'a str, HashSet<String>>::new();
    let mut cross_workspace = HashSet::<String>::new();
    for (path, file) in facts.iter_facts() {
        let Some(module) = file.nodes.iter().find(|node| {
            node.kind == crate::models::tags::NodeKind::Module
                && node.language == crate::models::tags::LanguageId::Python
        }) else {
            continue;
        };
        let workspace = languages::workspace_path(path).0;
        for reference in file.references.iter().filter(|reference| {
            reference.kind == "imports"
                && (affected.contains(path) || reference.source == module.id)
        }) {
            let Some(import) = reference
                .module
                .as_deref()
                .and_then(|name| normalize_python_import(path, name))
            else {
                continue;
            };
            let has_member = reference.expression != "*"
                && reference.module.as_deref() != Some(reference.expression.as_str());
            let names = requested.entry(workspace).or_default();
            if has_member {
                names.insert(format!("{}.{}", import.namespace, reference.expression));
            }
            if !import.relative && import.namespace.contains('.') {
                cross_workspace.insert(import.namespace.clone());
                if has_member {
                    cross_workspace
                        .insert(format!("{}.{}", import.namespace, reference.expression));
                }
            }
            names.insert(import.namespace);
        }
        collect_python_lazy_export_imports(
            path,
            module,
            workspace,
            &mut requested,
            &mut cross_workspace,
        );
    }
    (requested, cross_workspace)
}

fn collect_python_lazy_export_imports<'a>(
    path: &str,
    module: &crate::models::Node,
    workspace: &'a str,
    requested: &mut HashMap<&'a str, HashSet<String>>,
    cross_workspace: &mut HashSet<String>,
) {
    for export in module
        .detail_entry(crate::models::details::NodeDetailKey::LAZY_EXPORTS)
        .as_array()
        .into_iter()
        .flatten()
    {
        let Some(import) =
            lazy_import_path(module, export).and_then(|name| normalize_python_import(path, &name))
        else {
            continue;
        };
        if !import.relative
            && export["relative_to_module"].as_bool() != Some(true)
            && import.namespace.contains('.')
        {
            cross_workspace.insert(import.namespace.clone());
        }
        requested
            .entry(workspace)
            .or_default()
            .insert(import.namespace);
    }
}

fn matches_requested_python_module(
    path: &str,
    requested: &HashMap<&str, HashSet<String>>,
    cross_workspace: &HashSet<String>,
) -> bool {
    let (workspace, local_path) = languages::workspace_path(path);
    let names = requested.get(workspace);
    let matches = |name: &str| {
        names.is_some_and(|names| names.contains(name)) || cross_workspace.contains(name)
    };
    let module_name = |p: &str| languages::module_stem(p).replace('/', ".");
    let src_name = local_path
        .split_once("/src/")
        .map(|(_, path)| module_name(path))
        .or_else(|| local_path.strip_prefix("src/").map(module_name));
    matches(&module_name(path))
        || matches(&module_name(local_path))
        || src_name.as_ref().is_some_and(|name| matches(name))
}

pub(super) fn resolve_export<'a>(
    exports: &PackageExports<'a>,
    interner: &LinkerInterner<'_>,
    module: &Node,
    name: &str,
) -> Option<&'a Node> {
    package_export(exports, interner, module.path.as_str(), name).flatten()
}

fn node_rebound(
    module: &Node,
    name: &str,
    interner: &LinkerInterner<'_>,
    node_rebindings: &NodeBindingIndex,
) -> bool {
    module.rebinding_names().any(|candidate| candidate == name)
        || interner
            .lookup_symbol(&module.id)
            .zip(interner.lookup_symbol(name))
            .is_some_and(|(module_id, name_id)| {
                node_rebindings
                    .get(&module_id)
                    .is_some_and(|names| names.binary_search(&name_id).is_ok())
            })
}

fn lazy_import_path(module: &Node, export: &serde_json::Value) -> Option<String> {
    let path = export["module"].as_str()?;
    if export["relative_to_module"].as_bool() != Some(true) || !path.starts_with('.') {
        return Some(path.to_owned());
    }
    let levels = path.bytes().take_while(|byte| *byte == b'.').count();
    let mut namespace = module.qualname.as_str();
    for _ in 1..levels {
        namespace = namespace.rsplit_once('.')?.0;
    }
    let tail = &path[levels..];
    Some(if tail.is_empty() {
        namespace.to_owned()
    } else {
        format!("{namespace}.{tail}")
    })
}

/// Single importer-aware admission gate for Python module providers exposed via configured roots.
pub(super) fn python_provider_admits(
    dependencies: &DependencyRegistry,
    importer_path: &str,
    module_node: &Node,
    namespace: &str,
) -> bool {
    let Some(profile) = crate::languages::by_id("python") else {
        return true;
    };
    crate::languages::dependency_registry::python_roots::python_import_root_admits(
        dependencies,
        importer_path,
        module_node,
        namespace,
        |rel| profile.module_name(rel),
    )
}

fn export_provider<'a>(
    path: &str,
    module_path: &str,
    modules: &HashMap<LanguageFamily, HashMap<String, Vec<&'a Node>>>,
    dependencies: &DependencyRegistry,
) -> Option<&'a Node> {
    let import = normalize_python_import(path, module_path)?;
    let providers = modules
        .get(&LanguageFamily("python"))?
        .get(&import.namespace)?;
    let workspace = languages::workspace_path(path).0;
    let mut selected: Vec<_> = providers
        .iter()
        .copied()
        .filter(|provider| {
            languages::workspace_path(&provider.path).0 == workspace
                && python_provider_admits(dependencies, path, provider, &import.namespace)
        })
        .collect();
    if selected.is_empty() && !import.relative && import.namespace.contains('.') {
        selected.extend(providers.iter().copied().filter(|provider| {
            languages::workspace_path(&provider.path).0 != workspace
                && python_provider_admits(dependencies, path, provider, &import.namespace)
        }));
    }
    prefer_runtime_module(&mut selected);
    match selected.as_slice() {
        [provider] => Some(*provider),
        _ => None,
    }
}

struct PythonExportBinding<'a> {
    owner: &'a str,
    name: &'a str,
    provider: Option<&'a Node>,
    member: Option<&'a str>,
}

fn register_export<'a>(
    exports: &mut PackageExports<'a>,
    interner: &mut LinkerInterner<'a>,
    pending: &mut Vec<(&'a str, &'a str, &'a Node, &'a str)>,
    seen: &mut HashSet<(&'a str, &'a str)>,
    binding: PythonExportBinding<'a>,
    by_module: &HashMap<&str, Vec<&'a Node>>,
) {
    let PythonExportBinding {
        owner,
        name,
        provider,
        member,
    } = binding;
    if !seen.insert((owner, name)) {
        insert_package_export(exports, interner, owner, name, None);
        pending.retain(|(path, alias, _, _)| *path != owner || *alias != name);
        return;
    }
    let Some(provider) = provider else {
        return;
    };
    let path_id = interner.intern_path(owner);
    let name_id = interner.intern_symbol(name);
    let target = exports
        .entry(path_id)
        .or_default()
        .entry(name_id)
        .or_insert(None);
    let Some(member) = member else {
        *target = Some(provider);
        return;
    };
    let qualified = format!("{}.{}", provider.qualname, member);
    let mut candidates: Vec<&Node> = by_module
        .get(provider.path.as_str())
        .into_iter()
        .flatten()
        .copied()
        .filter(|node| {
            node.kind != crate::models::tags::NodeKind::Component && node.qualname == qualified
        })
        .collect();
    prefer_live_declaration(&mut candidates);
    crate::linker::traits::filter_stubs_and_overloads(&mut candidates);
    if candidates.len() == 1
        && candidates[0].kind == crate::models::tags::NodeKind::Variable
        && provider
            .detail_entry(crate::models::details::NodeDetailKey::EXPORTS)
            .as_array()
            .is_some_and(|items| {
                items.iter().any(|export| {
                    export["name"].as_str() == Some(member) && export["local"].as_str().is_some()
                })
            })
    {
        pending.push((owner, name, provider, member));
        return;
    }
    if candidates.len() == 1 {
        *target = Some(candidates[0]);
    } else if candidates.is_empty() {
        pending.push((owner, name, provider, member));
    }
}

/// Resolves the provider of `from <import_path> import <member>`: a member not declared in
/// the provider module resolves to its `<import_path>.<member>` submodule when one exists.
fn import_provider<'a, 'm>(
    path: &str,
    import_path: &str,
    member: Option<&'m str>,
    modules_by_namespace: &HashMap<LanguageFamily, HashMap<String, Vec<&'a Node>>>,
    by_module: &HashMap<&str, Vec<&'a Node>>,
    dependencies: &DependencyRegistry,
) -> (Option<&'a Node>, Option<&'m str>) {
    let provider = export_provider(path, import_path, modules_by_namespace, dependencies);
    let Some(name) = member else {
        return (provider, member);
    };
    if let Some(parent) = provider {
        let qualified = format!("{}.{}", parent.qualname, name);
        let declared = by_module
            .get(parent.path.as_str())
            .into_iter()
            .flatten()
            .any(|node| {
                node.qualname == qualified && node.kind != crate::models::tags::NodeKind::Component
            });
        if declared {
            return (provider, member);
        }
    }
    let separator = if import_path.ends_with('.') { "" } else { "." };
    let child_path = format!("{import_path}{separator}{name}");
    match export_provider(path, &child_path, modules_by_namespace, dependencies) {
        Some(child) => (Some(child), None),
        None => (provider, member),
    }
}

pub(super) fn package_exports<'a>(
    interner: &mut LinkerInterner<'a>,
    node_rebindings: &NodeBindingIndex,
    all: impl IntoIterator<Item = &'a Facts>,
    modules_by_namespace: &HashMap<LanguageFamily, HashMap<String, Vec<&'a Node>>>,
    by_module: &HashMap<&str, Vec<&'a Node>>,
    dependencies: &DependencyRegistry,
) -> PackageExports<'a> {
    let mut exports: PackageExports<'a> = HashMap::new();
    let mut pending = Vec::new();
    let mut seen = HashSet::new();
    for facts in all {
        let Some(module) = facts.nodes.iter().find(|node| {
            node.kind == crate::models::tags::NodeKind::Module
                && node.language == crate::models::tags::LanguageId::Python
        }) else {
            continue;
        };
        let path = module.path.as_str();
        collect_python_import_exports(
            (facts, module, path),
            (&mut exports, interner, &mut pending, &mut seen),
            (
                node_rebindings,
                modules_by_namespace,
                by_module,
                dependencies,
            ),
        );
        for export in module
            .detail_entry(crate::models::details::NodeDetailKey::EXPORTS)
            .as_array()
            .into_iter()
            .flatten()
        {
            let Some(name) = export["name"].as_str() else {
                continue;
            };
            insert_package_export(&mut exports, interner, path, name, None);
            let provider = export["module"]
                .as_str()
                .and_then(|module_path| {
                    export_provider(path, module_path, modules_by_namespace, dependencies)
                })
                .or_else(|| {
                    (export["local"].as_str().is_some() && export["module"].is_null())
                        .then_some(module)
                });
            register_export(
                &mut exports,
                interner,
                &mut pending,
                &mut seen,
                PythonExportBinding {
                    owner: path,
                    name,
                    provider,
                    member: export["local"].as_str(),
                },
                by_module,
            );
        }
        for export in module
            .detail_entry(crate::models::details::NodeDetailKey::LAZY_EXPORTS)
            .as_array()
            .into_iter()
            .flatten()
        {
            let Some(name) = export["name"].as_str().filter(|name| {
                !seen.contains(&(path, *name))
                    && !node_rebound(module, name, interner, node_rebindings)
            }) else {
                continue;
            };
            let Some(import_path) = lazy_import_path(module, export) else {
                continue;
            };
            let provider = export_provider(path, &import_path, modules_by_namespace, dependencies)
                .filter(|provider| {
                    export["relative_to_module"].as_bool() != Some(true)
                        || languages::workspace_path(&provider.path).0
                            == languages::workspace_path(path).0
                });
            register_export(
                &mut exports,
                interner,
                &mut pending,
                &mut seen,
                PythonExportBinding {
                    owner: path,
                    name,
                    provider,
                    member: export["member"].as_str(),
                },
                by_module,
            );
        }
    }
    loop {
        let before = pending.len();
        pending.retain(|(owner, name, provider, member)| {
            let target = resolve_export(&exports, interner, provider, member);
            if let Some(target) = target {
                insert_package_export(&mut exports, interner, owner, name, Some(target));
                false
            } else {
                true
            }
        });
        if pending.len() == before {
            break;
        }
    }
    exports
}

type PythonPendingExports<'a> = Vec<(&'a str, &'a str, &'a Node, &'a str)>;

type NamespaceModules<'a> = HashMap<LanguageFamily, HashMap<String, Vec<&'a Node>>>;

fn collect_python_import_exports<'a>(
    (facts, module, path): (&'a Facts, &'a Node, &'a str),
    (exports, interner, pending, seen): (
        &mut PackageExports<'a>,
        &mut LinkerInterner<'a>,
        &mut PythonPendingExports<'a>,
        &mut HashSet<(&'a str, &'a str)>,
    ),
    (node_rebindings, modules_by_namespace, by_module, dependencies): (
        &NodeBindingIndex,
        &NamespaceModules<'a>,
        &HashMap<&str, Vec<&'a Node>>,
        &DependencyRegistry,
    ),
) {
    for reference in facts
        .references
        .iter()
        .filter(|reference| reference.kind == "imports" && reference.source == module.id)
    {
        let (Some(alias), Some(import_path)) =
            (reference.alias.as_deref(), reference.module.as_deref())
        else {
            continue;
        };
        if node_rebound(module, alias, interner, node_rebindings) {
            insert_package_export(exports, interner, path, alias, None);
            continue;
        }
        if reference.expression == import_path
            && import_path.contains('.')
            && import_path.split('.').next() == Some(alias)
        {
            continue;
        }
        let member = (reference.module.as_deref() != Some(reference.expression.as_str()))
            .then_some(reference.expression.as_str());
        let (provider, member) = import_provider(
            path,
            import_path,
            member,
            modules_by_namespace,
            by_module,
            dependencies,
        );
        register_export(
            exports,
            interner,
            pending,
            seen,
            PythonExportBinding {
                owner: path,
                name: alias,
                provider,
                member,
            },
            by_module,
        );
    }
}

pub(super) fn prefer_runtime_module<'a>(modules: &mut Vec<&'a Node>) -> Option<&'a Node> {
    if modules.len() != 2 {
        return None;
    }
    let runtime = modules.iter().position(|node| node.path.ends_with(".py"));
    let stub = modules.iter().position(|node| node.path.ends_with(".pyi"));
    let (Some(runtime), Some(stub)) = (runtime, stub) else {
        return None;
    };
    let runtime_stem = modules[runtime].path.strip_suffix(".py");
    let stub_stem = modules[stub].path.strip_suffix(".pyi");
    if runtime_stem == stub_stem
        && languages::workspace_path(&modules[runtime].path).0
            == languages::workspace_path(&modules[stub].path).0
    {
        let stub_node = modules[stub];
        modules.swap(0, runtime);
        modules.truncate(1);
        return Some(stub_node);
    }
    None
}
