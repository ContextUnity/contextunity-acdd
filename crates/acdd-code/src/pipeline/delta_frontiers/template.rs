//! Template/HTML include frontier expansion: owners whose rendering templates or loader roots changed.

use super::super::invalidation::{named_projection_candidates, semantic_fact_owners};
use super::admission::DeltaAdmission;
use crate::languages::{
    self, dependency_registry::DependencyRegistry, profile::language_profile::ProfileFlags,
};
use crate::models::{stable_hash64, FileEntry};
use crate::semantic::typed_facts::TypedFacts;
use acdd_core::config;
use anyhow::Result;
use std::collections::{BTreeMap, BTreeSet};

pub(super) fn is_template_language(lang: &str) -> bool {
    has_profile_flag(lang, ProfileFlags::TEMPLATE_LANGUAGE)
}

pub(super) fn renders_templates(lang: &str) -> bool {
    has_profile_flag(lang, ProfileFlags::RENDERS_TEMPLATES)
}

pub(super) fn template_family(include_dependents: bool) -> Option<languages::LanguageFamily> {
    let profile = languages::profiles().find(|p| p.flags().has(ProfileFlags::TEMPLATE_LANGUAGE))?;
    if include_dependents {
        Some(profile.family())
    } else {
        profile.template_provider_family()
    }
}
pub(super) fn is_scoped_html_pair(
    owner: &str,
    target: &str,
    dependencies: &DependencyRegistry,
    family: languages::LanguageFamily,
) -> bool {
    config::workspace_path(owner).0 == config::workspace_path(target).0
        && dependencies.nearest_manifest_scope_for_path(family, owner)
            == dependencies.nearest_manifest_scope_for_path(family, target)
}

fn initial_html_frontier(
    affected: &BTreeSet<String>,
    inventory: &BTreeMap<&str, &FileEntry>,
) -> (BTreeSet<String>, BTreeSet<String>) {
    let frontier: BTreeSet<_> = affected
        .iter()
        .filter(|path| {
            inventory
                .get(path.as_str())
                .is_some_and(|file| is_template_language(&file.language))
        })
        .cloned()
        .collect();
    let visited = frontier.clone();
    (frontier, visited)
}

fn collect_python_template_targets(
    provider: &str,
    provider_facts: &TypedFacts,
    dependencies: &DependencyRegistry,
    inventory: &BTreeMap<&str, &FileEntry>,
    family: languages::LanguageFamily,
    affected: &mut BTreeSet<String>,
) {
    let scope = dependencies.nearest_manifest_scope_for_path(family, provider);
    let workspace = config::workspace_path(provider).0;
    for node in provider_facts
        .nodes
        .iter()
        .filter(|node| renders_templates(node.language.as_str()))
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
                .is_some_and(|file| is_template_language(&file.language))
                && config::workspace_path(&target).0 == workspace
                && dependencies.nearest_manifest_scope_for_path(family, &target) == scope
            {
                affected.insert(target);
            }
        }
    }
}

fn seed_html_targets_from_modified_python(
    admission: &DeltaAdmission,
    facts: &BTreeMap<String, TypedFacts>,
    inventory: &BTreeMap<&str, &FileEntry>,
    previous: &BTreeMap<&str, &FileEntry>,
    family: languages::LanguageFamily,
    affected: &mut BTreeSet<String>,
) -> Result<()> {
    let modified_python: Vec<_> = admission
        .modified
        .iter()
        .filter(|path| {
            inventory
                .get(path.as_str())
                .or_else(|| previous.get(path.as_str()))
                .is_some_and(|file| renders_templates(&file.language))
        })
        .map(String::as_str)
        .collect();
    if modified_python.is_empty() {
        return Ok(());
    }
    for target in admission.admitted.load_rendered_targets(&modified_python)? {
        if inventory
            .get(target.as_str())
            .is_some_and(|file| is_template_language(&file.language))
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
                family,
                affected,
            );
        }
    }
    Ok(())
}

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
            languages::profile::resolve_template_target(owner, &reference.expression, &context)
        {
            record_target(owner, target);
        }
    }
}

fn expand_html_include_targets(
    admission: &DeltaAdmission,
    facts: &BTreeMap<String, TypedFacts>,
    inventory: &BTreeMap<&str, &FileEntry>,
    previous: &BTreeMap<&str, &FileEntry>,
    affected: &mut BTreeSet<String>,
) -> Result<()> {
    let Some(family) = template_family(false) else {
        return Ok(());
    };
    let admitted = &admission.admitted;
    let dependencies = &admission.dependencies;
    seed_html_targets_from_modified_python(
        admission, facts, inventory, previous, family, affected,
    )?;
    let (mut frontier, mut visited) = initial_html_frontier(affected, inventory);
    for _ in 0..16 {
        if frontier.is_empty() {
            break;
        }
        let rows = admitted.load_frontier_dependency_pairs(
            crate::store::writer::frontier_batch::FrontierDependencyQuery::HtmlIncludeTargets,
            &frontier,
        )?;
        let mut next = BTreeSet::new();
        let mut record_target = |owner: &str, target: String| {
            if inventory
                .get(target.as_str())
                .is_some_and(|file| is_template_language(&file.language))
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

fn expand_html_include_dependents(
    admission: &DeltaAdmission,
    inventory: &BTreeMap<&str, &FileEntry>,
    affected: &BTreeSet<String>,
    load_owners: &mut BTreeSet<String>,
) -> Result<()> {
    let Some(family) = template_family(true) else {
        return Ok(());
    };
    let admitted = &admission.admitted;
    let dependencies = &admission.dependencies;
    let modified = &admission.modified;
    let (mut frontier, mut visited) = initial_html_frontier(affected, inventory);
    for _ in 0..16 {
        if frontier.is_empty() {
            break;
        }
        let mut targets = BTreeMap::<_, Vec<&str>>::new();
        for path in &frontier {
            targets.entry(stable_hash64(path)).or_default().push(path);
        }
        let rows = admitted.load_html_dependents_by_kind(
            crate::store::writer::frontier_batch::HtmlDependentKind::Includes,
            targets.keys().copied(),
        )?;
        let mut next = BTreeSet::new();
        for (owner, _symbol, hash) in rows {
            let Some(owner_file) = inventory.get(owner.as_str()) else {
                continue;
            };
            if !is_template_language(&owner_file.language)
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
    let Some(family) = template_family(false) else {
        return Ok(());
    };
    let modified = &admission.modified;
    let old_loader_roots = admission.admitted.load_modified_template_loader_roots()?;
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
    let dependencies = &admission.dependencies;
    for (provider, directory) in changed_roots {
        let Some(scope) = dependencies.nearest_manifest_scope_for_path(family, provider) else {
            continue;
        };
        affected.extend(
            inventory
                .iter()
                .filter(|(path, file)| {
                    is_template_language(&file.language)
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
                .is_some_and(|file| is_template_language(&file.language))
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
    let providers = admission
        .admitted
        .load_template_loader_providers_by_roots(&roots)?;
    load_owners.extend(providers.into_iter().filter(|provider| {
        inventory.contains_key(provider.as_str()) && !admission.modified.contains(provider)
    }));
    Ok(())
}

pub(super) fn expand_template_and_named_frontiers(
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
            .is_some_and(|file| {
                is_template_language(&file.language) || renders_templates(&file.language)
            })
    });
    if template_inputs_changed {
        expand_changed_loader_root_templates(admission, facts, inventory, affected)?;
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
        expand_html_include_dependents(admission, inventory, affected, &mut load_owners)?;
    }
    Ok(TemplateFrontierOutputs {
        named_candidates,
        load_owners,
    })
}

pub(super) struct TemplateFrontierOutputs {
    pub(super) named_candidates: BTreeSet<String>,
    pub(super) load_owners: BTreeSet<String>,
}

pub(super) fn has_profile_flag(lang: &str, flag: ProfileFlags) -> bool {
    languages::by_id(lang).is_some_and(|p| p.flags().has(flag))
}
