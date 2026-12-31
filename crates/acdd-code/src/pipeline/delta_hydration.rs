use super::component_graph::assign_components;
use super::delta_frontiers::{
    load_frontier_local_facts, polymorphic::polymorphic_candidate_files, DeltaAdmission,
    DeltaFrontiers,
};
use super::invalidation::named_projection_candidates;
use crate::ast;
use crate::languages::types::dotted_any;
use crate::linker;
use crate::models::{compact_graph::CompactGraph, FileEntry, Node};
use crate::semantic::typed_facts::{decode_facts, TypedFacts};
use crate::store::writer::pipeline_session::PipelineDbSession;
use anyhow::Result;
use rayon::prelude::*;
use std::{
    collections::{BTreeMap, BTreeSet},
    time::Instant,
};

pub(super) struct DeltaHydrationAndLink {
    pub(super) facts: BTreeMap<String, TypedFacts>,
    pub(super) graph: CompactGraph,
    pub(super) affected: BTreeSet<String>,
    pub(super) replace_files: BTreeSet<String>,
    pub(super) loaded_fact_files: usize,
    pub(super) extract_ms: f64,
    pub(super) hydrate_ms: f64,
    pub(super) link_ms: f64,
}

pub(super) fn hydrate_and_link_delta(
    admission: &DeltaAdmission,
    frontiers: DeltaFrontiers<'_>,
) -> Result<DeltaHydrationAndLink> {
    let DeltaFrontiers {
        frontier_tables,
        mut facts,
        changed_resolution,
        mut affected,
        mut named_candidates,
        mut replace_files,
        component_owners,
        load_owners,
        macro_workspaces,
        mut loaded_fact_files,
        extract_ms,
    } = frontiers;

    let root = &admission.root;
    let dependencies = &admission.dependencies;
    let scan = &admission.scan;
    let inventory: BTreeMap<&str, &FileEntry> = admission
        .inventory
        .iter()
        .map(|(k, v)| (k.as_str(), v))
        .collect();
    let modified = &admission.modified;
    let admitted = &admission.admitted;
    let hydrating = Instant::now();

    if !load_owners.is_empty() {
        for (path, f) in
            load_frontier_local_facts(admitted, load_owners.iter().map(String::as_str))?
        {
            facts.insert(path, f);
            loaded_fact_files += 1;
        }
    }
    {
        let catalog: Vec<_> = scan
            .entries
            .iter()
            .map(|entry| (entry.path.as_str(), entry.language.as_str()))
            .collect();
        // Borrow compact route metadata for endpoint provider selection. Full
        // provider facts still enter through the canonical convergence below.
        let route_catalog: Vec<Node> = admitted
            .load_route_catalog()?
            .into_iter()
            .filter(|node| {
                !modified.contains(&node.path) && inventory.contains_key(node.path.as_str())
            })
            .collect();
        let mut attempted = BTreeSet::new();
        let mut named_frontier: BTreeSet<String> = facts.keys().cloned().collect();
        let hydrate = |paths: Vec<String>,
                       facts: &mut BTreeMap<String, TypedFacts>,
                       frontier: &mut BTreeSet<String>,
                       loaded: &mut usize|
         -> Result<()> {
            if paths.is_empty() {
                return Ok(());
            }
            admitted
                .populate_temp_frontier("delta_frontier_text", paths.iter().map(String::as_str))?;
            let decoded: Vec<(String, TypedFacts)> = admitted
                .load_frontier_local_facts_blobs()?
                .into_par_iter()
                .map(|(path, raw)| Ok((path, decode_facts(&raw)?)))
                .collect::<Result<_>>()?;
            for (path, typed) in decoded {
                facts.insert(path.clone(), typed);
                frontier.insert(path);
                *loaded += 1;
            }
            Ok(())
        };
        let keep_missing = |iter: BTreeSet<String>,
                            facts: &BTreeMap<String, TypedFacts>,
                            attempted: &mut BTreeSet<String>| {
            iter.into_iter()
                .filter(|p| {
                    !facts.contains_key(p)
                        && inventory.contains_key(p.as_str())
                        && !modified.contains(p)
                        && attempted.insert(p.clone())
                })
                .collect::<Vec<_>>()
        };
        loop {
            named_candidates.extend(named_projection_candidates(
                admitted,
                &facts,
                &named_frontier,
                &inventory,
                dependencies,
                &changed_resolution,
                None,
            )?);
            named_frontier.clear();
            let req = linker::required_full_typed_facts(
                &facts,
                &affected,
                &catalog,
                dependencies,
                &named_candidates,
                &route_catalog,
            );
            hydrate(
                keep_missing(req, &facts, &mut attempted),
                &mut facts,
                &mut named_frontier,
                &mut loaded_fact_files,
            )?;
            if named_frontier.is_empty() {
                break;
            }
        }
        let caller_reachable: BTreeSet<String> = facts.keys().cloned().collect();
        let poly = polymorphic_candidate_files(admitted, &facts, &caller_reachable, &affected)?;
        hydrate(
            keep_missing(poly, &facts, &mut attempted),
            &mut facts,
            &mut named_frontier,
            &mut loaded_fact_files,
        )?;
        while !named_frontier.is_empty() {
            named_frontier.clear();
            let req = linker::required_full_typed_facts(
                &facts,
                &affected,
                &catalog,
                dependencies,
                &named_candidates,
                &route_catalog,
            );
            hydrate(
                keep_missing(req, &facts, &mut attempted),
                &mut facts,
                &mut named_frontier,
                &mut loaded_fact_files,
            )?;
        }
    }
    let composed_routes = ast::route_includes::compose_route_includes(&mut facts);
    affected.extend(composed_routes.iter().cloned());
    replace_files.extend(composed_routes);
    #[cfg(feature = "lang-rust")]
    {
        let projected = crate::languages::programming::rust::macros::project_cross_module_macros(
            &mut facts,
            &|path| macro_workspaces.contains(crate::languages::workspace_path(path).0),
        );
        let workspaces: BTreeSet<&str> = projected
            .iter()
            .map(|path| crate::languages::workspace_path(path).0)
            .collect();
        // Callers elsewhere in the workspace may now resolve against changed projected items.
        affected.extend(
            facts
                .iter()
                .filter(|(path, typed)| {
                    workspaces.contains(crate::languages::workspace_path(path).0)
                        && typed
                            .facts
                            .nodes
                            .iter()
                            .any(|node| node.language == crate::models::tags::LanguageId::Rust)
                })
                .map(|(path, _)| path.clone()),
        );
        affected.extend(projected.iter().cloned());
        replace_files.extend(projected);
    }
    assign_components(&mut facts, &component_owners);
    let mut tokens = BTreeSet::new();
    let mut doc_symbols = BTreeSet::new();
    for f in facts.values() {
        tokens.extend(
            f.collect_reference_keys(true)
                .into_iter()
                .map(str::to_owned),
        );
        doc_symbols.extend(
            f.docs
                .iter()
                .flat_map(|doc| doc.referenced_symbols.iter())
                .map(|symbol| dotted_any(symbol).into_owned())
                .filter(|symbol| !symbol.is_empty()),
        );
    }
    let suffix_ids = doc_symbol_suffix_ids(admitted, &doc_symbols)?;
    {
        let complete: BTreeSet<_> = facts.keys().cloned().collect();
        for (node, _is_shared_owner) in
            admitted.load_hydration_candidate_nodes(&tokens, &suffix_ids)?
        {
            if complete.contains(&node.path) || modified.contains(&node.path) {
                continue;
            }
            facts.entry(node.path.clone()).or_default().push_node(node);
        }
    }
    drop(frontier_tables);
    let hydrate_ms = hydrating.elapsed().as_secs_f64() * 1000.;
    let linking = Instant::now();
    let graph =
        linker::link_compact_with_typed_registry(&facts, Some(&affected), Some(root), dependencies);
    let link_ms = linking.elapsed().as_secs_f64() * 1000.;

    Ok(DeltaHydrationAndLink {
        facts,
        graph,
        affected,
        replace_files,
        loaded_fact_files,
        extract_ms,
        hydrate_ms,
        link_ms,
    })
}

fn has_dotted_suffix_in<S: std::borrow::Borrow<str> + Ord>(
    qualname: &str,
    symbols: &BTreeSet<S>,
) -> bool {
    qualname
        .match_indices('.')
        .any(|(at, _)| symbols.contains(&qualname[at + 1..]))
}

/// Node ids whose qualified name ends in a documentation-referenced dotted symbol.
fn doc_symbol_suffix_ids(
    admitted: &PipelineDbSession,
    doc_symbols: &BTreeSet<String>,
) -> Result<BTreeSet<String>> {
    if doc_symbols.is_empty() {
        return Ok(BTreeSet::new());
    }
    let mut terms = BTreeSet::new();
    let mut fallback_symbols = BTreeSet::new();
    for symbol in doc_symbols {
        let token = symbol
            .is_ascii()
            .then(|| symbol.rsplit(|c: char| !c.is_ascii_alphanumeric()).next())
            .flatten()
            .filter(|token| !token.is_empty() && token.len() <= 128);
        if let Some(token) = token {
            terms.insert(token.to_owned());
        } else {
            fallback_symbols.insert(symbol.as_str());
        }
    }
    let terms: Vec<_> = terms.into_iter().collect();
    let mut matches = admitted
        .load_node_search_matches(&terms)?
        .into_iter()
        .filter(|(_, qualname)| has_dotted_suffix_in(qualname, doc_symbols))
        .collect::<Vec<_>>();
    if !fallback_symbols.is_empty() {
        matches.extend(
            admitted
                .load_dotted_qualnames()?
                .into_iter()
                .filter(|(_, qualname)| has_dotted_suffix_in(qualname, &fallback_symbols)),
        );
    }
    Ok(matches.into_iter().map(|(id, _)| id).collect())
}
