//! Pre-interning of manifest-rule, workspace, flow, and uncertainty symbols for the compact linker.

use crate::languages;
use crate::linker::semantic_context;
use hashbrown::{HashMap, HashSet};

fn language_context_key_hash(
    workspace: &str,
    families: &std::collections::BTreeSet<&'static str>,
    scopes: &[&str],
) -> u64 {
    use std::hash::{Hash, Hasher};

    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    workspace.hash(&mut hasher);
    for (family, scope) in families.iter().zip(scopes) {
        family.hash(&mut hasher);
        scope.hash(&mut hasher);
    }
    hasher.finish()
}

fn intern_component_environment_rule(
    rule: &languages::manifests::syntax::SyntaxRule,
    path: &str,
    all: &dyn crate::FactsLookup,
    dependency_registry: &languages::dependency_registry::DependencyRegistry,
    interner: &mut crate::models::interner::LinkerInterner<'_>,
    component_name_scopes: &mut HashSet<(String, String, String)>,
) {
    let languages::manifests::syntax::SyntaxOperation::ComponentEnvironment {
        directory,
        extension,
        autoimports,
        builtins,
        modules,
        callable_imports,
        ..
    } = &rule.operation
    else {
        return;
    };
    if let Some(scope) = languages::profile::callable_provider_family()
        .and_then(|family| dependency_registry.nearest_manifest_scope_for_path(family, path))
    {
        let scope_key = (scope.to_owned(), rule.pack.clone(), rule.id.to_string());
        if component_name_scopes.insert(scope_key) {
            for provider_path in all.keys_facts() {
                if let Some((pascal, kebab)) =
                    semantic_context::component_names(provider_path, scope, directory, extension)
                {
                    interner.intern_owned_symbol(pascal);
                    interner.intern_owned_symbol(kebab);
                }
            }
        }
    }
    for name in autoimports.iter().chain(builtins) {
        interner.intern_owned_symbol_str(name);
    }
    if let Some(imports) = callable_imports {
        for alias in &imports.aliases {
            interner.intern_owned_symbol_str(alias);
        }
    }
    for (name, module) in modules {
        interner.intern_owned_symbol_str(name);
        interner.intern_owned_symbol_str(&module.package);
        intern_component_module_members(module, interner);
    }
}

fn intern_component_module_members(
    module: &languages::manifests::syntax::ComponentModule,
    interner: &mut crate::models::interner::LinkerInterner<'_>,
) {
    for component in &module.components {
        interner.intern_owned_symbol_str(component);
    }
    for (callee, members) in &module.call_results {
        interner.intern_owned_symbol_str(callee);
        for member in members {
            interner.intern_owned_symbol_str(member);
        }
    }
}

fn intern_syntax_rule<'a>(
    rule: &languages::manifests::syntax::SyntaxRule,
    path: &str,
    all: &dyn crate::FactsLookup,
    dependency_registry: &'a languages::dependency_registry::DependencyRegistry,
    interner: &mut crate::models::interner::LinkerInterner<'a>,
    component_name_scopes: &mut HashSet<(String, String, String)>,
) {
    interner.intern_owned_symbol_str(&rule.pack);
    interner.intern_owned_symbol_str(rule.id.as_str());
    use languages::manifests::syntax::SyntaxOperation;
    match &rule.operation {
        SyntaxOperation::ComponentEnvironment { .. } => {
            intern_component_environment_rule(
                rule,
                path,
                all,
                dependency_registry,
                interner,
                component_name_scopes,
            );
        }
        SyntaxOperation::ImplicitBuiltins { names } => {
            for name in names {
                interner.intern_owned_symbol_str(name);
            }
        }
        SyntaxOperation::ReceiverType { receiver } => {
            interner.intern_owned_symbol_str(&receiver.name);
            for callback in &receiver.callback_callees {
                interner.intern_owned_symbol_str(callback);
            }
            for factory in &receiver.argument_factories {
                if let languages::manifests::projections::Api::GlobalMember { receiver, member } =
                    &factory.callee
                {
                    let callee = format!("{receiver}.{member}");
                    interner.intern_owned_symbol(callee);
                }
                for literal in &factory.literals {
                    interner.intern_owned_symbol_str(literal);
                }
            }
        }
        SyntaxOperation::NamedBinding {
            binding:
                languages::manifests::projections::NamedBindingForm::CallReference {
                    provider_scopes,
                    ..
                },
            ..
        } => {
            for provider in provider_scopes {
                if let Some(scope) = dependency_registry.named_provider_scope(provider) {
                    interner.intern_path(scope);
                }
            }
        }
        SyntaxOperation::NamedBinding {
            binding:
                languages::manifests::projections::NamedBindingForm::AssignmentDefinition {
                    template_root,
                    ..
                },
            ..
        } => {
            interner.intern_owned_symbol_str(template_root);
        }
        _ => {}
    }
}

pub(in crate::linker) fn intern_manifest_rule_symbols<'a>(
    all: &dyn crate::FactsLookup,
    dependency_registry: &'a languages::dependency_registry::DependencyRegistry,
    interner: &mut crate::models::interner::LinkerInterner<'a>,
) {
    let mut component_name_scopes = HashSet::new();
    let families: std::collections::BTreeSet<&'static str> = languages::profiles()
        .map(|profile| profile.family().0)
        .collect();
    let mut context_representatives = HashMap::<u64, Vec<(&str, Vec<&str>)>>::new();
    let mut context_scopes = Vec::with_capacity(families.len());
    for path in all.keys_facts() {
        let (workspace, _) = languages::workspace_path(path);
        context_scopes.clear();
        for family in &families {
            context_scopes.push(
                dependency_registry
                    .nearest_manifest_scope_for_path(languages::LanguageFamily(family), path)
                    .unwrap_or(workspace),
            );
        }
        let context_hash = language_context_key_hash(workspace, &families, &context_scopes);
        let representatives = context_representatives.entry(context_hash).or_default();
        if representatives.iter().any(|(context_workspace, scopes)| {
            *context_workspace == workspace && scopes.as_slice() == context_scopes.as_slice()
        }) {
            continue;
        }
        representatives.push((workspace, context_scopes.clone()));

        let rules = dependency_registry.language_context_for_path(path);
        for rule in &rules.syntax_rules {
            intern_syntax_rule(
                rule,
                path,
                all,
                dependency_registry,
                interner,
                &mut component_name_scopes,
            );
        }
        for (pack, base) in dependency_registry.hierarchy_return_targets_for_path(path) {
            interner.intern_owned_symbol_str(pack);
            interner.intern_owned_symbol_str(base);
        }
    }
}

pub(in crate::linker) fn intern_workspace_and_flow_symbols<'a>(
    all: &'a dyn crate::FactsLookup,
    dependency_registry: &'a languages::dependency_registry::DependencyRegistry,
    interner: &mut crate::models::interner::LinkerInterner<'a>,
    flows: Option<
        &HashMap<crate::models::interner::SymbolId, &'a crate::semantic::typed_facts::FlowState>,
    >,
    uncertainties: Option<
        &HashMap<
            crate::models::interner::SymbolId,
            &[crate::semantic::types::framework_facts::NamedDefinitionUncertainty],
        >,
    >,
) {
    for path in all.keys_facts() {
        interner.intern_path(languages::workspace_path(path).0);
        for family in languages::profile::manifest_scope_families() {
            if let Some(scope) = dependency_registry.nearest_manifest_scope_for_path(family, path) {
                interner.intern_path(scope);
            }
        }
    }
    if let Some(flows) = flows {
        interner.intern_flow_states(flows);
    }
    if let Some(uncertainties) = uncertainties {
        let mut uncertainty_entries: Vec<_> = uncertainties
            .iter()
            .map(|(&id, &markers)| (id, markers))
            .collect();
        uncertainty_entries.sort_unstable_by_key(|(id, _)| *id);
        for (_, markers) in uncertainty_entries {
            for marker in markers {
                interner.intern_owned_symbol_str(&marker.domain);
                interner.intern_owned_symbol_str(&marker.origin.pack);
                interner.intern_owned_symbol_str(&marker.origin.rule);
                if let crate::semantic::types::primitives::StaticString::Literal { value } =
                    &marker.key
                {
                    interner.intern_owned_symbol_str(value.as_str());
                }
            }
        }
    }
}
