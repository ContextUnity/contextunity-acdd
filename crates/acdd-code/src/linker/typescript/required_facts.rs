//! Facts that must be fully materialized for TypeScript/JavaScript/Vue import and configuration resolution.

use super::package_exports::javascript;
use crate::languages::{
    dependency_registry, manifests,
    profile::language_profile::LanguageProfile,
    programming::typescript::{commonjs::normalize_ts_import, TYPESCRIPT},
    types::{self as languages, LanguageFamily},
};
use hashbrown::HashSet;
use std::collections::{BTreeMap, BTreeSet};

fn collect_component_export_paths<'a>(
    catalog: &[(&str, &str)],
    scope: &str,
    exports: impl Iterator<Item = (&'a str, &'a str)>,
    dependencies: &dependency_registry::DependencyRegistry,
    required: &mut BTreeSet<String>,
) {
    for (directory, extension) in exports {
        for (candidate, language) in catalog {
            if *language == "typescript"
                && dependency_registry::component_export_matches_provider(
                    candidate,
                    scope,
                    directory,
                    extension,
                    dependencies,
                )
            {
                required.insert((*candidate).to_owned());
            }
        }
    }
}

fn collect_rule_configuration_exports(
    rule: &manifests::syntax::SyntaxRule,
    (path, scope, config_path): (&str, &str, &str),
    config: &crate::semantic::typed_facts::TypedFacts,
    catalog: &[(&str, &str)],
    dependencies: &dependency_registry::DependencyRegistry,
    selected: &mut BTreeSet<(String, String, String, String)>,
    required: &mut BTreeSet<String>,
) {
    let manifests::syntax::SyntaxOperation::ComponentEnvironment {
        ref modules,
        ref callable_imports,
        ..
    } = rule.operation
    else {
        return;
    };
    let configurations = config
        .facts
        .nodes
        .iter()
        .find(|node| node.kind == crate::models::tags::NodeKind::Module)
        .and_then(|node| config.flows.get(node))
        .map(|flow| flow.component_configurations());
    for configuration in configurations
        .into_iter()
        .flat_map(|items| manifests::semantic::matching_component_configurations(items, rule))
    {
        if let Some(descriptor) = callable_imports
            .as_ref()
            .filter(|_| configuration.callable_imports.is_some())
        {
            if selected.insert((
                config_path.to_owned(),
                rule.pack.clone(),
                rule.id.to_string(),
                String::new(),
            )) {
                collect_component_export_paths(
                    catalog,
                    scope,
                    descriptor
                        .exports
                        .iter()
                        .map(|e| (e.directory.as_str(), e.extension.as_str())),
                    dependencies,
                    required,
                );
            }
        }
        for (name, addition) in dependency_registry::active_component_module_additions(
            configuration,
            modules,
            rule,
            path,
            dependencies,
        ) {
            if selected.insert((
                config_path.to_owned(),
                rule.pack.clone(),
                rule.id.to_string(),
                name.to_owned(),
            )) {
                collect_component_export_paths(
                    catalog,
                    scope,
                    addition
                        .exports
                        .iter()
                        .map(|e| (e.directory.as_str(), e.extension.as_str())),
                    dependencies,
                    required,
                );
            }
        }
    }
}

pub(super) fn required_configuration_facts(
    facts: &BTreeMap<String, crate::semantic::typed_facts::TypedFacts>,
    catalog: &[(&str, &str)],
    dependencies: &dependency_registry::DependencyRegistry,
) -> BTreeSet<String> {
    let mut required = BTreeSet::new();
    let mut selected = BTreeSet::new();
    for (path, _) in facts.iter().filter(|(_, file)| javascript(&file.facts)) {
        let Some(scope) =
            dependencies.nearest_manifest_scope_for_path(LanguageFamily("javascript"), path)
        else {
            continue;
        };
        for rule in &dependencies.language_context_for_path(path).syntax_rules {
            let manifests::syntax::SyntaxOperation::ComponentEnvironment {
                ref package,
                ref config_file,
                ..
            } = rule.operation
            else {
                continue;
            };
            let Some(config_path) = dependency_registry::component_environment_config_path(
                rule,
                path,
                scope,
                package,
                config_file,
                dependencies,
            ) else {
                continue;
            };
            if catalog
                .iter()
                .any(|(candidate, _)| *candidate == config_path)
            {
                required.insert(config_path.clone());
            }
            if let Some(config) = facts.get(&config_path) {
                collect_rule_configuration_exports(
                    rule,
                    (path, scope, &config_path),
                    config,
                    catalog,
                    dependencies,
                    &mut selected,
                    &mut required,
                );
            }
        }
    }
    required
}

pub(super) fn required_full_facts(
    facts: &dyn crate::models::FactsLookup,
    catalog: &[(&str, &str)],
) -> BTreeSet<String> {
    let mut requested = HashSet::new();
    for (path, file) in facts.iter_facts().filter(|(_, file)| javascript(file)) {
        let imports = file
            .references
            .iter()
            .filter(|reference| reference.kind == "imports")
            .filter_map(|reference| reference.module.as_deref());
        let exports = file
            .nodes
            .iter()
            .filter(|node| node.kind == crate::models::tags::NodeKind::Module)
            .flat_map(|module| {
                module
                    .detail_entry(crate::models::details::NodeDetailKey::EXPORTS)
                    .as_array()
                    .into_iter()
                    .flatten()
            })
            .filter_map(|binding| binding["module"].as_str());
        for import in imports.chain(exports) {
            if let Some(import) = normalize_ts_import(path, import) {
                requested.insert((
                    languages::workspace_path(path).0,
                    import.namespace,
                    import.relative,
                ));
            }
        }
    }
    catalog
        .iter()
        .filter_map(|(path, language)| {
            if !matches!(*language, "javascript" | "typescript" | "vue") {
                return None;
            }
            let (workspace, local) = languages::workspace_path(path);
            let names = [TYPESCRIPT.module_name(path), TYPESCRIPT.module_name(local)];
            requested
                .iter()
                .any(|(owner, name, relative)| {
                    (!relative || *owner == workspace) && names.contains(name)
                })
                .then(|| (*path).to_owned())
        })
        .collect()
}
