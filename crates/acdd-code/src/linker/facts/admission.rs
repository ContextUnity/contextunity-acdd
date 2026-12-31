//! Pre-link admission: which names, providers, and full typed facts a relink requires.

use crate::languages::{self};
use crate::linker::framework;
use crate::linker::profile::traits;
use crate::linker::profile::ProfileLinker;
use crate::models::{tags::NodeKind, Facts, Node};
use std::collections::BTreeMap;

/// Reports whether reference identities in `facts` must be diffed for incremental relinking.
pub(crate) fn needs_reference_identity_inner(path: &str, facts: &Facts) -> bool {
    let language = facts
        .nodes
        .iter()
        .find(|node| node.kind == NodeKind::Module)
        .map_or("", |node| node.language.as_str());
    languages::by_id(language)
        .map_or(
            &traits::GENERIC_LINKER as &dyn traits::LanguageLinker,
            |profile| profile.linker(),
        )
        .needs_reference_identity(path, facts)
}
/// Reports whether stored reference identities differ between `old` and `new` facts.
pub(crate) fn reference_identity_changed_inner(path: &str, old: &Facts, new: &Facts) -> bool {
    let language = new
        .nodes
        .iter()
        .find(|node| node.kind == NodeKind::Module)
        .map_or("", |node| node.language.as_str());
    languages::by_id(language)
        .map_or(
            &traits::GENERIC_LINKER as &dyn traits::LanguageLinker,
            |profile| profile.linker(),
        )
        .reference_identity_changed(path, old, new)
}

/// Resolves full typed facts required for linker resolution.
pub(crate) fn required_full_typed_facts_inner(
    facts: &BTreeMap<String, crate::semantic::typed_facts::TypedFacts>,
    affected: &std::collections::BTreeSet<String>,
    catalog: &[(&str, &str)],
    dependencies: &languages::dependency_registry::DependencyRegistry,
    named_candidates: &std::collections::BTreeSet<String>,
    route_catalog: &[Node],
) -> std::collections::BTreeSet<String> {
    // Indexed old/new named selectors include providers for presently missing joins.
    // Hydrate them at the same convergence boundary as ordinary import providers.
    let mut required = named_candidates.clone();
    let route_nodes: Vec<_> = route_catalog.iter().collect();
    let routes = framework::routes::RouteIndex::build(&route_nodes);
    collect_http_client_route_paths(facts, &routes, dependencies, &mut required);
    let mut projection_owners = affected.clone();
    for (path, file) in facts {
        for node in &file.nodes {
            let Some(flow) = file
                .flows
                .get(node)
                .filter(|flow| !flow.fact_limit_exceeded)
            else {
                continue;
            };
            if flow.symbol_attachments().next().is_some()
                || flow.factory_results().next().is_some()
                || flow.named_bindings().next().is_some()
                || flow.endpoint_requests().next().is_some()
            {
                projection_owners.insert(path.clone());
            }
            for request in flow.endpoint_requests() {
                use crate::semantic::types::primitives::StaticString;
                if let (
                    StaticString::Literal { value: url },
                    StaticString::Literal { value: method },
                ) = (&request.url, &request.method)
                {
                    required.extend(
                        routes
                            .matching_routes_in_context(method, url, None, "")
                            .into_iter()
                            .map(|route| route.path.clone()),
                    );
                }
            }
            if node
                .detail_entry(crate::models::details::NodeDetailKey::URL_STATUS)
                .as_str()
                == Some("local_unverified")
                && languages::by_id(node.language.as_str()).is_some_and(|profile| {
                    profile
                        .linker()
                        .is_local_unverified_request(node, flow, path, dependencies)
                })
            {
                let (method, url) = node.name.split_once(' ').unwrap_or(("GET", &node.name));
                required.extend(
                    routes
                        .matching_routes_in_context(method, url, None, "")
                        .into_iter()
                        .map(|route| route.path.clone()),
                );
            }
        }
    }
    let mut seen = std::collections::BTreeSet::new();
    for profile in languages::profiles().filter(|profile| seen.insert(profile.id())) {
        let linker = profile.linker();
        required.extend(linker.required_full_facts(facts, &projection_owners, catalog));
        required.extend(linker.required_configuration_facts(facts, catalog, dependencies));
    }
    required
}

fn collect_http_client_route_paths(
    facts: &BTreeMap<String, crate::semantic::typed_facts::TypedFacts>,
    routes: &framework::routes::RouteIndex<'_>,
    dependencies: &languages::dependency_registry::DependencyRegistry,
    required: &mut std::collections::BTreeSet<String>,
) {
    let target_contexts = framework::routes::HttpTargetContexts::build(
        facts
            .iter()
            .filter(|(_, file)| {
                file.references.iter().any(|reference| {
                    reference.kind == "calls_endpoint"
                        && matches!(
                            reference.receiver_hint,
                            Some(crate::models::ReceiverHint::ConfiguredReference { .. })
                        )
                })
            })
            .map(|(path, _)| path.as_str()),
        dependencies,
    );
    for (path, file) in facts {
        let rules = dependencies.language_context_for_path(path);
        for reference in file
            .references
            .iter()
            .filter(|reference| reference.kind == "calls_endpoint")
        {
            let Some(crate::models::ReceiverHint::ConfiguredReference { origin }) =
                &reference.receiver_hint
            else {
                continue;
            };
            let is_http_call = rules.syntax_rules.iter().any(|rule| {
                rule.pack == origin.pack
                    && rule.id.as_str() == origin.rule
                    && matches!(
                        rule.operation,
                        languages::manifests::syntax::SyntaxOperation::HttpClientCall { .. }
                    )
            });
            let Some(context) = is_http_call
                .then(|| target_contexts.get(path, origin))
                .flatten()
            else {
                continue;
            };
            let (method, url) = reference
                .expression
                .split_once(' ')
                .unwrap_or(("ANY", &reference.expression));
            required.extend(
                routes
                    .matching_routes_in_context(method, url, Some(context), path)
                    .into_iter()
                    .map(|route| route.path.clone()),
            );
        }
    }
}

/// Seeds shared-name invalidation from exports and configured factory results.
/// Discovers configured callable provider paths across dependencies.
pub(crate) fn configured_callable_provider_paths<'a>(
    changed: &std::collections::BTreeSet<String>,
    catalog: impl IntoIterator<Item = (&'a str, &'a str)>,
    dependencies: &languages::dependency_registry::DependencyRegistry,
) -> std::collections::BTreeSet<String> {
    let Some(family) = languages::profile::callable_provider_family() else {
        return std::collections::BTreeSet::new();
    };
    let directories = collect_callable_provider_directories(changed, dependencies, family);
    if directories.is_empty() {
        return std::collections::BTreeSet::new();
    }
    catalog
        .into_iter()
        .filter_map(|(path, language)| {
            if !languages::by_id(language).is_some_and(|p| {
                p.flags()
                    .has(languages::profile::language_profile::ProfileFlags::CALLABLE_PROVIDERS)
            }) {
                return None;
            }
            let (directory, _) = path.rsplit_once('/').unwrap_or(("", path));
            let selectors = directories.get(directory)?;
            selectors
                .iter()
                .any(|(scope, extension)| {
                    path.ends_with(extension)
                        && dependencies.nearest_manifest_scope_for_path(family, path)
                            == Some(scope.as_str())
                })
                .then(|| path.to_owned())
        })
        .collect()
}

fn collect_callable_provider_directories(
    changed: &std::collections::BTreeSet<String>,
    dependencies: &languages::dependency_registry::DependencyRegistry,
    family: languages::LanguageFamily,
) -> std::collections::BTreeMap<String, std::collections::BTreeSet<(String, String)>> {
    let mut directories =
        std::collections::BTreeMap::<String, std::collections::BTreeSet<(String, String)>>::new();
    for path in changed {
        let Some(scope) = dependencies.nearest_manifest_scope_for_path(family, path) else {
            continue;
        };
        for rule in &dependencies.language_context_for_path(path).syntax_rules {
            let languages::manifests::syntax::SyntaxOperation::ComponentEnvironment {
                package,
                config_file,
                callable_imports: Some(descriptor),
                ..
            } = &rule.operation
            else {
                continue;
            };
            let config = if scope.is_empty() {
                config_file.clone()
            } else {
                format!("{scope}/{config_file}")
            };
            if path != &config
                || !rule
                    .activation_family()
                    .is_some_and(|family| dependencies.declares_for_path(family, path, package))
            {
                continue;
            }
            for selector in &descriptor.exports {
                let directory = if scope.is_empty() {
                    selector.directory.clone()
                } else {
                    format!("{scope}/{}", selector.directory)
                };
                directories
                    .entry(directory)
                    .or_default()
                    .insert((scope.to_owned(), selector.extension.clone()));
            }
        }
    }
    directories
}

/// Seeds shared-name invalidation from exports and configured factory results.
/// Resolves configured result names from typed facts.
pub(crate) fn configured_result_names(
    facts: &crate::semantic::typed_facts::TypedFacts,
    dependencies: &languages::dependency_registry::DependencyRegistry,
) -> std::collections::BTreeSet<String> {
    let mut names = std::collections::BTreeSet::new();
    for node in &facts.facts.nodes {
        for export in node
            .detail_entry(crate::models::details::NodeDetailKey::EXPORTS)
            .as_array()
            .into_iter()
            .flatten()
        {
            for key in ["name", "local"] {
                if let Some(name) = export[key].as_str() {
                    names.insert(name.to_owned());
                }
            }
        }
        let Some(flow) = facts.flows.get(node) else {
            continue;
        };
        for factory in flow.factory_results() {
            names.insert(factory.binding.clone());
        }
        extend_component_result_names(node, flow, dependencies, &mut names);
    }
    names
}

fn extend_component_result_names(
    node: &Node,
    flow: &crate::semantic::types::model::ValueFlowFacts,
    dependencies: &languages::dependency_registry::DependencyRegistry,
    names: &mut std::collections::BTreeSet<String>,
) {
    for rule in &dependencies
        .language_context_for_path(&node.path)
        .syntax_rules
    {
        let languages::manifests::syntax::SyntaxOperation::ComponentEnvironment { modules, .. } =
            &rule.operation
        else {
            continue;
        };
        for configuration in flow
            .component_configurations()
            .filter(|fact| fact.origin.pack == rule.pack && fact.origin.rule == rule.id.as_str())
        {
            for module in &configuration.modules {
                if let Some(descriptor) = modules.get(module) {
                    names.extend(descriptor.call_results.keys().cloned());
                }
            }
        }
    }
}
