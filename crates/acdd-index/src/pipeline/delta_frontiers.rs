use super::hydration::extract_typed_with_cache;
use super::invalidation::{
    changed_rust_impl_methods, delta_components, module_exposes_provider_contract,
    named_projection_candidates, persisted_possible_call_owners, resolution_identity_changed_facts,
    route_include_closure, semantic_fact_owners, unchanged_trait_dispatch_owners,
};
use crate::db::{
    cache,
    writer::{
        cache::{self as extraction_cache, ExtractionCache},
        delta_queries,
        pipeline_session::{PipelineDbSession, TempFrontierTables},
    },
};
use crate::languages::{self, dependency_registry::DependencyRegistry, module_name};
use crate::linker;
use crate::models::{details::carries_macro_projection_state, stable_hash64, FileEntry};
use crate::scanner;
use crate::typed_facts::{decode_facts, TypedFacts};
use acdd_core::config::{self, Adapter};
use anyhow::Result;
use rayon::prelude::*;
use std::{
    collections::{BTreeMap, BTreeSet},
    path::{Path, PathBuf},
    sync::Arc,
    time::Instant,
};

pub(super) struct DeltaAdmission {
    pub(super) root: PathBuf,
    pub(super) adapter: Adapter,
    pub(super) dependencies: DependencyRegistry,
    pub(super) scan: scanner::ScanReport,
    pub(super) inventory: BTreeMap<String, FileEntry>,
    pub(super) previous: Vec<FileEntry>,
    pub(super) modified: BTreeSet<String>,
    pub(super) scan_ms: f64,
    pub(super) generation_lock: acdd_core::platform::lock::FileLockGuard,
    pub(super) idle_readers_guard: cache::IdleReadersGuard,
    pub(super) admitted: PipelineDbSession,
    pub(super) admitted_identity: cache::Identity,
    pub(super) expected: String,
}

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
    cache_dir: Option<&Path>,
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
    admission.admitted.populate_temp_text_frontier(
        "delta_modified_paths",
        admission.modified.iter().map(String::as_str),
    )?;

    let extracting = Instant::now();
    let extracted = extract_modified_and_detect_resolution_changes(
        admission, cache_dir, &inventory, &previous,
    )?;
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
    drop(old_modified_facts);

    let loaded_fact_files = expand_import_frontier(
        &admission.admitted,
        &changed_resolution,
        &inventory,
        &previous,
        &mut facts,
        &mut affected,
    )?;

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
                file.language == "rust"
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

struct TemplateFrontierOutputs {
    named_candidates: BTreeSet<String>,
    load_owners: BTreeSet<String>,
}

pub(super) fn load_frontier_local_facts<'a>(
    admitted: &PipelineDbSession,
    paths: impl Iterator<Item = &'a str>,
) -> Result<Vec<(String, TypedFacts)>> {
    admitted.populate_temp_text_frontier("delta_frontier_text", paths)?;
    let raw_blobs = admitted.load_frontier_local_facts_blobs()?;
    raw_blobs
        .into_par_iter()
        .map(|(path, blob)| Ok((path, decode_facts(&blob)?)))
        .collect()
}

fn extract_modified_and_detect_resolution_changes(
    admission: &DeltaAdmission,
    cache_dir: Option<&Path>,
    inventory: &BTreeMap<&str, &FileEntry>,
    previous: &BTreeMap<&str, &FileEntry>,
) -> Result<ExtractedDeltaFacts> {
    let root = &admission.root;
    let adapter = &admission.adapter;
    let dependencies = &admission.dependencies;
    let modified = &admission.modified;
    let admitted = &admission.admitted;

    let extraction_cache = Arc::new(ExtractionCache::new(match cache_dir {
        Some(dir) => Some(dir.to_owned()),
        None => extraction_cache::default_cache_root()
            .map(|path| acdd_core::fs::resolve_workspace_path(root, &path)),
    }));
    let effective_ruleset_hash =
        extraction_cache::effective_ruleset_hash(&adapter.digest, dependencies.digest());
    let modified_files: Vec<&FileEntry> = modified
        .iter()
        .filter_map(|path| inventory.get(path.as_str()).copied())
        .collect();
    let extracted_pairs: Vec<(String, TypedFacts)> = modified_files
        .par_iter()
        .map_init(String::new, |source, &file| {
            let extracted = extract_typed_with_cache(
                root,
                file,
                adapter,
                dependencies,
                &extraction_cache,
                &effective_ruleset_hash,
                source,
            )?;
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
    admitted: &PipelineDbSession,
    facts: &BTreeMap<String, TypedFacts>,
    dependencies: &DependencyRegistry,
    path: &str,
    names: &mut BTreeSet<String>,
) -> Result<()> {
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
        let previous_module = delta_queries::load_previous_module_identity(admitted, path)?;
        stable_module = previous_module
            .as_ref()
            .is_some_and(|(id, qualname, language)| {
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
    Ok(())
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
        names.extend(delta_queries::load_module_exports_names(
            admitted,
            &callable_providers,
        )?);
    }
    for (owner, name, qual, kind) in
        delta_queries::load_changed_resolution_symbols(admitted, changed_resolution)?
    {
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
        let raw_blobs =
            delta_queries::load_frontier_local_facts_only_blobs(admitted, &missing_old_resolution)?;
        let decoded: Vec<TypedFacts> = raw_blobs
            .into_par_iter()
            .map(|blob| decode_facts(&blob))
            .collect::<Result<_>>()?;
        for old in &decoded {
            names.extend(linker::configured_result_names(old, dependencies));
        }
    }
    for path in changed_resolution {
        collect_current_resolution_names(admitted, facts, dependencies, path, &mut names)?;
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
        affected.extend(delta_queries::load_dependency_owners_for_changed_resolution(admitted)?);
    }
    #[cfg(feature = "lang-html")]
    {
        let html_targets: BTreeMap<_, Vec<_>> = modified
            .iter()
            .filter(|path| {
                inventory
                    .get(path.as_str())
                    .or_else(|| previous.get(path.as_str()))
                    .is_some_and(|file| file.language == "html")
            })
            .fold(BTreeMap::new(), |mut targets, path| {
                targets
                    .entry(stable_hash64(path))
                    .or_insert_with(Vec::new)
                    .push(path.as_str());
                targets
            });
        if !html_targets.is_empty() {
            let family = languages::LanguageFamily("python");
            for (owner, symbol, hash) in
                delta_queries::load_html_render_owners(admitted, html_targets.keys().copied())?
            {
                let Some(target) = languages::markup::html::local_template_target(
                    &owner,
                    &symbol,
                    &admission.dependencies.language_context_for_path(&owner),
                ) else {
                    continue;
                };
                if inventory
                    .get(owner.as_str())
                    .is_some_and(|file| file.language == "python")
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
        affected.extend(delta_queries::load_shared_owners_for_names(
            admitted, names,
        )?);
    }
    let changed_rust_paths: BTreeSet<_> = changed_resolution
        .iter()
        .filter(|path| {
            inventory
                .get(path.as_str())
                .or_else(|| previous.get(path.as_str()))
                .is_some_and(|file| file.language == "rust")
        })
        .cloned()
        .collect();
    let changed_impl_methods =
        changed_rust_impl_methods(admitted, &changed_rust_paths, facts, old_modified_facts)?;
    affected.extend(persisted_possible_call_owners(
        admitted,
        &changed_rust_paths,
    )?);
    affected.extend(unchanged_trait_dispatch_owners(
        admitted,
        &changed_impl_methods,
    )?);
    Ok(affected)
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
    let is_supported = |lang: &str| {
        matches!(
            lang,
            "python" | "javascript" | "typescript" | "vue" | "rust"
        )
    };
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
        let importers = delta_queries::load_importing_owners(admitted, &import_frontier)?;
        let mut next = BTreeSet::new();
        for (owner, upstream) in importers {
            let supported = inventory
                .get(owner.as_str())
                .is_some_and(|file| is_supported(&file.language));
            if supported && visited_imports.insert(owner.clone()) {
                affected.insert(owner.clone());
            }
            if supported
                && module_exposes_provider_contract(
                    admitted,
                    &owner,
                    &upstream,
                    facts,
                    &mut loaded_fact_files,
                )?
                && expanded_imports.insert(owner.clone())
            {
                next.insert(owner);
            }
        }
        import_frontier = next;
    }
    Ok(loaded_fact_files)
}

#[cfg(feature = "lang-html")]
fn is_scoped_html_pair(
    owner: &str,
    target: &str,
    dependencies: &DependencyRegistry,
    family: languages::LanguageFamily,
) -> bool {
    config::workspace_path(owner).0 == config::workspace_path(target).0
        && dependencies.nearest_manifest_scope_for_path(family, owner)
            == dependencies.nearest_manifest_scope_for_path(family, target)
}

#[cfg(feature = "lang-html")]
fn initial_html_frontier(
    affected: &BTreeSet<String>,
    inventory: &BTreeMap<&str, &FileEntry>,
) -> (BTreeSet<String>, BTreeSet<String>) {
    let frontier: BTreeSet<_> = affected
        .iter()
        .filter(|path| {
            inventory
                .get(path.as_str())
                .is_some_and(|file| file.language == "html")
        })
        .cloned()
        .collect();
    let visited = frontier.clone();
    (frontier, visited)
}

#[cfg(feature = "lang-html")]
fn collect_python_template_targets(
    provider: &str,
    provider_facts: &TypedFacts,
    dependencies: &DependencyRegistry,
    inventory: &BTreeMap<&str, &FileEntry>,
    affected: &mut BTreeSet<String>,
) {
    let family = languages::LanguageFamily("python");
    let scope = dependencies.nearest_manifest_scope_for_path(family, provider);
    let workspace = config::workspace_path(provider).0;
    for node in provider_facts
        .nodes
        .iter()
        .filter(|node| node.language == crate::models::tags::LanguageId::Python)
    {
        let Some(flow) = provider_facts.flows.get(node) else {
            continue;
        };
        for context in flow.template_contexts() {
            let Some(target) = context.target_path.clone() else {
                continue;
            };
            if inventory
                .get(target.as_str())
                .is_some_and(|file| file.language == "html")
                && config::workspace_path(&target).0 == workspace
                && dependencies.nearest_manifest_scope_for_path(family, &target) == scope
            {
                affected.insert(target);
            }
        }
    }
}

#[cfg(feature = "lang-html")]
fn seed_html_targets_from_modified_python(
    admission: &DeltaAdmission,
    facts: &BTreeMap<String, TypedFacts>,
    inventory: &BTreeMap<&str, &FileEntry>,
    previous: &BTreeMap<&str, &FileEntry>,
    affected: &mut BTreeSet<String>,
) -> Result<()> {
    let modified_python: Vec<_> = admission
        .modified
        .iter()
        .filter(|path| {
            inventory
                .get(path.as_str())
                .or_else(|| previous.get(path.as_str()))
                .is_some_and(|file| file.language == "python")
        })
        .map(String::as_str)
        .collect();
    if modified_python.is_empty() {
        return Ok(());
    }
    for target in delta_queries::load_rendered_targets(&admission.admitted, &modified_python)? {
        if inventory
            .get(target.as_str())
            .is_some_and(|file| file.language == "html")
        {
            affected.insert(target);
        }
    }
    for provider in modified_python {
        if let Some(provider_facts) = facts.get(provider) {
            collect_python_template_targets(
                provider,
                provider_facts,
                &admission.dependencies,
                inventory,
                affected,
            );
        }
    }
    Ok(())
}

#[cfg(feature = "lang-html")]
fn collect_local_html_includes(
    owner: &str,
    facts: &BTreeMap<String, TypedFacts>,
    dependencies: &DependencyRegistry,
    record_target: &mut impl FnMut(&str, String),
) {
    let Some(file_facts) = facts.get(owner) else {
        return;
    };
    let context = dependencies.language_context_for_path(owner);
    for reference in file_facts
        .references
        .iter()
        .filter(|reference| reference.kind == "includes")
    {
        if let Some(target) =
            languages::markup::html::local_template_target(owner, &reference.expression, &context)
        {
            record_target(owner, target);
        }
    }
}

#[cfg(feature = "lang-html")]
fn expand_html_include_targets(
    admission: &DeltaAdmission,
    facts: &BTreeMap<String, TypedFacts>,
    inventory: &BTreeMap<&str, &FileEntry>,
    previous: &BTreeMap<&str, &FileEntry>,
    affected: &mut BTreeSet<String>,
) -> Result<()> {
    let admitted = &admission.admitted;
    let dependencies = &admission.dependencies;
    let family = languages::LanguageFamily("python");
    seed_html_targets_from_modified_python(admission, facts, inventory, previous, affected)?;
    let (mut frontier, mut visited) = initial_html_frontier(affected, inventory);
    for _ in 0..16 {
        if frontier.is_empty() {
            break;
        }
        let rows = delta_queries::load_html_include_targets(admitted, &frontier)?;
        let mut next = BTreeSet::new();
        let mut record_target = |owner: &str, target: String| {
            if inventory
                .get(target.as_str())
                .is_some_and(|file| file.language == "html")
                && is_scoped_html_pair(owner, &target, dependencies, family)
                && visited.insert(target.clone())
            {
                affected.insert(target.clone());
                next.insert(target);
            }
        };
        for (owner, target) in rows {
            record_target(&owner, target);
        }
        for owner in &frontier {
            collect_local_html_includes(owner, facts, dependencies, &mut record_target);
        }
        frontier = next;
    }
    Ok(())
}

#[cfg(feature = "lang-html")]
fn expand_html_include_dependents(
    admission: &DeltaAdmission,
    inventory: &BTreeMap<&str, &FileEntry>,
    affected: &BTreeSet<String>,
    load_owners: &mut BTreeSet<String>,
) -> Result<()> {
    let admitted = &admission.admitted;
    let dependencies = &admission.dependencies;
    let modified = &admission.modified;
    let family = languages::LanguageFamily("javascript");
    let (mut frontier, mut visited) = initial_html_frontier(affected, inventory);
    for _ in 0..16 {
        if frontier.is_empty() {
            break;
        }
        let mut targets = BTreeMap::<_, Vec<&str>>::new();
        for path in &frontier {
            targets.entry(stable_hash64(path)).or_default().push(path);
        }
        let rows = delta_queries::load_html_include_dependents(admitted, targets.keys().copied())?;
        let mut next = BTreeSet::new();
        for (hash, owner) in rows {
            let Some(owner_file) = inventory.get(owner.as_str()) else {
                continue;
            };
            if owner_file.language != "html"
                || !targets.get(&hash).is_some_and(|paths| {
                    paths
                        .iter()
                        .any(|target| is_scoped_html_pair(&owner, target, dependencies, family))
                })
            {
                continue;
            }
            if visited.insert(owner.clone()) {
                if !modified.contains(&owner) {
                    load_owners.insert(owner.clone());
                }
                next.insert(owner);
            }
        }
        frontier = next;
    }
    Ok(())
}

/// Marks HTML templates under every template loader root whose provider changed, before or after the edit.
fn expand_changed_loader_root_templates(
    admission: &DeltaAdmission,
    facts: &BTreeMap<String, TypedFacts>,
    inventory: &BTreeMap<&str, &FileEntry>,
    affected: &mut BTreeSet<String>,
) -> Result<()> {
    let modified = &admission.modified;
    let old_loader_roots = delta_queries::load_modified_template_loader_roots(&admission.admitted)?;
    let new_loader_roots = facts
        .iter()
        .filter(|(provider, _)| {
            modified.contains(*provider) && inventory.contains_key(provider.as_str())
        })
        .flat_map(|(provider, file_facts)| {
            file_facts
                .nodes
                .iter()
                .filter(|node| node.kind == crate::models::tags::NodeKind::TemplateLoaderRoot)
                .map(move |node| (provider.as_str(), node.name.as_str()))
        });
    let changed_roots = old_loader_roots
        .iter()
        .filter(|(provider, _)| modified.contains(provider))
        .map(|(provider, directory)| (provider.as_str(), directory.as_str()))
        .chain(new_loader_roots);
    let family = languages::LanguageFamily("python");
    let dependencies = &admission.dependencies;
    for (provider, directory) in changed_roots {
        let Some(scope) = dependencies.nearest_manifest_scope_for_path(family, provider) else {
            continue;
        };
        affected.extend(
            inventory
                .iter()
                .filter(|(path, file)| {
                    file.language == "html"
                        && path
                            .strip_prefix(directory)
                            .is_some_and(|suffix| suffix.starts_with('/'))
                        && dependencies.nearest_manifest_scope_for_path(family, path) == Some(scope)
                })
                .map(|(path, _)| (*path).to_owned()),
        );
    }
    Ok(())
}

/// Loads the unmodified template loader providers whose roots contain an affected HTML template.
fn add_affected_template_loader_owners(
    admission: &DeltaAdmission,
    inventory: &BTreeMap<&str, &FileEntry>,
    affected: &BTreeSet<String>,
    load_owners: &mut BTreeSet<String>,
) -> Result<()> {
    let roots: BTreeSet<String> = affected
        .iter()
        .filter(|path| {
            inventory
                .get(path.as_str())
                .is_some_and(|file| file.language == "html")
        })
        .flat_map(|path| {
            std::iter::successors(path.rsplit_once('/').map(|(dir, _)| dir), |dir| {
                dir.rsplit_once('/').map(|(parent, _)| parent)
            })
        })
        .map(str::to_owned)
        .collect();
    if roots.is_empty() {
        return Ok(());
    }
    let providers =
        delta_queries::load_template_loader_providers_by_roots(&admission.admitted, &roots)?;
    load_owners.extend(providers.into_iter().filter(|provider| {
        inventory.contains_key(provider.as_str()) && !admission.modified.contains(provider)
    }));
    Ok(())
}

fn expand_template_and_named_frontiers(
    admission: &DeltaAdmission,
    facts: &BTreeMap<String, TypedFacts>,
    changed_resolution: &BTreeSet<String>,
    inventory: &BTreeMap<&str, &FileEntry>,
    previous: &BTreeMap<&str, &FileEntry>,
    affected: &mut BTreeSet<String>,
) -> Result<TemplateFrontierOutputs> {
    let admitted = &admission.admitted;
    let modified = &admission.modified;
    let template_inputs_changed = modified.iter().any(|path| {
        inventory
            .get(path.as_str())
            .or_else(|| previous.get(path.as_str()))
            .is_some_and(|file| matches!(file.language.as_str(), "html" | "python"))
    });
    if template_inputs_changed {
        expand_changed_loader_root_templates(admission, facts, inventory, affected)?;
        #[cfg(feature = "lang-html")]
        expand_html_include_targets(admission, facts, inventory, previous, affected)?;
    }
    affected.extend(semantic_fact_owners(admitted, facts, affected, inventory)?);
    let named_candidates = named_projection_candidates(
        admitted,
        facts,
        affected,
        inventory,
        &admission.dependencies,
        changed_resolution,
        Some(modified),
    )?;
    let previously_affected = affected.clone();
    affected.extend(named_candidates.iter().cloned());
    let mut load_owners: BTreeSet<_> = affected
        .difference(modified)
        .filter(|path| !named_candidates.contains(*path) || previously_affected.contains(*path))
        .filter(|path| inventory.contains_key(path.as_str()) && !facts.contains_key(path.as_str()))
        .cloned()
        .collect();
    if template_inputs_changed {
        add_affected_template_loader_owners(admission, inventory, affected, &mut load_owners)?;
        #[cfg(feature = "lang-html")]
        expand_html_include_dependents(admission, inventory, affected, &mut load_owners)?;
    }
    Ok(TemplateFrontierOutputs {
        named_candidates,
        load_owners,
    })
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
