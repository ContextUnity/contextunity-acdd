const PARALLEL_LINKER_PREP_MIN_NODES: usize = 2048;

use crate::interner;
use crate::languages::profile::ProfileLinker;

use crate::languages::{self};
use crate::models::{compact_graph::CompactGraph as Graph, Graph as PublicGraph};
use crate::models::{tags, Facts, Node};
use hashbrown::{HashMap, HashSet};
use rayon::prelude::*;
use std::collections::BTreeMap;
use std::path::Path;

use model::compact::{compare_coverage, compare_edges, GraphPart};
pub(crate) mod facts;
pub(crate) mod framework;
pub(crate) mod html;
mod indexing;
pub(crate) mod javascript;
pub mod model;
pub(crate) mod python;
pub(crate) mod resolution;
#[cfg(feature = "lang-rust")]
pub(crate) mod rust;
pub(crate) mod semantic_context;
pub mod traits;
pub(crate) mod typescript;
/// Intra-procedural receiver and call value-flow inference engine.
pub mod value_flow;
pub(crate) mod vue;
use crate::models::tags::NodeKind;
pub(crate) use model::types::qualified;
pub(crate) use model::types::LinkerIndex;
pub use model::types::NodeBindingIndex;

/// Reports whether reference identities in `facts` must be diffed for incremental relinking.
pub fn needs_reference_identity(path: &str, facts: &Facts) -> bool {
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
pub fn reference_identity_changed(path: &str, old: &Facts, new: &Facts) -> bool {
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
pub fn required_full_typed_facts(
    facts: &BTreeMap<String, crate::typed_facts::TypedFacts>,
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
                use crate::semantic::StaticString;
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
    facts: &BTreeMap<String, crate::typed_facts::TypedFacts>,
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
                    && rule.id == origin.rule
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
pub fn configured_callable_provider_paths<'a>(
    changed: &std::collections::BTreeSet<String>,
    catalog: impl IntoIterator<Item = (&'a str, &'a str)>,
    dependencies: &languages::dependency_registry::DependencyRegistry,
) -> std::collections::BTreeSet<String> {
    let directories = collect_callable_provider_directories(changed, dependencies);
    if directories.is_empty() {
        return std::collections::BTreeSet::new();
    }
    catalog
        .into_iter()
        .filter_map(|(path, language)| {
            if language != "typescript" {
                return None;
            }
            let (directory, _) = path.rsplit_once('/').unwrap_or(("", path));
            let selectors = directories.get(directory)?;
            selectors
                .iter()
                .any(|(scope, extension)| {
                    path.ends_with(extension)
                        && dependencies.nearest_manifest_scope_for_path(
                            languages::LanguageFamily("javascript"),
                            path,
                        ) == Some(scope.as_str())
                })
                .then(|| path.to_owned())
        })
        .collect()
}

fn collect_callable_provider_directories(
    changed: &std::collections::BTreeSet<String>,
    dependencies: &languages::dependency_registry::DependencyRegistry,
) -> std::collections::BTreeMap<String, std::collections::BTreeSet<(String, String)>> {
    let mut directories =
        std::collections::BTreeMap::<String, std::collections::BTreeSet<(String, String)>>::new();
    for path in changed {
        let Some(scope) = dependencies
            .nearest_manifest_scope_for_path(languages::LanguageFamily("javascript"), path)
        else {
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
pub fn configured_result_names(
    facts: &crate::typed_facts::TypedFacts,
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
    flow: &crate::semantic::ValueFlowFacts,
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
            .filter(|fact| fact.origin.pack == rule.pack && fact.origin.rule == rule.id)
        {
            for module in &configuration.modules {
                if let Some(descriptor) = modules.get(module) {
                    names.extend(descriptor.call_results.keys().cloned());
                }
            }
        }
    }
}

type InternedFlows<'a> = HashMap<interner::SymbolId, &'a crate::typed_facts::FlowState>;
type InternedUncertainties<'a> =
    HashMap<interner::SymbolId, &'a [crate::semantic::NamedDefinitionUncertainty]>;

fn intern_flow_inputs<'a>(
    files: impl Iterator<Item = (&'a Facts, &'a crate::typed_facts::FlowStore)>,
    interner: &interner::LinkerInterner<'_>,
) -> (
    InternedFlows<'a>,
    InternedUncertainties<'a>,
    HashSet<interner::SymbolId>,
) {
    let mut flows = HashMap::new();
    let mut uncertainties = HashMap::new();
    let mut faults = HashSet::new();
    for (facts, store) in files {
        for node in &facts.nodes {
            if let Some(state) = store.state(node) {
                flows.insert(
                    interner
                        .lookup_symbol(&node.id)
                        .expect("node id is interned"),
                    state,
                );
            }
        }
        uncertainties.extend(store.named_uncertainty_entries().map(|(owner, markers)| {
            (
                interner
                    .lookup_symbol(owner)
                    .expect("uncertainty owner is interned"),
                markers,
            )
        }));
        faults.extend(store.named_uncertainty_faults().map(|owner| {
            interner
                .lookup_symbol(owner)
                .expect("fault owner is interned")
        }));
    }
    (flows, uncertainties, faults)
}

/// Links compact catalog symbols using dependency registry.
pub fn link_compact_catalog_with_registry(
    catalog: &crate::typed_facts::SymbolCatalog,
    root: Option<&Path>,
    dependencies: &languages::dependency_registry::DependencyRegistry,
) -> Graph {
    let mut interner = interner::LinkerInterner::from_catalog(&catalog.files);
    let (flows, uncertainties, faults) = intern_flow_inputs(
        catalog
            .files
            .values()
            .map(|file| (&file.facts, &file.flows)),
        &interner,
    );
    link_compact_impl(
        &catalog.files,
        None,
        root,
        dependencies,
        &mut interner,
        CompactLinkInputs {
            flows: Some(&flows),
            uncertainties: Some(&uncertainties),
            faults: Some(&faults),
        },
        Some(&catalog.occurrences),
    )
}

/// Links cross-file symbol, import, and framework relations across `all` using `dependency_registry`.
pub fn link_with_registry(
    all: &BTreeMap<String, Facts>,
    owners: Option<&std::collections::BTreeSet<String>>,
    root: Option<&Path>,
    dependency_registry: &languages::dependency_registry::DependencyRegistry,
) -> PublicGraph {
    link_compact_with_registry(all, owners, root, dependency_registry).into()
}

/// Links compact graph using untyped facts and dependency registry.
fn link_compact_with_registry(
    all: &BTreeMap<String, Facts>,
    owners: Option<&std::collections::BTreeSet<String>>,
    root: Option<&Path>,
    dependency_registry: &languages::dependency_registry::DependencyRegistry,
) -> Graph {
    let mut interner = interner::LinkerInterner::from_catalog(all);
    let (flows, stored_uncertainties, mut faults) = intern_flow_inputs(
        all.values().map(|file| (file, &file.semantic.flows)),
        &interner,
    );
    let mut retained = HashMap::new();
    for node in all.values().flat_map(|file| &file.nodes) {
        match crate::typed_facts::FlowStore::read_named_uncertainties(node) {
            Ok(markers) if !markers.is_empty() => {
                retained.insert(
                    interner
                        .lookup_symbol(&node.id)
                        .expect("node id is interned"),
                    markers,
                );
            }
            Err(_) => {
                faults.insert(
                    interner
                        .lookup_symbol(&node.id)
                        .expect("node id is interned"),
                );
            }
            _ => {}
        }
    }
    retained.extend(
        stored_uncertainties
            .into_iter()
            .map(|(owner, markers)| (owner, markers.to_vec())),
    );
    let uncertainties: HashMap<_, _> = retained
        .iter()
        .map(|(owner, markers)| (*owner, markers.as_slice()))
        .collect();
    link_compact_impl(
        all,
        owners,
        root,
        dependency_registry,
        &mut interner,
        CompactLinkInputs {
            flows: (!flows.is_empty()).then_some(&flows),
            uncertainties: Some(&uncertainties),
            faults: Some(&faults),
        },
        None,
    )
}

/// Links compact graph using typed facts and dependency registry.
pub fn link_compact_with_typed_registry(
    all: &BTreeMap<String, crate::typed_facts::TypedFacts>,
    owners: Option<&std::collections::BTreeSet<String>>,
    root: Option<&Path>,
    dependency_registry: &languages::dependency_registry::DependencyRegistry,
) -> Graph {
    let mut interner = interner::LinkerInterner::from_catalog(all);
    let (flows, uncertainties, faults) = intern_flow_inputs(
        all.values().map(|file| (&file.facts, &file.flows)),
        &interner,
    );
    link_compact_impl(
        all,
        owners,
        root,
        dependency_registry,
        &mut interner,
        CompactLinkInputs {
            flows: Some(&flows),
            uncertainties: Some(&uncertainties),
            faults: Some(&faults),
        },
        None,
    )
}

struct CompactLinkInputs<'maps, 'facts, 'uncertainties> {
    flows: Option<&'maps HashMap<interner::SymbolId, &'facts crate::typed_facts::FlowState>>,
    uncertainties: Option<
        &'maps HashMap<
            interner::SymbolId,
            &'uncertainties [crate::semantic::NamedDefinitionUncertainty],
        >,
    >,
    faults: Option<&'maps HashSet<interner::SymbolId>>,
}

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
    interner: &mut interner::LinkerInterner<'_>,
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
    if let Some(scope) = dependency_registry
        .nearest_manifest_scope_for_path(languages::LanguageFamily("javascript"), path)
    {
        let scope_key = (scope.to_owned(), rule.pack.clone(), rule.id.clone());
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
    interner: &mut interner::LinkerInterner<'_>,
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
    interner: &mut interner::LinkerInterner<'a>,
    component_name_scopes: &mut HashSet<(String, String, String)>,
) {
    interner.intern_owned_symbol_str(&rule.pack);
    interner.intern_owned_symbol_str(&rule.id);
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

fn intern_manifest_rule_symbols<'a>(
    all: &dyn crate::FactsLookup,
    dependency_registry: &'a languages::dependency_registry::DependencyRegistry,
    interner: &mut interner::LinkerInterner<'a>,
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

fn intern_workspace_and_flow_symbols<'a>(
    all: &'a dyn crate::FactsLookup,
    dependency_registry: &'a languages::dependency_registry::DependencyRegistry,
    interner: &mut interner::LinkerInterner<'a>,
    flows: Option<&HashMap<interner::SymbolId, &'a crate::typed_facts::FlowState>>,
    uncertainties: Option<
        &HashMap<interner::SymbolId, &[crate::semantic::NamedDefinitionUncertainty]>,
    >,
) {
    for path in all.keys_facts() {
        interner.intern_path(languages::workspace_path(path).0);
        for family in [
            languages::LanguageFamily("javascript"),
            languages::LanguageFamily("python"),
        ] {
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
                if let crate::semantic::StaticString::Literal { value } = &marker.key {
                    interner.intern_owned_symbol_str(value.as_str());
                }
            }
        }
    }
}

fn build_node_binding_indexes(
    nodes: &[&Node],
    interner: &interner::LinkerInterner<'_>,
    flows: Option<&HashMap<interner::SymbolId, &crate::typed_facts::FlowState>>,
) -> (NodeBindingIndex, NodeBindingIndex) {
    let mut node_bindings: NodeBindingIndex = HashMap::new();
    let mut node_rebindings: NodeBindingIndex = HashMap::new();
    for &n in nodes {
        let node_id = interner.lookup_symbol(&n.id).expect("node id is interned");
        if n.binding_count() > 0 {
            node_bindings.insert(
                node_id,
                n.binding_names()
                    .map(|name| {
                        interner
                            .lookup_symbol(name)
                            .expect("binding name is interned")
                    })
                    .collect(),
            );
        }
        if n.rebinding_count() > 0 {
            node_rebindings.insert(
                node_id,
                n.rebinding_names()
                    .map(|name| {
                        interner
                            .lookup_symbol(name)
                            .expect("rebinding name is interned")
                    })
                    .collect(),
            );
        }
        let Some(profile) = languages::by_id(n.language.as_str()) else {
            continue;
        };
        let linker = profile.linker();
        let collect_rebindings = linker.collects_module_flow_rebindings(n);
        let collect_bindings = linker.collects_flow_bindings(n);
        if !collect_rebindings && !collect_bindings {
            continue;
        }
        let Some(crate::typed_facts::FlowState::Valid { facts, .. }) =
            flows.and_then(|states| states.get(&node_id))
        else {
            continue;
        };
        if collect_rebindings {
            let rebindings = node_rebindings.entry(node_id).or_default();
            rebindings.extend(facts.bindings.iter().map(|binding| {
                interner
                    .lookup_symbol(&binding.name)
                    .expect("flow binding name is interned")
            }));
            rebindings.extend(facts.branch_joins.iter().map(|join| {
                interner
                    .lookup_symbol(&join.name)
                    .expect("branch join name is interned")
            }));
        }
        if collect_bindings {
            node_bindings.entry(node_id).or_default().extend(
                facts
                    .bindings
                    .iter()
                    .filter_map(|binding| interner.lookup_symbol(&binding.name)),
            );
        }
    }
    for names in node_bindings.values_mut() {
        names.sort_unstable();
        names.dedup();
    }
    for names in node_rebindings.values_mut() {
        names.sort_unstable();
        names.dedup();
    }
    (node_bindings, node_rebindings)
}

fn merge_compact_graph_parts(
    all: &dyn crate::FactsLookup,
    owners: Option<&std::collections::BTreeSet<String>>,
    parts: Vec<GraphPart>,
    occurrences: Option<&BTreeMap<String, Vec<u8>>>,
    sort_per_file: bool,
) -> Graph {
    let mut result = Graph {
        edges: Vec::with_capacity(parts.iter().map(|g| g.counts().0).sum()),
        coverage: Vec::with_capacity(parts.iter().map(|g| g.counts().1).sum()),
        path_arc: None,
        path_pool: HashSet::new(),
        node_id_pool: HashSet::new(),
        evidence_pool: HashSet::new(),
    };
    let mut remaining = parts.into_iter();
    loop {
        let mut batch = Vec::new();
        let mut rows = 0;
        for part in remaining.by_ref() {
            let (edges, coverage) = part.counts();
            rows += edges + coverage;
            batch.push(part);
            if rows >= 4096 || occurrences.is_none() {
                break;
            }
        }
        if batch.is_empty() {
            break;
        }
        let graphs: Vec<_> = if occurrences.is_some() {
            batch.into_par_iter().map(GraphPart::into_graph).collect()
        } else {
            batch.into_iter().map(GraphPart::into_graph).collect()
        };
        for graph in graphs {
            result.merge(graph);
        }
    }
    model::compact::release_unpack_scratch(occurrences.is_some());
    framework::manifest_entrypoints::manifest_entrypoint_edges(all, owners, &mut result);
    if !sort_per_file
        || !result
            .edges
            .windows(2)
            .all(|rows| compare_edges(&rows[0], &rows[1]).is_le())
        || !result
            .coverage
            .windows(2)
            .all(|rows| compare_coverage(&rows[0], &rows[1]).is_le())
    {
        result.sort();
    }
    result.clear_pools();
    result
}

fn link_compact_impl<'a, 'maps, 'uncertainties>(
    all: &'a (dyn crate::FactsLookup + Sync),
    owners: Option<&std::collections::BTreeSet<String>>,
    root: Option<&Path>,
    dependency_registry: &'a languages::dependency_registry::DependencyRegistry,
    interner: &mut interner::LinkerInterner<'a>,
    input: CompactLinkInputs<'maps, 'a, 'uncertainties>,
    occurrences: Option<&BTreeMap<String, Vec<u8>>>,
) -> Graph {
    let CompactLinkInputs {
        flows,
        uncertainties,
        faults,
    } = input;
    intern_manifest_rule_symbols(all, dependency_registry, interner);
    intern_workspace_and_flow_symbols(all, dependency_registry, interner, flows, uncertainties);
    let profiling = std::env::var_os("ACDD_PROFILE_LINKER").is_some();
    let mut checkpoint = std::time::Instant::now();
    let mut mark = |phase: &str| {
        if profiling {
            eprintln!(
                "acdd linker {phase}: {:.3}ms",
                checkpoint.elapsed().as_secs_f64() * 1000.
            );
            checkpoint = std::time::Instant::now();
        }
    };
    let (parts, sort_per_file) = {
        let nodes: Vec<&Node> = all.values_facts().flat_map(|f| f.nodes.iter()).collect();
        let sort_per_file = nodes.len() >= 8192 && all.len() >= 32;
        let wanted_suffixes: HashSet<String> = all
            .iter_facts()
            .filter(|(path, _)| owners.is_none_or(|o| o.contains(*path)))
            .flat_map(|(_, facts)| {
                facts
                    .docs
                    .iter()
                    .flat_map(|doc| doc.referenced_symbols.iter().map(String::as_str))
                    .chain(facts.nodes.iter().flat_map(|node| {
                        node.detail_get(crate::models::details::NodeDetailKey::SYMBOL_CLAIMS)
                            .and_then(|v| v.as_array())
                            .into_iter()
                            .flatten()
                            .filter_map(|claim| claim["name"].as_str())
                    }))
            })
            .map(|name| name.replace("::", "."))
            .collect();
        let build_names = || {
            let mut by_name: HashMap<&str, Vec<&Node>> = HashMap::with_capacity(nodes.len());
            let mut by_qual: HashMap<&str, Vec<&Node>> = HashMap::with_capacity(nodes.len());
            for &n in &nodes {
                by_name.entry(&n.name).or_default().push(n);
                by_qual.entry(&n.qualname).or_default().push(n);
            }
            (by_name, by_qual)
        };
        let build_lookup =
            || build_node_lookup_indexes(&nodes, all.len(), interner, &wanted_suffixes);
        let build_bindings = || build_node_binding_indexes(&nodes, interner, flows);
        let ((by_name, by_qual), ((by_id, by_module, by_suffix), (node_bindings, node_rebindings))) =
            if nodes.len() >= PARALLEL_LINKER_PREP_MIN_NODES {
                rayon::join(build_names, || rayon::join(build_lookup, build_bindings))
            } else {
                (build_names(), (build_lookup(), build_bindings()))
            };
        let children_by_parent = build_children_by_parent(all, interner, &by_id);
        let namespace_indexes =
            indexing::NamespaceIndexes::build(all, &nodes, root, dependency_registry);
        #[cfg(feature = "lang-rust")]
        let rust_forwarding = rust::forwarding::RustForwarding::build(
            all,
            &namespace_indexes.modules_by_namespace,
            &namespace_indexes.normalized_imports,
            interner,
        );
        let mut package_exports = indexing::package_exports(
            &namespace_indexes.profiles,
            &namespace_indexes.modules_by_namespace,
            &by_module,
            &node_rebindings,
            all,
            interner,
        );
        #[cfg(feature = "lang-rust")]
        package_exports.insert(
            tags::LanguageId::Rust.as_str(),
            rust_forwarding.package_exports().clone(),
        );
        mark("namespace indexes and exports");
        let index = LinkerIndex {
            by_qual: &by_qual,
            by_id: &by_id,
            by_module: &by_module,
            node_bindings: &node_bindings,
            node_rebindings: &node_rebindings,
            profiles: &namespace_indexes.profiles,
            normalized_imports: &namespace_indexes.normalized_imports,
            modules_by_namespace: &namespace_indexes.modules_by_namespace,
            package_exports: &package_exports,
        };
        let inheritance_indexes = indexing::InheritanceIndexes::build(
            all,
            &*interner,
            #[cfg(feature = "lang-rust")]
            flows,
            index,
            dependency_registry,
            #[cfg(feature = "lang-rust")]
            &rust_forwarding,
        );
        let python_receivers = inheritance_indexes.python_receivers;
        #[cfg(feature = "lang-rust")]
        let rust_members = inheritance_indexes.rust_members;
        mark("inheritance indexes");
        let commonjs_bindings = javascript::commonjs_bindings::ResolvedCommonJsBindings::build(all);
        let mut import_states: HashMap<
            &'static str,
            &'_ (dyn languages::profile::LanguageImportState + '_),
        > = HashMap::from([
            (
                "javascript",
                &commonjs_bindings as &dyn languages::profile::LanguageImportState,
            ),
            (
                "typescript",
                &commonjs_bindings as &dyn languages::profile::LanguageImportState,
            ),
            (
                "vue",
                &commonjs_bindings as &dyn languages::profile::LanguageImportState,
            ),
        ]);
        #[cfg(feature = "lang-rust")]
        import_states.insert("rust", &rust_forwarding);
        let semantic_context = semantic_context::Context::build(
            all,
            interner,
            index,
            import_states,
            dependency_registry,
        )
        .with_member_state(&python_receivers)
        .with_flows(flows, uncertainties, faults, all, dependency_registry);
        #[cfg(feature = "lang-rust")]
        let semantic_context = semantic_context.with_member_state(&rust_members);
        #[cfg(feature = "lang-typescript")]
        let typescript_members =
            typescript::members::TypeScriptMembers::build(all, &semantic_context);
        #[cfg(feature = "lang-typescript")]
        let semantic_context = semantic_context.with_member_state(&typescript_members);
        mark("semantic admission and members");
        // Preserve inventory order for path/suffix selection after value flow takes
        // the full inventory and sorts it by lexical ownership.
        let module_nodes: Vec<&Node> = nodes
            .iter()
            .copied()
            .filter(|node| node.kind == crate::models::tags::NodeKind::Module)
            .collect();
        let value_flow = value_flow::ValueFlowIndex::build_parallel(
            all,
            nodes.clone(),
            &*interner,
            &by_id,
            &semantic_context,
        );
        acdd_core::platform::sys::trim_allocator();
        mark("value flow");
        let prepared_semantic_facts = facts::semantic::PreparedSemanticFacts::build(all, interner);
        let mut parts = resolution::resolve(resolution::ResolutionInput {
            all,
            interner,
            owners,
            dependency_registry,
            flows,
            sort_per_file,
            occurrences,
            by_name: &by_name,
            index,
            by_suffix: &by_suffix,
            children_by_parent: &children_by_parent,
            semantic_context: &semantic_context,
            prepared_semantic_facts: &prepared_semantic_facts,
            module_nodes: &module_nodes,
            value_flow: &value_flow,
        });
        drop(value_flow);
        model::compact::release_pack_scratch(occurrences.is_some());
        acdd_core::platform::sys::trim_allocator();
        mark("reference linking");
        parts.extend(
            framework::framework_relations::compose(
                all,
                owners,
                flows,
                dependency_registry,
                &semantic_context,
                occurrences,
                facts::semantic::CompositionInput {
                    nodes: &nodes,
                    by_id: &by_id,
                    semantic: &prepared_semantic_facts,
                },
            )
            .into_iter()
            .map(GraphPart::Resident),
        );
        mark("framework relation composition");
        (parts, sort_per_file)
    };
    acdd_core::platform::sys::trim_allocator();
    let result = merge_compact_graph_parts(all, owners, parts, occurrences, sort_per_file);
    mark("graph merge and sort");
    result
}

type NodeLookupIndexes<'a> = (
    HashMap<interner::SymbolId, &'a Node>,
    HashMap<&'a str, Vec<&'a Node>>,
    HashMap<&'a str, Vec<&'a Node>>,
);

fn build_node_lookup_indexes<'a>(
    nodes: &[&'a Node],
    file_count: usize,
    interner: &interner::LinkerInterner<'a>,
    wanted_suffixes: &HashSet<String>,
) -> NodeLookupIndexes<'a> {
    let mut by_suffix: HashMap<&'a str, Vec<&'a Node>> = HashMap::new();
    let mut by_id: HashMap<interner::SymbolId, &'a Node> = HashMap::with_capacity(nodes.len());
    let mut by_module: HashMap<&'a str, Vec<&'a Node>> = HashMap::with_capacity(file_count);
    for &n in nodes {
        let node_id = interner.lookup_symbol(&n.id).expect("node id is interned");
        by_id.insert(node_id, n);
        by_module.entry(&n.path).or_default().push(n);
        if wanted_suffixes.is_empty()
            || matches!(n.kind.as_str(), "document" | "invariant" | "component")
        {
            continue;
        }
        for (i, _) in n.qualname.match_indices('.') {
            let suffix = &n.qualname[i + 1..];
            if wanted_suffixes.contains(suffix) {
                by_suffix.entry(suffix).or_default().push(n);
            }
        }
    }
    (by_id, by_module, by_suffix)
}

fn build_children_by_parent<'a>(
    all: &'a dyn crate::FactsLookup,
    interner: &interner::LinkerInterner<'a>,
    by_id: &HashMap<interner::SymbolId, &'a Node>,
) -> HashMap<interner::SymbolId, Vec<&'a Node>> {
    let mut children_by_parent: HashMap<interner::SymbolId, Vec<&'a Node>> = HashMap::new();
    for file in all.values_facts() {
        for e in &file.edges {
            if e.kind != "contains" {
                continue;
            }
            let (Some(source), Some(target)) = (
                interner.lookup_symbol(&e.src),
                interner.lookup_symbol(&e.dst),
            ) else {
                continue;
            };
            if let Some(&child) = by_id.get(&target) {
                children_by_parent.entry(source).or_default().push(child);
            }
        }
    }
    children_by_parent
}

#[cfg(test)]
mod route_extraction_contract {
    #[test]
    fn route_normalization_preserves_dynamic_segment_rules() {
        assert_eq!(
            super::framework::routes::normalize_route_segments("/Users/<id>/posts/:slug/{page}"),
            vec!["users", "{param}", "posts", "{param}", "{param}"]
        );
    }
}
