const PARALLEL_LINKER_PREP_MIN_NODES: usize = 2048;

use crate::languages::types::dotted_any;
use crate::linker::profile::ProfileLinker;

use crate::languages::{self};
use crate::models::{
    compact_graph::{CompactGraph as Graph, LinkerTimings},
    Graph as PublicGraph,
};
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
pub(crate) mod profile;
pub(crate) mod python;
pub(crate) mod resolution;
#[cfg(feature = "lang-rust")]
pub(crate) mod rust;
pub(crate) mod semantic_context;
pub(crate) mod typescript;
/// Intra-procedural receiver and call value-flow inference engine.
pub mod value_flow;
pub(crate) mod vue;
pub(crate) use facts::admission::{configured_callable_provider_paths, configured_result_names};

pub(crate) fn needs_reference_identity(path: &str, facts: &Facts) -> bool {
    ensure_profile_linker_dispatch();
    facts::admission::needs_reference_identity_inner(path, facts)
}

pub(crate) fn reference_identity_changed(path: &str, old: &Facts, new: &Facts) -> bool {
    ensure_profile_linker_dispatch();
    facts::admission::reference_identity_changed_inner(path, old, new)
}

pub(crate) fn required_full_typed_facts(
    facts: &std::collections::BTreeMap<String, crate::semantic::typed_facts::TypedFacts>,
    affected: &std::collections::BTreeSet<String>,
    catalog: &[(&str, &str)],
    dependencies: &languages::dependency_registry::DependencyRegistry,
    named_candidates: &std::collections::BTreeSet<String>,
    route_catalog: &[Node],
) -> std::collections::BTreeSet<String> {
    ensure_profile_linker_dispatch();
    facts::admission::required_full_typed_facts_inner(
        facts,
        affected,
        catalog,
        dependencies,
        named_candidates,
        route_catalog,
    )
}
pub(crate) use model::types::qualified;
pub(crate) use model::types::LinkerIndex;
pub use model::types::NodeBindingIndex;

type InternedFlows<'a> =
    HashMap<crate::models::interner::SymbolId, &'a crate::semantic::typed_facts::FlowState>;
type InternedUncertainties<'a> = HashMap<
    crate::models::interner::SymbolId,
    &'a [crate::semantic::types::framework_facts::NamedDefinitionUncertainty],
>;

fn intern_flow_inputs<'a>(
    files: impl Iterator<Item = (&'a Facts, &'a crate::semantic::typed_facts::FlowStore)>,
    interner: &crate::models::interner::LinkerInterner<'_>,
) -> (
    InternedFlows<'a>,
    InternedUncertainties<'a>,
    HashSet<crate::models::interner::SymbolId>,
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

static PROFILE_LINKERS: &[&dyn profile::LanguageLinker] = &[
    #[cfg(feature = "lang-html")]
    &html::profile_linker::HTML_LINKER,
    #[cfg(feature = "lang-python")]
    &python::profile_linker::PYTHON_LINKER,
    #[cfg(feature = "lang-rust")]
    &rust::linker_impl::RUST_LINKER,
    #[cfg(feature = "lang-typescript")]
    &typescript::profile_linker::TYPESCRIPT_LINKER,
];

fn profile_linker_for_id(id: &str) -> &'static dyn profile::LanguageLinker {
    PROFILE_LINKERS
        .iter()
        .copied()
        .find(|linker| linker.matches_profile(id))
        .unwrap_or(&profile::GENERIC_LINKER)
}

/// Register the static profile-to-linker dispatch table idempotently before any `.linker()` call.
pub(crate) fn ensure_profile_linker_dispatch() {
    profile::register_profile_linker_dispatch(profile_linker_for_id);
}

/// Links compact catalog symbols under the host-derived memory budget (test seam).
#[cfg(any(test, feature = "test-support"))]
pub fn link_compact_catalog_with_registry(
    catalog: &crate::semantic::typed_facts::SymbolCatalog,
    root: Option<&Path>,
    dependencies: &languages::dependency_registry::DependencyRegistry,
) -> Graph {
    let memory_budget = acdd_core::platform::sys::memory_budget_bytes();
    link_compact_catalog_within_budget(catalog, root, dependencies, memory_budget)
}

/// Links compact catalog symbols under a configured budget, returning sub-stage timings (test seam).
#[cfg(any(test, feature = "test-support"))]
pub fn link_compact_catalog_with_timings(
    catalog: &crate::semantic::typed_facts::SymbolCatalog,
    root: Option<&Path>,
    dependencies: &languages::dependency_registry::DependencyRegistry,
    memory_budget: u64,
) -> (Graph, LinkerTimings) {
    link_compact_catalog_within_budget_with_timings(catalog, root, dependencies, memory_budget)
}

/// Links compact catalog symbols under a configured transient memory budget, returning sub-stage timings.
pub(crate) fn link_compact_catalog_within_budget_with_timings(
    catalog: &crate::semantic::typed_facts::SymbolCatalog,
    root: Option<&Path>,
    dependencies: &languages::dependency_registry::DependencyRegistry,
    memory_budget: u64,
) -> (Graph, LinkerTimings) {
    let started = std::time::Instant::now();
    let mut interner = crate::models::interner::LinkerInterner::from_catalog(&catalog.files);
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
            started,
            flows: Some(&flows),
            uncertainties: Some(&uncertainties),
            faults: Some(&faults),
            memory_budget: Some(memory_budget),
        },
        Some(&catalog.occurrences),
    )
}

/// Links compact catalog symbols under a configured transient memory budget.
pub(crate) fn link_compact_catalog_within_budget(
    catalog: &crate::semantic::typed_facts::SymbolCatalog,
    root: Option<&Path>,
    dependencies: &languages::dependency_registry::DependencyRegistry,
    memory_budget: u64,
) -> Graph {
    link_compact_catalog_within_budget_with_timings(catalog, root, dependencies, memory_budget).0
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
    let started = std::time::Instant::now();
    let mut interner = crate::models::interner::LinkerInterner::from_catalog(all);
    let (flows, stored_uncertainties, mut faults) = intern_flow_inputs(
        all.values().map(|file| (file, &file.semantic.flows)),
        &interner,
    );
    let mut retained = HashMap::new();
    for node in all.values().flat_map(|file| &file.nodes) {
        match crate::semantic::typed_facts::FlowStore::read_named_uncertainties(node) {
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
            started,
            flows: (!flows.is_empty()).then_some(&flows),
            uncertainties: Some(&uncertainties),
            faults: Some(&faults),
            memory_budget: None,
        },
        None,
    )
    .0
}

/// Links compact graph using typed facts and dependency registry.
pub fn link_compact_with_typed_registry(
    all: &BTreeMap<String, crate::semantic::typed_facts::TypedFacts>,
    owners: Option<&std::collections::BTreeSet<String>>,
    root: Option<&Path>,
    dependency_registry: &languages::dependency_registry::DependencyRegistry,
) -> Graph {
    let started = std::time::Instant::now();
    let mut interner = crate::models::interner::LinkerInterner::from_catalog(all);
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
            started,
            flows: Some(&flows),
            uncertainties: Some(&uncertainties),
            faults: Some(&faults),
            memory_budget: None,
        },
        None,
    )
    .0
}

struct CompactLinkInputs<'maps, 'facts, 'uncertainties> {
    flows: Option<
        &'maps HashMap<
            crate::models::interner::SymbolId,
            &'facts crate::semantic::typed_facts::FlowState,
        >,
    >,
    uncertainties: Option<
        &'maps HashMap<
            crate::models::interner::SymbolId,
            &'uncertainties [crate::semantic::types::framework_facts::NamedDefinitionUncertainty],
        >,
    >,
    faults: Option<&'maps HashSet<crate::models::interner::SymbolId>>,
    started: std::time::Instant,
    /// Configured transient budget; host-derived when the caller has none.
    memory_budget: Option<u64>,
}

fn build_node_binding_indexes(
    nodes: &[&Node],
    interner: &crate::models::interner::LinkerInterner<'_>,
    flows: Option<
        &HashMap<crate::models::interner::SymbolId, &crate::semantic::typed_facts::FlowState>,
    >,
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
        let Some(crate::semantic::typed_facts::FlowState::Valid { facts, .. }) =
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
    // Parts never packed already share their strings per file; only unpacked ones re-intern.
    let unpack = |part: GraphPart| (matches!(part, GraphPart::Resident(_)), part.into_graph());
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
            batch.into_par_iter().map(unpack).collect()
        } else {
            batch.into_iter().map(unpack).collect()
        };
        for (resident, graph) in graphs {
            if resident {
                result.append(graph);
            } else {
                result.merge(graph);
            }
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
    interner: &mut crate::models::interner::LinkerInterner<'a>,
    input: CompactLinkInputs<'maps, 'a, 'uncertainties>,
    occurrences: Option<&BTreeMap<String, Vec<u8>>>,
) -> (Graph, LinkerTimings) {
    ensure_profile_linker_dispatch();
    let CompactLinkInputs {
        flows,
        uncertainties,
        faults,
        started,
        memory_budget,
    } = input;
    let memory_budget = memory_budget.unwrap_or_else(acdd_core::platform::sys::memory_budget_bytes);
    model::symbol_interning::intern_manifest_rule_symbols(all, dependency_registry, interner);
    model::symbol_interning::intern_workspace_and_flow_symbols(
        all,
        dependency_registry,
        interner,
        flows,
        uncertainties,
    );
    let profiling = std::env::var_os("ACDD_PROFILE_LINKER").is_some();
    let mut checkpoint = started;
    let mut mark = |phase: &str| -> f64 {
        let now = std::time::Instant::now();
        let elapsed_ms = now.saturating_duration_since(checkpoint).as_secs_f64() * 1000.0;
        if profiling {
            eprintln!("acdd linker {phase}: {elapsed_ms:.3}ms");
        }
        checkpoint = now;
        elapsed_ms
    };
    let mut timings = LinkerTimings {
        interner_ms: mark("interner"),
        ..LinkerTimings::default()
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
            .map(|name| dotted_any(name).into_owned())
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
            dependency_registry,
            interner,
        );
        #[cfg(feature = "lang-rust")]
        package_exports.insert(
            tags::LanguageId::Rust.as_str(),
            rust_forwarding.package_exports().clone(),
        );
        timings.namespace_ms = mark("namespace indexes and exports");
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
        let python_members = inheritance_indexes.python_members;
        #[cfg(feature = "lang-rust")]
        let rust_members = inheritance_indexes.rust_members;
        timings.inheritance_ms = mark("inheritance indexes");
        let commonjs_bindings = javascript::commonjs_bindings::ResolvedCommonJsBindings::build(all);
        let mut import_states: HashMap<
            &'static str,
            &'_ (dyn crate::linker::profile::import_context::LanguageImportState + '_),
        > = HashMap::new();
        for profile in languages::profiles() {
            match languages::profile::profile_owners(profile.id()).import_state {
                Some(languages::profile::ImportStateSlot::CommonJs) => {
                    import_states.insert(
                        profile.id(),
                        &commonjs_bindings
                            as &dyn crate::linker::profile::import_context::LanguageImportState,
                    );
                }
                #[cfg(feature = "lang-rust")]
                Some(languages::profile::ImportStateSlot::RustForwarding) => {
                    import_states.insert(profile.id(), &rust_forwarding);
                }
                None => {}
            }
        }
        let semantic_context = semantic_context::Context::build(
            all,
            interner,
            index,
            import_states,
            dependency_registry,
        )
        .with_member_state(&python_members)
        .with_flows(flows, uncertainties, faults, all, dependency_registry);
        #[cfg(feature = "lang-rust")]
        let semantic_context = semantic_context.with_member_state(&rust_members);
        #[cfg(feature = "lang-typescript")]
        let typescript_members =
            typescript::members::TypeScriptMembers::build(all, &semantic_context);
        #[cfg(feature = "lang-typescript")]
        let semantic_context = semantic_context.with_member_state(&typescript_members);
        let semantic_context = semantic_context.with_symbol_memo();
        timings.semantic_context_ms = mark("semantic admission and members");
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
        acdd_core::platform::sys::trim_allocator_over_budget(memory_budget);
        timings.value_flow_ms = mark("value flow");
        let prepared_semantic_facts = facts::semantic::PreparedSemanticFacts::build(all, interner);
        let mut parts = resolution::resolve(
            resolution::ResolutionInput {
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
            },
            memory_budget,
        );
        drop(value_flow);
        model::compact::release_pack_scratch(occurrences.is_some());
        acdd_core::platform::sys::trim_allocator_over_budget(memory_budget);
        timings.resolve_ms = mark("reference linking");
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
        timings.framework_ms = mark("framework relation composition");
        (parts, sort_per_file)
    };
    acdd_core::platform::sys::trim_allocator_over_budget(memory_budget);
    let result = merge_compact_graph_parts(all, owners, parts, occurrences, sort_per_file);
    timings.merge_ms = mark("graph merge and sort");
    (result, timings)
}

type NodeLookupIndexes<'a> = (
    HashMap<crate::models::interner::SymbolId, &'a Node>,
    HashMap<&'a str, Vec<&'a Node>>,
    HashMap<&'a str, Vec<&'a Node>>,
);

fn build_node_lookup_indexes<'a>(
    nodes: &[&'a Node],
    file_count: usize,
    interner: &crate::models::interner::LinkerInterner<'a>,
    wanted_suffixes: &HashSet<String>,
) -> NodeLookupIndexes<'a> {
    let mut by_suffix: HashMap<&'a str, Vec<&'a Node>> = HashMap::new();
    let mut by_id: HashMap<crate::models::interner::SymbolId, &'a Node> =
        HashMap::with_capacity(nodes.len());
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
    interner: &crate::models::interner::LinkerInterner<'a>,
    by_id: &HashMap<crate::models::interner::SymbolId, &'a Node>,
) -> HashMap<crate::models::interner::SymbolId, Vec<&'a Node>> {
    let mut children_by_parent: HashMap<crate::models::interner::SymbolId, Vec<&'a Node>> =
        HashMap::new();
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
