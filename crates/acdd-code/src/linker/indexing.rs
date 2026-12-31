use crate::linker::model::types::LinkerIndex;
use crate::linker::profile::ProfileLinker;
use crate::models::interner::{LinkerInterner, SymbolId};
use crate::models::{tags::NodeKind, Facts, Node};
use crate::{
    languages::{
        self, dependency_registry::DependencyRegistry, ImportPath, LanguageFamily, LanguageProfile,
    },
    linker::profile::traits::{ImportNormalizationContext, ModulesByNamespace, PackageExports},
};
use hashbrown::HashMap;
use rayon::prelude::*;

const PARALLEL_LINKER_PREP_MIN_FILES: usize = 32;
use std::path::Path;

pub(super) struct NamespaceIndexes<'a> {
    pub(super) profiles: HashMap<&'a str, &'static dyn LanguageProfile>,
    pub(super) normalized_imports: HashMap<(&'a str, &'a str), Option<ImportPath>>,
    pub(super) modules_by_namespace: ModulesByNamespace<'a>,
}

impl<'a> NamespaceIndexes<'a> {
    fn collect_modules_by_namespace(
        nodes: &[&'a Node],
        profiles: &HashMap<&str, &'static dyn LanguageProfile>,
        dependency_registry: &'a DependencyRegistry,
    ) -> ModulesByNamespace<'a> {
        let test_files: hashbrown::HashSet<&str> = nodes
            .iter()
            .filter(|node| node.kind == NodeKind::Module && node.is_test)
            .map(|node| node.path.as_str())
            .collect();
        let mut modules_by_namespace: ModulesByNamespace<'a> = HashMap::new();
        for node in nodes.iter().filter(|node| {
            node.kind == NodeKind::Module
                || (node.kind == NodeKind::ModuleDeclaration
                    && (!node.is_test || test_files.contains(node.path.as_str()))
                    && node.detail_entry(crate::models::details::NodeDetailKey::INLINE_MODULE)
                        == true)
        }) {
            let Some(profile) = profiles.get(node.path.as_str()) else {
                continue;
            };
            for namespace in collect_node_namespaces(node, *profile, dependency_registry) {
                let modules = modules_by_namespace
                    .entry(profile.family())
                    .or_default()
                    .entry(namespace)
                    .or_default();
                if !modules.iter().any(|existing| existing.id == node.id) {
                    modules.push(node);
                }
            }
        }
        modules_by_namespace
    }

    pub(super) fn build(
        all: &'a (dyn crate::FactsLookup + Sync),
        nodes: &[&'a Node],
        root: Option<&Path>,
        dependency_registry: &'a DependencyRegistry,
    ) -> Self {
        let profiles: HashMap<&str, &'static dyn LanguageProfile> = all
            .iter_facts()
            .filter_map(|(path, facts)| {
                facts
                    .nodes
                    .iter()
                    .find(|node| node.kind == NodeKind::Module)
                    .and_then(|node| languages::by_id(node.language.as_str()))
                    .map(|profile| (path, profile))
            })
            .collect();
        let mut family_module_stems: HashMap<LanguageFamily, std::collections::HashSet<&str>> =
            HashMap::new();
        for (path, profile) in &profiles {
            if let Some(stem) = profile.linker().family_module_stem(path) {
                family_module_stems
                    .entry(profile.family())
                    .or_default()
                    .insert(stem);
            }
        }
        let files: Vec<_> = all.iter_facts().collect();
        let norm_ctx = ImportNormalizationContext {
            root,
            dependencies: dependency_registry,
            profiles: &profiles,
            family_module_stems: &family_module_stems,
        };
        let normalize_file = |file: &(&'a str, &'a Facts)| {
            let (path, facts) = *file;
            let mut normalized_imports = HashMap::new();
            if let Some(profile) = profiles.get(path).copied() {
                profile.linker().normalize_file_imports(
                    profile,
                    path,
                    facts,
                    &norm_ctx,
                    &mut normalized_imports,
                );
            }
            normalized_imports
        };
        let build_imports = || {
            if files.len() >= PARALLEL_LINKER_PREP_MIN_FILES {
                files.par_iter().flat_map_iter(normalize_file).collect()
            } else {
                files.iter().flat_map(normalize_file).collect()
            }
        };
        let build_modules =
            || Self::collect_modules_by_namespace(nodes, &profiles, dependency_registry);
        let (normalized_imports, modules_by_namespace) =
            if files.len() >= PARALLEL_LINKER_PREP_MIN_FILES {
                rayon::join(build_imports, build_modules)
            } else {
                (build_imports(), build_modules())
            };

        Self {
            profiles,
            normalized_imports,
            modules_by_namespace,
        }
    }
}

fn collect_node_namespaces(
    node: &Node,
    profile: &'static dyn LanguageProfile,
    dependency_registry: &DependencyRegistry,
) -> Vec<String> {
    let (workspace, local_path) = languages::workspace_path(&node.path);
    let mut namespaces = vec![node.qualname.clone()];
    if !workspace.is_empty() && node.qualname.starts_with(&format!("{workspace}.")) {
        namespaces.push(node.qualname[workspace.len() + 1..].to_string());
    }
    if node.kind == NodeKind::Module {
        let local_module = profile.module_name(local_path);
        if !namespaces.contains(&local_module) {
            namespaces.push(local_module);
        }
    }
    profile
        .linker()
        .module_namespaces(profile, node, dependency_registry, &mut namespaces);
    if node.kind == NodeKind::Module {
        if let Some(source_relative) = local_path
            .split_once("/src/")
            .map(|(_, relative)| relative)
            .or_else(|| local_path.strip_prefix("src/"))
        {
            let source_module = profile.module_name(source_relative);
            if !namespaces.contains(&source_module) {
                namespaces.push(source_module);
            }
        }
    }
    namespaces
}

/// Pairs the only runtime module in `modules` with the declaration files sharing its workspace and module
/// name: `modules` keeps the runtime module, and the first declaration file is returned.
pub(in crate::linker) fn prefer_runtime_module<'a>(
    modules: &mut Vec<&'a Node>,
) -> Option<&'a Node> {
    if modules.len() < 2 {
        return None;
    }
    let (declarations, runtime): (Vec<&Node>, Vec<&Node>) =
        modules.iter().copied().partition(|node| {
            languages::by_id(node.language.as_str())
                .is_some_and(|profile| profile.is_declaration_file(&node.path))
        });
    let [provider] = runtime[..] else {
        return None;
    };
    let identity = |node: &'a Node| {
        (
            languages::workspace_path(&node.path).0,
            languages::module_name(&node.path),
        )
    };
    let module = identity(provider);
    if declarations.iter().any(|node| identity(node) != module) {
        return None;
    }
    *modules = runtime;
    declarations.first().copied()
}

pub(super) fn package_exports<'index, 'a>(
    profiles: &'index HashMap<&'a str, &'static dyn LanguageProfile>,
    modules_by_namespace: &'index ModulesByNamespace<'a>,
    by_module: &'index HashMap<&'a str, Vec<&'a Node>>,
    node_rebindings: &'index crate::linker::model::types::NodeBindingIndex,
    all: &'a dyn crate::FactsLookup,
    dependencies: &DependencyRegistry,
    interner: &mut LinkerInterner<'a>,
) -> HashMap<&'static str, PackageExports<'a>> {
    let language_profiles: HashMap<&'static str, &'static dyn LanguageProfile> = profiles
        .values()
        .map(|profile| (profile.id(), *profile))
        .collect();
    let mut package_exports: HashMap<&'static str, PackageExports<'a>> = language_profiles
        .into_iter()
        .map(|(id, profile)| {
            (
                id,
                profile.linker().package_exports(
                    interner,
                    node_rebindings,
                    all,
                    modules_by_namespace,
                    by_module,
                    dependencies,
                ),
            )
        })
        .collect();
    package_exports.insert("", HashMap::new());
    package_exports
}

pub(super) struct InheritanceIndexes<'a> {
    pub(super) python_members: super::python::receivers::PythonMembers<'a>,
    #[cfg(feature = "lang-rust")]
    pub(super) rust_members: super::rust::profile_linker::RustMembers<'a>,
}

impl<'a> InheritanceIndexes<'a> {
    pub(super) fn build(
        all: &'a (dyn crate::FactsLookup + Sync),
        interner: &LinkerInterner<'a>,
        #[cfg(feature = "lang-rust")] flows: Option<
            &'a HashMap<SymbolId, &'a crate::semantic::typed_facts::FlowState>,
        >,
        index: LinkerIndex<'a>,
        dependency_registry: &'a DependencyRegistry,
        #[cfg(feature = "lang-rust")] rust_forwarding: &super::rust::forwarding::RustForwarding<'a>,
    ) -> Self {
        let build_python = || {
            #[cfg(feature = "lang-python")]
            {
                super::python::base_resolution::build_python_members(
                    all,
                    interner,
                    index,
                    dependency_registry,
                )
            }
            #[cfg(not(feature = "lang-python"))]
            {
                let _ = (interner, index, dependency_registry);
                super::python::receivers::PythonMembers::build(
                    all,
                    |_, _| super::python::receivers::Base::Unknown,
                    |_, _| None,
                )
            }
        };
        #[cfg(feature = "lang-rust")]
        let (python_members, rust_members) = rayon::join(build_python, || {
            super::rust::profile_linker::RustMembers::build(
                all,
                interner,
                flows,
                rust_forwarding,
                dependency_registry,
            )
        });
        #[cfg(not(feature = "lang-rust"))]
        let python_members = build_python();
        Self {
            python_members,
            #[cfg(feature = "lang-rust")]
            rust_members,
        }
    }
}

pub(in crate::linker) fn has_indexed_name(
    interner: &LinkerInterner<'_>,
    index: &super::NodeBindingIndex,
    node: &Node,
    name: &str,
) -> bool {
    interner
        .lookup_symbol(name)
        .is_some_and(|name| has_indexed_symbol(interner, index, node, name))
}

pub(in crate::linker) fn has_indexed_symbol(
    interner: &LinkerInterner<'_>,
    index: &super::NodeBindingIndex,
    node: &Node,
    name: SymbolId,
) -> bool {
    interner
        .lookup_symbol(&node.id)
        .is_some_and(|node| has_indexed_symbol_id(index, node, name))
}

pub(in crate::linker) fn has_indexed_symbol_id(
    index: &super::NodeBindingIndex,
    node: SymbolId,
    name: SymbolId,
) -> bool {
    index
        .get(&node)
        .is_some_and(|names| names.binary_search(&name).is_ok())
}
