use crate::languages::{self, LanguageFamily};
use crate::models::Node;
use crate::semantic::typed_facts::FlowState;
use hashbrown::HashMap;

pub(in crate::linker) struct TemplateRootRegistry<'a> {
    by_root: HashMap<
        &'a str,
        Vec<(
            &'a Node,
            &'a crate::semantic::types::framework_facts::ExtractionRuleOrigin,
        )>,
    >,
}

impl<'a> TemplateRootRegistry<'a> {
    pub(in crate::linker) fn build(
        all: &'a dyn crate::FactsLookup,
        dependencies: &languages::dependency_registry::DependencyRegistry,
        flows: Option<&HashMap<crate::models::interner::SymbolId, &'a FlowState>>,
        interner: &crate::models::interner::LinkerInterner<'a>,
    ) -> Self {
        let mut by_root: HashMap<
            &str,
            Vec<(
                &Node,
                &crate::semantic::types::framework_facts::ExtractionRuleOrigin,
            )>,
        > = HashMap::new();
        for (path, source) in all.iter_facts() {
            let mut roots = source
                .nodes
                .iter()
                .filter(|node| {
                    node.kind == crate::models::tags::NodeKind::TemplateLoaderRoot
                        && node.language == crate::models::tags::LanguageId::Python
                })
                .peekable();
            if roots.peek().is_none() {
                continue;
            }
            let rules = dependencies.language_context_for_path(path);
            for node in roots {
                let Some(FlowState::Valid { facts, .. }) = interner
                    .lookup_symbol(&node.id)
                    .and_then(|id| flows.and_then(|flows| flows.get(&id).copied()))
                else {
                    continue;
                };
                let Some(origin) = facts.rule_origins().find(|origin| {
                    rules.syntax_rules.iter().any(|rule| {
                        rule.pack == origin.pack
                            && rule.id.as_str() == origin.rule
                            && matches!(
                                &rule.operation,
                                languages::manifests::syntax::SyntaxOperation::TemplateLoader {
                                    package,
                                    ..
                                } if rule.activation_family().is_some_and(|family| {
                                    dependencies.declares_for_path(family, path, package)
                                })
                            )
                    })
                }) else {
                    continue;
                };
                if !source_imports_are_external(path, node, all, dependencies) {
                    continue;
                }
                by_root.entry(&node.name).or_default().push((node, origin));
            }
        }
        Self { by_root }
    }

    pub(in crate::linker) fn admits(
        &self,
        path: &str,
        dependencies: &languages::dependency_registry::DependencyRegistry,
        pack: &str,
    ) -> bool {
        let rules = dependencies.language_context_for_path(path);
        if !rules.syntax_rules.iter().any(|rule| {
            matches!(
                &rule.operation,
                languages::manifests::syntax::SyntaxOperation::TemplateLoader { package, .. }
                    if rule.activation_family().is_some_and(|family| {
                        dependencies.declares_for_path(family, path, package)
                    })
            )
        }) {
            return false;
        }
        let Some(scope) =
            dependencies.nearest_manifest_scope_for_path(LanguageFamily("python"), path)
        else {
            return false;
        };
        let mut providers = 0;
        let mut prefix = path.rsplit_once('/').map(|(dir, _)| dir);
        while let Some(dir) = prefix {
            if let Some(nodes) = self.by_root.get(dir) {
                providers += nodes
                    .iter()
                    .filter(|(node, origin)| {
                        if origin.pack != pack {
                            return false;
                        }
                        dependencies
                            .nearest_manifest_scope_for_path(LanguageFamily("python"), &node.path)
                            == Some(scope)
                    })
                    .count();
            }
            prefix = dir.rsplit_once('/').map(|(parent, _)| parent);
        }
        providers == 1
    }
}

fn source_imports_are_external(
    owner: &str,
    node: &Node,
    all: &dyn crate::FactsLookup,
    dependencies: &languages::dependency_registry::DependencyRegistry,
) -> bool {
    let Some(profile) = languages::by_id("python") else {
        return false;
    };
    let Some(scope) = dependencies.nearest_manifest_scope_for_path(LanguageFamily("python"), owner)
    else {
        return false;
    };
    let Some(imports) = node
        .detail_entry(crate::models::details::NodeDetailKey::IMPORT_MODULES)
        .as_array()
        .filter(|imports| !imports.is_empty())
    else {
        return false;
    };
    let src_root = if scope.is_empty() {
        "src".to_owned()
    } else {
        format!("{scope}/src")
    };
    for import in imports {
        let Some(module) = import.as_str() else {
            return false;
        };
        let Some(normalized) = profile
            .normalize_import(owner, module)
            .filter(|import| !import.relative)
        else {
            return false;
        };
        let stem = normalized.namespace.replace('.', "/");
        let indexed_module_at = |directory: &str| {
            [".py", ".pyi", "/__init__.py", "/__init__.pyi"]
                .iter()
                .any(|suffix| {
                    let candidate = if directory.is_empty() {
                        format!("{stem}{suffix}")
                    } else {
                        format!("{directory}/{stem}{suffix}")
                    };
                    all.contains_facts(&candidate)
                })
        };
        let mut directory = owner
            .rsplit_once('/')
            .map_or("", |(directory, _)| directory);
        loop {
            if indexed_module_at(directory) || (directory == scope && indexed_module_at(&src_root))
            {
                return false;
            }
            if directory == scope {
                break;
            }
            directory = directory.rsplit_once('/').map_or("", |(parent, _)| parent);
        }
    }
    true
}
