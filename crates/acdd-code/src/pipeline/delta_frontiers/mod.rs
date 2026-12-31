use super::hydration::extract_typed_file;
use super::invalidation::{
    changed_rust_impl_methods, delta_components, module_exposes_provider_contract,
    persisted_possible_call_owners, resolution_identity_changed_facts, route_include_closure,
    unchanged_trait_dispatch_owners,
};
use super::shared::{file_role_classifier, mark_generated};
use crate::languages::{
    self, dependency_registry::DependencyRegistry, module_name,
    profile::language_profile::ProfileFlags,
};
use crate::linker;
use crate::models::{details::carries_macro_projection_state, stable_hash64, FileEntry};
use crate::semantic::typed_facts::{decode_facts, TypedFacts};
use crate::store::writer::pipeline_session::{PipelineDbSession, TempFrontierTables};
use acdd_core::config;
use anyhow::Result;
use rayon::prelude::*;
use std::{
    collections::{BTreeMap, BTreeSet},
    time::Instant,
};
mod admission;
#[cfg(feature = "lang-html")]
mod page_globals;
pub(super) mod polymorphic;
mod template;
pub(super) use admission::{load_frontier_local_facts, DeltaAdmission};
use polymorphic::polymorphic_caller_owners;
use template::{
    expand_template_and_named_frontiers, has_profile_flag, is_scoped_html_pair,
    is_template_language, renders_templates, template_family,
};

pub(super) struct DeltaFrontiers<'a> {
    pub(super) frontier_tables: TempFrontierTables<'a>,
    pub(super) facts: BTreeMap<String, TypedFacts>,
    pub(super) changed_resolution: BTreeSet<String>,
    pub(super) affected: BTreeSet<String>,
    pub(super) named_candidates: BTreeSet<String>,
    pub(super) replace_files: BTreeSet<String>,
    pub(super) component_owners: BTreeMap<String, String>,
    pub(super) load_owners: BTreeSet<String>,
    /// Workspaces whose Rust files are all hydrated for cross-module macro projection.
    pub(super) macro_workspaces: BTreeSet<String>,
    pub(super) loaded_fact_files: usize,
    pub(super) extract_ms: f64,
}

pub(super) fn compute_delta_frontiers<'a>(
    admission: &'a DeltaAdmission,
) -> Result<DeltaFrontiers<'a>> {
    let inventory: BTreeMap<&str, &FileEntry> = admission
        .inventory
        .iter()
        .map(|(k, v)| (k.as_str(), v))
        .collect();
    let previous: BTreeMap<&str, &FileEntry> = admission
        .previous
        .iter()
        .map(|f| (f.path.as_str(), f))
        .collect();
    let frontier_tables = admission.admitted.ensure_temp_frontier_tables()?;
    admission.admitted.populate_temp_frontier(
        "delta_modified_paths",
        admission.modified.iter().map(String::as_str),
    )?;

    let extracting = Instant::now();
    let extracted =
        extract_modified_and_detect_resolution_changes(admission, &inventory, &previous)?;
    let mut facts = extracted.facts;
    let changed_resolution = extracted.changed_resolution;
    let old_modified_facts = extracted.old_modified_facts;
    let names = collect_changed_resolution_names(
        admission,
        &facts,
        &old_modified_facts,
        &changed_resolution,
        &inventory,
        &previous,
    )?;
    let extract_ms = extracting.elapsed().as_secs_f64() * 1000.;

    let mut affected = seed_initial_affected_owners(
        admission,
        &facts,
        &old_modified_facts,
        &changed_resolution,
        &names,
        &inventory,
        &previous,
    )?;
    let macro_workspaces =
        macro_projection_workspaces(admission, &facts, &old_modified_facts, &inventory)?;

    let loaded_fact_files = expand_import_frontier(
        &admission.admitted,
        &changed_resolution,
        &inventory,
        &previous,
        &mut facts,
        &mut affected,
    )?;
    #[cfg(feature = "lang-html")]
    page_globals::expand_page_global_groups(
        admission,
        &inventory,
        &previous,
        &mut facts,
        &old_modified_facts,
        &mut affected,
    )?;
    drop(old_modified_facts);

    let route_include_paths =
        route_include_closure(&admission.admitted, &facts, &admission.modified, &inventory)?;
    let mut replace_files = admission.modified.clone();
    replace_files.extend(route_include_paths.iter().cloned());
    affected.extend(route_include_paths);
    let component_owners = delta_components(
        &admission.admitted,
        &admission.modified,
        &facts,
        &mut replace_files,
    )?;
    affected.extend(replace_files.iter().cloned());

    let mut load_owners = expand_template_and_named_frontiers(
        admission,
        &facts,
        &changed_resolution,
        &inventory,
        &previous,
        &mut affected,
    )?;
    load_owners.load_owners.extend(
        inventory
            .iter()
            .filter(|(path, file)| {
                languages::by_id(&file.language).is_some_and(|p| p.macro_projection_id().is_some())
                    && !facts.contains_key(**path)
                    && macro_workspaces.contains(languages::workspace_path(path).0)
            })
            .map(|(path, _)| (*path).to_owned()),
    );

    Ok(DeltaFrontiers {
        frontier_tables,
        facts,
        changed_resolution,
        affected,
        named_candidates: load_owners.named_candidates,
        replace_files,
        component_owners,
        load_owners: load_owners.load_owners,
        macro_workspaces,
        loaded_fact_files,
        extract_ms,
    })
}

struct ExtractedDeltaFacts {
    facts: BTreeMap<String, TypedFacts>,
    changed_resolution: BTreeSet<String>,
    old_modified_facts: BTreeMap<String, TypedFacts>,
}

fn extract_modified_and_detect_resolution_changes(
    admission: &DeltaAdmission,
    inventory: &BTreeMap<&str, &FileEntry>,
    previous: &BTreeMap<&str, &FileEntry>,
) -> Result<ExtractedDeltaFacts> {
    let root = &admission.root;
    let adapter = &admission.adapter;
    let dependencies = &admission.dependencies;
    let modified = &admission.modified;
    let admitted = &admission.admitted;

    let modified_files: Vec<&FileEntry> = modified
        .iter()
        .filter_map(|path| inventory.get(path.as_str()).copied())
        .collect();
    let classifier = file_role_classifier(adapter, dependencies);
    let extracted_pairs: Vec<(String, TypedFacts)> = modified_files
        .par_iter()
        .map_init(String::new, |source, &file| {
            let mut extracted = extract_typed_file(root, file, adapter, dependencies, source)?;
            mark_generated(&mut extracted, &classifier, file, source);
            Ok((file.path.clone(), extracted))
        })
        .collect::<Result<_>>()?;
    let facts: BTreeMap<String, TypedFacts> = extracted_pairs.into_iter().collect();
    let mut changed_resolution: BTreeSet<String> = modified
        .iter()
        .filter(|path| {
            !inventory.contains_key(path.as_str()) || !previous.contains_key(path.as_str())
        })
        .cloned()
        .collect();
    let existing_modified: Vec<&str> = facts
        .keys()
        .filter(|path| previous.contains_key(path.as_str()))
        .map(String::as_str)
        .collect();
    let old_modified_facts: BTreeMap<String, TypedFacts> = if existing_modified.is_empty() {
        BTreeMap::new()
    } else {
        let map: BTreeMap<String, TypedFacts> =
            load_frontier_local_facts(admitted, existing_modified.iter().copied())?
                .into_iter()
                .collect();
        let identity_changed: Vec<String> = existing_modified
            .par_iter()
            .filter_map(|&path| {
                let new_facts = facts.get(path)?;
                let Some(old_facts) = map.get(path) else {
                    return Some(Ok(path.to_owned()));
                };
                match resolution_identity_changed_facts(old_facts, new_facts) {
                    Ok(true) => Some(Ok(path.to_owned())),
                    Ok(false) => (linker::needs_reference_identity(path, new_facts)
                        && linker::reference_identity_changed(path, old_facts, new_facts))
                    .then(|| Ok(path.to_owned())),
                    Err(err) => Some(Err(err)),
                }
            })
            .collect::<Result<_>>()?;
        changed_resolution.extend(identity_changed);
        map
    };
    Ok(ExtractedDeltaFacts {
        facts,
        changed_resolution,
        old_modified_facts,
    })
}

fn insert_changed_symbol_names(
    names: &mut BTreeSet<String>,
    name: &str,
    qual: &str,
    kind: &str,
    mod_name: &str,
    local_module: &str,
    src_module: Option<&str>,
) {
    names.insert(qual.to_owned());
    if kind == "route" {
        names.insert(name.to_owned());
    }
    if !matches!(kind, "field" | "method" | "route" | "document") {
        let is_top = qual == name
            || qual
                .strip_prefix(mod_name)
                .and_then(|s| s.strip_prefix('.'))
                == Some(name)
            || qual
                .strip_prefix(local_module)
                .and_then(|s| s.strip_prefix('.'))
                == Some(name)
            || src_module.is_some_and(|m| {
                qual.strip_prefix(m).and_then(|s| s.strip_prefix('.')) == Some(name)
            });
        if is_top {
            names.insert(name.to_owned());
        }
    }
}

fn collect_current_resolution_names(
    facts: &BTreeMap<String, TypedFacts>,
    dependencies: &DependencyRegistry,
    previous_module: Option<&(String, String, String)>,
    path: &str,
    names: &mut BTreeSet<String>,
) {
    let mod_name = module_name(path);
    names.insert(mod_name.clone());
    let (_, local_path) = config::workspace_path(path);
    let local_module = module_name(local_path);
    names.insert(local_module.clone());
    let src_module = local_path
        .split_once("/src/")
        .map(|(_, r)| module_name(r))
        .or_else(|| local_path.strip_prefix("src/").map(module_name));
    if let Some(src_mod) = &src_module {
        names.insert(src_mod.clone());
    }
    let mut stable_module = false;
    if let Some(f) = facts.get(path) {
        names.extend(linker::configured_result_names(f, dependencies));
        stable_module = previous_module.is_some_and(|(id, qualname, language)| {
            f.nodes.iter().any(|n| {
                n.kind == crate::models::tags::NodeKind::Module
                    && &n.id == id
                    && &n.qualname == qualname
                    && n.language.as_str() == language
            })
        });
        for n in &f.nodes {
            insert_changed_symbol_names(
                names,
                &n.name,
                &n.qualname,
                n.kind.as_str(),
                &mod_name,
                &local_module,
                src_module.as_deref(),
            );
        }
    }
    if !stable_module {
        if let Some((_, last)) = local_module.rsplit_once('.') {
            names.insert(last.to_owned());
        }
    }
}

fn collect_changed_resolution_names(
    admission: &DeltaAdmission,
    facts: &BTreeMap<String, TypedFacts>,
    old_modified_facts: &BTreeMap<String, TypedFacts>,
    changed_resolution: &BTreeSet<String>,
    inventory: &BTreeMap<&str, &FileEntry>,
    previous: &BTreeMap<&str, &FileEntry>,
) -> Result<BTreeSet<String>> {
    let admitted = &admission.admitted;
    let dependencies = &admission.dependencies;
    let mut names = BTreeSet::new();
    let callable_providers = linker::configured_callable_provider_paths(
        changed_resolution,
        inventory
            .iter()
            .chain(previous.iter())
            .map(|(path, file)| (*path, file.language.as_str())),
        dependencies,
    );
    if !callable_providers.is_empty() {
        // Configuration-only changes seed old exports before unchanged consumer
        // selection. These indexed names grant no callable resolution authority.
        names.extend(admitted.load_module_exports_names(&callable_providers)?);
    }
    for (owner, name, qual, kind) in admitted.load_changed_resolution_symbols(changed_resolution)? {
        let mod_name = module_name(&owner);
        let (_, local_path) = config::workspace_path(&owner);
        let local_module = module_name(local_path);
        let src_module = local_path
            .split_once("/src/")
            .map(|(_, r)| module_name(r))
            .or_else(|| local_path.strip_prefix("src/").map(module_name));
        insert_changed_symbol_names(
            &mut names,
            &name,
            &qual,
            &kind,
            &mod_name,
            &local_module,
            src_module.as_deref(),
        );
    }
    let mut missing_old_resolution = Vec::new();
    for path in changed_resolution {
        if let Some(old) = old_modified_facts.get(path) {
            names.extend(linker::configured_result_names(old, dependencies));
        } else {
            missing_old_resolution.push(path.as_str());
        }
    }
    if !missing_old_resolution.is_empty() {
        let raw_blobs = admitted.load_frontier_local_facts_only_blobs(&missing_old_resolution)?;
        let decoded: Vec<TypedFacts> = raw_blobs
            .into_par_iter()
            .map(|blob| decode_facts(&blob))
            .collect::<Result<_>>()?;
        for old in &decoded {
            names.extend(linker::configured_result_names(old, dependencies));
        }
    }
    let fact_paths: Vec<&str> = changed_resolution
        .iter()
        .filter(|path| facts.contains_key(*path))
        .map(String::as_str)
        .collect();
    let previous_modules = admitted.load_previous_module_identities(&fact_paths)?;
    for path in changed_resolution {
        collect_current_resolution_names(
            facts,
            dependencies,
            previous_modules.get(path.as_str()),
            path,
            &mut names,
        );
    }
    Ok(names)
}

fn seed_initial_affected_owners(
    admission: &DeltaAdmission,
    facts: &BTreeMap<String, TypedFacts>,
    old_modified_facts: &BTreeMap<String, TypedFacts>,
    changed_resolution: &BTreeSet<String>,
    names: &BTreeSet<String>,
    inventory: &BTreeMap<&str, &FileEntry>,
    previous: &BTreeMap<&str, &FileEntry>,
) -> Result<BTreeSet<String>> {
    let admitted = &admission.admitted;
    let modified = &admission.modified;
    let mut affected = modified.clone();
    if !changed_resolution.is_empty() {
        affected.extend(admitted.load_dependency_owners_for_changed_resolution()?);
    }
    if let Some(family) = template_family(false) {
        let html_targets: BTreeMap<_, Vec<_>> = modified
            .iter()
            .filter(|path| {
                inventory
                    .get(path.as_str())
                    .or_else(|| previous.get(path.as_str()))
                    .is_some_and(|file| is_template_language(&file.language))
            })
            .fold(BTreeMap::new(), |mut targets, path| {
                targets
                    .entry(stable_hash64(path))
                    .or_insert_with(Vec::new)
                    .push(path.as_str());
                targets
            });
        if !html_targets.is_empty() {
            for (owner, symbol, hash) in admitted.load_html_dependents_by_kind(
                crate::store::writer::frontier_batch::HtmlDependentKind::Renders,
                html_targets.keys().copied(),
            )? {
                let Some(target) = languages::profile::resolve_template_target(
                    &owner,
                    &symbol,
                    &admission.dependencies.language_context_for_path(&owner),
                ) else {
                    continue;
                };
                if inventory
                    .get(owner.as_str())
                    .is_some_and(|file| renders_templates(&file.language))
                    && html_targets
                        .get(&hash)
                        .is_some_and(|paths| paths.contains(&target.as_str()))
                    && is_scoped_html_pair(&owner, &target, &admission.dependencies, family)
                {
                    affected.insert(owner);
                }
            }
        }
    }
    if !names.is_empty() {
        affected.extend(admitted.load_shared_owners_for_names(names)?);
    }
    let changed_macro_paths: BTreeSet<_> = changed_resolution
        .iter()
        .filter(|path| {
            inventory
                .get(path.as_str())
                .or_else(|| previous.get(path.as_str()))
                .is_some_and(|file| {
                    languages::by_id(&file.language)
                        .is_some_and(|p| p.macro_projection_id().is_some())
                })
        })
        .cloned()
        .collect();
    let changed_impl_methods =
        changed_rust_impl_methods(admitted, &changed_macro_paths, facts, old_modified_facts)?;
    affected.extend(persisted_possible_call_owners(
        admitted,
        changed_resolution,
    )?);
    affected.extend(unchanged_trait_dispatch_owners(
        admitted,
        &changed_impl_methods,
    )?);
    affected.extend(polymorphic_caller_owners(
        admitted,
        changed_resolution,
        facts,
        old_modified_facts,
    )?);
    Ok(affected)
}

fn collect_import_wave<'a>(
    importers: &'a [(String, String)],
    inventory: &BTreeMap<&str, &FileEntry>,
    is_supported: impl Fn(&str) -> bool,
    facts: &BTreeMap<String, TypedFacts>,
    visited_imports: &mut BTreeSet<String>,
    expanded_imports: &BTreeSet<String>,
    affected: &mut BTreeSet<String>,
) -> (Vec<(&'a str, &'a str)>, Vec<&'a str>) {
    let mut missing_fact_owners = BTreeSet::new();
    let mut candidate_pairs = Vec::new();
    for (owner, upstream) in importers {
        let supported = inventory
            .get(owner.as_str())
            .is_some_and(|file| is_supported(&file.language));
        if !supported {
            continue;
        }
        if visited_imports.insert(owner.clone()) {
            affected.insert(owner.clone());
        }
        if !expanded_imports.contains(owner.as_str()) {
            candidate_pairs.push((owner.as_str(), upstream.as_str()));
            if !facts.contains_key(owner.as_str()) {
                missing_fact_owners.insert(owner.as_str());
            }
        }
    }
    (candidate_pairs, missing_fact_owners.into_iter().collect())
}

fn expand_import_frontier(
    admitted: &PipelineDbSession,
    changed_resolution: &BTreeSet<String>,
    inventory: &BTreeMap<&str, &FileEntry>,
    previous: &BTreeMap<&str, &FileEntry>,
    facts: &mut BTreeMap<String, TypedFacts>,
    affected: &mut BTreeSet<String>,
) -> Result<usize> {
    let mut loaded_fact_files = 0;
    let is_supported = |lang: &str| has_profile_flag(lang, ProfileFlags::IMPORT_FRONTIER);
    let mut import_frontier: BTreeSet<_> = changed_resolution
        .iter()
        .filter(|path| {
            inventory
                .get(path.as_str())
                .or_else(|| previous.get(path.as_str()))
                .is_some_and(|file| is_supported(&file.language))
        })
        .cloned()
        .collect();
    let mut visited_imports = import_frontier.clone();
    let mut expanded_imports = import_frontier.clone();
    while !import_frontier.is_empty() {
        let importers = admitted.load_frontier_dependency_pairs(
            crate::store::writer::frontier_batch::FrontierDependencyQuery::ImportingOwners,
            &import_frontier,
        )?;
        let (candidate_pairs, missing_paths) = collect_import_wave(
            &importers,
            inventory,
            is_supported,
            facts,
            &mut visited_imports,
            &expanded_imports,
            affected,
        );
        if !missing_paths.is_empty() {
            let loaded = load_frontier_local_facts(admitted, missing_paths.iter().copied())?;
            loaded_fact_files += loaded.len();
            facts.extend(loaded);
        }
        let edges_by_pair = admitted.load_import_edges_for_owner_pairs(&candidate_pairs)?;
        let mut next = BTreeSet::new();
        for (owner, upstream) in candidate_pairs {
            let edges = edges_by_pair
                .get(&(owner.to_owned(), upstream.to_owned()))
                .map(Vec::as_slice)
                .unwrap_or(&[]);
            if module_exposes_provider_contract(facts.get(owner), edges)
                && expanded_imports.insert(owner.to_owned())
            {
                next.insert(owner.to_owned());
            }
        }
        import_frontier = next;
    }
    Ok(loaded_fact_files)
}

/// Workspaces whose full Rust macro context cross-module projection must see: those where a modified
/// or deleted file carried macro templates, pending invocations or `#[macro_use]` before or after the change.
fn macro_projection_workspaces(
    admission: &DeltaAdmission,
    facts: &BTreeMap<String, TypedFacts>,
    old_modified_facts: &BTreeMap<String, TypedFacts>,
    inventory: &BTreeMap<&str, &FileEntry>,
) -> Result<BTreeSet<String>> {
    let deleted = admission
        .modified
        .iter()
        .filter(|path| !inventory.contains_key(path.as_str()));
    let old_deleted = load_frontier_local_facts(&admission.admitted, deleted.map(String::as_str))?;
    Ok(facts
        .iter()
        .chain(old_modified_facts)
        .chain(old_deleted.iter().map(|(path, typed)| (path, typed)))
        .filter(|(_, typed)| carries_macro_projection_state(&typed.facts))
        .map(|(path, _)| languages::workspace_path(path).0.to_owned())
        .collect())
}
