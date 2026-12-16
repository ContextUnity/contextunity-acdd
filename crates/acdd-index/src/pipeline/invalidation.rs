use super::component_graph::component_owners;
use crate::{
    db::writer::{delta_queries, pipeline_session::PipelineDbSession},
    languages, linker,
    models::{Facts, FileEntry, NodeDetailKey},
    typed_facts::{decode_facts, TypedFacts},
};
use acdd_core::config;
use anyhow::Result;
use rayon::prelude::*;
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};

pub(super) fn delta_components(
    session: &PipelineDbSession,
    modified: &BTreeSet<String>,
    facts: &BTreeMap<String, TypedFacts>,
    replace_files: &mut BTreeSet<String>,
) -> Result<BTreeMap<String, String>> {
    let previous = delta_queries::load_component_owners_map(session)?;
    let paths = delta_queries::load_unmodified_module_owners(session, modified)?;
    let current = component_owners(paths.iter().map(String::as_str).chain(
        facts.iter().filter_map(|(path, f)| {
            f.nodes
                .iter()
                .any(|n| n.kind == crate::models::tags::NodeKind::Module)
                .then_some(path.as_str())
        }),
    ));
    for (root, owner) in &previous {
        if current.get(root) != Some(owner) {
            replace_files.insert(owner.clone());
        }
    }
    for (root, owner) in &current {
        if previous.get(root) != Some(owner) {
            replace_files.insert(owner.clone());
        }
    }
    Ok(current)
}

pub(super) type RustImplShapes = BTreeMap<String, BTreeMap<String, String>>;

pub(super) fn rust_impl_shapes(facts: &Facts) -> Result<RustImplShapes> {
    let imports: BTreeSet<_> = facts
        .references
        .iter()
        .filter(|reference| reference.kind == "imports")
        .map(|reference| {
            (
                reference.expression.as_str(),
                reference.alias.as_deref(),
                reference.module.as_deref(),
            )
        })
        .collect();
    let mut shapes = RustImplShapes::new();
    let mut implementation_keys = std::collections::HashMap::new();
    for implementation in facts
        .nodes
        .iter()
        .filter(|node| node.kind == crate::models::tags::NodeKind::Impl)
    {
        let identity = serde_json::json!({
            "receiver_type": implementation.detail_get(NodeDetailKey::RECEIVER_TYPE).unwrap_or(&Value::Null),
            "impl_trait": implementation.detail_get(NodeDetailKey::IMPL_TRAIT).unwrap_or(&Value::Null),
            "generic_impl": implementation.detail_get(NodeDetailKey::GENERIC_IMPL).unwrap_or(&Value::Null),
            "uniform_generic_impl": implementation.detail_get(NodeDetailKey::UNIFORM_GENERIC_IMPL).unwrap_or(&Value::Null),
            "imports": &imports,
        });
        let key = serde_json::to_string(&identity)?;
        implementation_keys.insert(implementation.id.as_str(), key.clone());
        shapes.entry(key).or_default();
    }
    let by_id: std::collections::HashMap<_, _> = facts
        .nodes
        .iter()
        .map(|node| (node.id.as_str(), node))
        .collect();
    for edge in facts.edges.iter().filter(|edge| edge.kind == "contains") {
        let (Some(implementation), Some(method)) = (
            implementation_keys.get(edge.src.as_str()),
            by_id.get(edge.dst.as_str()),
        ) else {
            continue;
        };
        if method.kind != crate::models::tags::NodeKind::Method {
            continue;
        }
        let signature = serde_json::json!({
            "name": method.name,
            "is_static": method.detail_get(NodeDetailKey::IS_STATIC).unwrap_or(&Value::Null),
            "unproven_bounds": method.detail_get(NodeDetailKey::UNPROVEN_BOUNDS).unwrap_or(&Value::Null),
            "signature": method.detail_get(NodeDetailKey::SIGNATURE).unwrap_or(&Value::Null),
            "param_types": method.parameter_types_value(),
            "return_type": method.detail_get(NodeDetailKey::RETURN_TYPE).unwrap_or(&Value::Null),
        });
        shapes
            .get_mut(implementation)
            .expect("implementation shape was initialized")
            .insert(serde_json::to_string(&signature)?, method.name.clone());
    }
    Ok(shapes)
}

pub(super) fn changed_rust_impl_methods(
    session: &PipelineDbSession,
    changed_rust_paths: &BTreeSet<String>,
    facts: &BTreeMap<String, TypedFacts>,
    old_modified_facts: &BTreeMap<String, TypedFacts>,
) -> Result<BTreeSet<String>> {
    if changed_rust_paths.is_empty() {
        return Ok(BTreeSet::new());
    }
    let missing_paths: Vec<&str> = changed_rust_paths
        .iter()
        .filter(|path| !old_modified_facts.contains_key(*path))
        .map(String::as_str)
        .collect();
    let fetched_old: BTreeMap<String, TypedFacts> = if missing_paths.is_empty() {
        BTreeMap::new()
    } else {
        session.populate_temp_text_frontier("delta_frontier_text", missing_paths)?;
        let raw_blobs = session.load_frontier_local_facts_blobs()?;
        raw_blobs
            .into_par_iter()
            .map(|(path, blob)| Ok((path, decode_facts(&blob)?)))
            .collect::<Result<BTreeMap<_, _>>>()?
    };
    let mut changed_methods = BTreeSet::new();
    for path in changed_rust_paths {
        let old_shapes = old_modified_facts
            .get(path)
            .or_else(|| fetched_old.get(path))
            .map(|typed| rust_impl_shapes(&typed.facts))
            .transpose()?
            .unwrap_or_default();
        let new_shapes = facts
            .get(path)
            .map(|typed| rust_impl_shapes(&typed.facts))
            .transpose()?
            .unwrap_or_default();
        if old_shapes == new_shapes {
            continue;
        }
        for key in old_shapes
            .keys()
            .chain(new_shapes.keys())
            .collect::<BTreeSet<_>>()
        {
            if old_shapes.get(key) == new_shapes.get(key) {
                continue;
            }
            changed_methods.extend(
                old_shapes
                    .get(key)
                    .into_iter()
                    .chain(new_shapes.get(key))
                    .flat_map(|methods| methods.values().cloned()),
            );
        }
    }
    Ok(changed_methods)
}

fn collect_python_module_paths(
    session: &PipelineDbSession,
    facts: &BTreeMap<String, TypedFacts>,
    modified: &BTreeSet<String>,
    inventory: &BTreeMap<&str, &FileEntry>,
) -> Result<std::collections::HashMap<(String, String), String>> {
    let mut module_paths = std::collections::HashMap::new();
    for (path, module) in delta_queries::load_python_module_paths(session)? {
        if modified.contains(&path) || inventory.contains_key(path.as_str()) {
            module_paths.insert((config::workspace_path(&path).0.to_owned(), module), path);
        }
    }
    for (path, typed) in facts {
        let workspace = config::workspace_path(path).0.to_owned();
        for module in typed.facts.nodes.iter().filter(|node| {
            node.kind == crate::models::tags::NodeKind::Module
                && node.language == crate::models::tags::LanguageId::Python
        }) {
            module_paths.insert((workspace.clone(), module.qualname.clone()), path.clone());
        }
    }
    Ok(module_paths)
}

fn collect_route_include_rows(
    session: &PipelineDbSession,
    facts: &BTreeMap<String, TypedFacts>,
    modified: &BTreeSet<String>,
    inventory: &BTreeMap<&str, &FileEntry>,
) -> Result<Vec<(String, String)>> {
    let mut include_rows = Vec::new();
    for (owner, details) in delta_queries::load_route_include_details(session)? {
        if modified.contains(&owner) || !inventory.contains_key(owner.as_str()) {
            continue;
        }
        let details: serde_json::Value = serde_json::from_str(&details)?;
        if let Some(module) = details
            .get(NodeDetailKey::INCLUDE_MODULE)
            .and_then(Value::as_str)
        {
            include_rows.push((owner, module.to_owned()));
        }
    }
    for (path, typed) in facts {
        for route in typed
            .facts
            .nodes
            .iter()
            .filter(|node| node.kind == crate::models::tags::NodeKind::Route)
        {
            if let Some(module) = route.detail_str(NodeDetailKey::INCLUDE_MODULE) {
                include_rows.push((path.clone(), module.to_owned()));
            }
        }
    }
    Ok(include_rows)
}

pub(super) fn route_include_closure(
    session: &PipelineDbSession,
    facts: &BTreeMap<String, TypedFacts>,
    modified: &BTreeSet<String>,
    inventory: &BTreeMap<&str, &FileEntry>,
) -> Result<BTreeSet<String>> {
    let module_paths = collect_python_module_paths(session, facts, modified, inventory)?;
    let include_rows = collect_route_include_rows(session, facts, modified, inventory)?;
    let mut relations = BTreeSet::new();
    for (parent, module) in include_rows {
        let workspace = config::workspace_path(&parent).0.to_owned();
        if let Some(child) = module_paths.get(&(workspace, module)) {
            relations.insert((parent, child.clone()));
        }
    }
    let mut closure = modified.clone();
    loop {
        let mut changed = false;
        for (parent, child) in &relations {
            if closure.contains(parent) || closure.contains(child) {
                changed |= closure.insert(parent.clone());
                changed |= closure.insert(child.clone());
            }
        }
        if !changed {
            break;
        }
    }
    Ok(closure)
}

fn collect_file_semantic_keys(typed: &TypedFacts, keys: &mut BTreeSet<String>) -> Result<()> {
    for (_, entry) in typed.facts.semantic.entries() {
        let crate::typed_facts::SemanticState::Valid { facts: values, .. } = &entry.state else {
            if let crate::typed_facts::SemanticState::Invalid { error, .. } = &entry.state {
                anyhow::bail!("{error}");
            }
            unreachable!();
        };
        for fact in values {
            keys.insert(fact.identity.dependency_key());
        }
    }
    if typed.facts.semantic.is_complete() {
        return Ok(());
    }
    for (index, node) in typed.facts.nodes.iter().enumerate() {
        if typed.facts.semantic.state(index).is_some() {
            continue;
        }
        for fact in languages::semantic::decode(node)? {
            keys.insert(fact.identity.dependency_key());
        }
    }
    Ok(())
}

pub(super) fn semantic_fact_owners(
    session: &PipelineDbSession,
    facts: &BTreeMap<String, TypedFacts>,
    seeds: &BTreeSet<String>,
    inventory: &BTreeMap<&str, &FileEntry>,
) -> Result<BTreeSet<String>> {
    let mut keys = BTreeSet::new();
    for (_, typed) in facts.iter().filter(|(path, _)| seeds.contains(*path)) {
        collect_file_semantic_keys(typed, &mut keys)?;
    }
    if !seeds.is_empty() {
        keys.extend(delta_queries::load_old_semantic_keys(session, seeds)?);
    }
    if keys.is_empty() {
        return Ok(BTreeSet::new());
    }
    let paths = delta_queries::load_shared_owners_for_text_keys(session, &keys)?;
    Ok(paths
        .into_iter()
        .filter(|path| inventory.contains_key(path.as_str()))
        .collect())
}

fn select_unavailable_scope_owners(
    inventory: &BTreeMap<&str, &FileEntry>,
    dependencies: &languages::dependency_registry::DependencyRegistry,
    unavailable_scopes: &BTreeSet<String>,
    unavailable_owners: &BTreeSet<String>,
    selected: &mut BTreeSet<String>,
) {
    for path in inventory.keys() {
        let admitted = unavailable_scopes
            .contains(languages::dependency_registry::named_binding_project(
                path,
                dependencies,
            ))
            || dependencies.language_context_for_path(path).syntax_rules.iter().any(|rule| {
                matches!(&rule.operation, languages::manifests::syntax::SyntaxOperation::NamedBinding { domain, .. }
                    if unavailable_owners.iter().any(|owner| dependencies.named_scope_admits(path, owner, domain)))
            });
        if admitted {
            selected.insert((*path).to_owned());
        }
    }
}

pub(super) fn named_projection_candidates(
    session: &PipelineDbSession,
    facts: &BTreeMap<String, TypedFacts>,
    seeds: &BTreeSet<String>,
    inventory: &BTreeMap<&str, &FileEntry>,
    dependencies: &languages::dependency_registry::DependencyRegistry,
    changed_resolution: &BTreeSet<String>,
    previous_owners: Option<&BTreeSet<String>>,
) -> Result<BTreeSet<String>> {
    let mut selectors = BTreeSet::new();
    let mut unavailable_scopes = BTreeSet::new();
    let mut unavailable_owners = BTreeSet::new();
    let mut collect = |path: &str, file: &TypedFacts| {
        if file.flows.named_uncertainty_faults().next().is_some() {
            unavailable_scopes.insert(
                languages::dependency_registry::named_binding_project(path, dependencies)
                    .to_owned(),
            );
            unavailable_owners.insert(path.to_owned());
        }
        selectors.extend(file.references.iter().filter_map(|reference| {
            let is_def = reference.kind == "semantic_named_definition";
            let keep = reference.kind == "semantic_named_reference"
                || (is_def && changed_resolution.contains(path));
            keep.then_some(reference.module.as_ref())
                .flatten()
                .map(|domain| {
                    (
                        path.to_owned(),
                        domain.clone(),
                        reference.expression.clone(),
                        is_def,
                    )
                })
        }));
    };
    for (path, file) in facts.iter().filter(|(path, _)| seeds.contains(*path)) {
        collect(path, file);
    }
    // Only modified/deleted inputs need an old snapshot comparison. Unchanged
    // affected providers contribute selectors after their one canonical load.
    if let Some(previous_owners) = previous_owners.filter(|owners| !owners.is_empty()) {
        session.populate_temp_text_frontier(
            "delta_frontier_text",
            previous_owners.iter().map(String::as_str),
        )?;
        let raw_blobs = session.load_frontier_local_facts_blobs()?;
        let decoded: Vec<(String, TypedFacts)> = raw_blobs
            .into_par_iter()
            .map(|(path, blob)| Ok((path, decode_facts(&blob)?)))
            .collect::<Result<_>>()?;
        for (path, typed) in &decoded {
            collect(path, typed);
        }
    }
    let mut selected = BTreeSet::new();
    // A bounded carrier can explicitly make configured named authority unavailable
    // for its project without enumerating every affected domain. Revisit that same
    // scope on both appearance and removal, including consumers previously unknown.
    if !unavailable_scopes.is_empty() {
        select_unavailable_scope_owners(
            inventory,
            dependencies,
            &unavailable_scopes,
            &unavailable_owners,
            &mut selected,
        );
    }
    let selectors_vec: Vec<_> = selectors.into_iter().collect();
    delta_queries::query_named_domain_owners(
        session,
        &selectors_vec,
        |path, owner, domain, definition| {
            if inventory.contains_key(path.as_str())
                && if definition {
                    dependencies.named_scope_admits(&path, &owner, &domain)
                } else {
                    dependencies.named_scope_admits(&owner, &path, &domain)
                }
            {
                selected.insert(path);
            }
        },
    )?;
    Ok(selected)
}

pub(super) fn persisted_possible_call_owners(
    session: &PipelineDbSession,
    changed_rust_paths: &BTreeSet<String>,
) -> Result<BTreeSet<String>> {
    delta_queries::load_persisted_possible_call_owners(session, changed_rust_paths)
}

pub(super) fn unchanged_trait_dispatch_owners(
    session: &PipelineDbSession,
    implementation_methods: &BTreeSet<String>,
) -> Result<BTreeSet<String>> {
    delta_queries::load_unchanged_trait_dispatch_owners(session, implementation_methods)
}

pub(super) fn contract_mentions_import(
    value: &Value,
    imported_names: &BTreeSet<String>,
    qualified_aliases: &BTreeSet<String>,
) -> bool {
    fn qualified_alias_matches(value: &str, aliases: &BTreeSet<String>) -> bool {
        aliases.iter().any(|alias| {
            value == alias
                || value
                    .strip_prefix(alias)
                    .and_then(|suffix| suffix.strip_prefix('.'))
                    .is_some_and(|member| !member.is_empty())
        })
    }

    match value {
        Value::String(value) => {
            imported_names.contains(value) || qualified_alias_matches(value, qualified_aliases)
        }
        Value::Array(values) => values
            .iter()
            .any(|value| contract_mentions_import(value, imported_names, qualified_aliases)),
        Value::Object(values) => {
            if values
                .get("kind")
                .and_then(Value::as_str)
                .is_some_and(|kind| kind == "unknown")
            {
                return true;
            }
            if values
                .get("kind")
                .and_then(Value::as_str)
                .is_some_and(|kind| kind == "field")
            {
                let Some(receiver) = values.get("receiver").and_then(Value::as_str) else {
                    return true;
                };
                return qualified_alias_matches(receiver, qualified_aliases)
                    || !imported_names.contains(receiver);
            }
            if let Some(opaque_value) = values.get("opaque_value") {
                return opaque_value.is_null()
                    || contract_mentions_import(opaque_value, imported_names, qualified_aliases);
            }
            if values.keys().any(|key| key.starts_with("opaque")) || values.is_empty() {
                return true;
            }
            values
                .values()
                .any(|value| contract_mentions_import(value, imported_names, qualified_aliases))
        }
        _ => false,
    }
}

#[derive(Default)]
pub(super) struct ImportTargetKinds {
    pub(super) module: bool,
    pub(super) non_module: bool,
    pub(super) unknown: bool,
}

struct ProviderImports {
    imported_names: BTreeSet<String>,
    qualified_aliases: BTreeSet<String>,
    imported_modules: BTreeSet<String>,
}

fn collect_provider_imports(
    typed: &TypedFacts,
    module: &crate::models::Node,
    import_edges: &BTreeMap<(usize, String), ImportTargetKinds>,
) -> Option<ProviderImports> {
    let mut imports = ProviderImports {
        imported_names: BTreeSet::new(),
        qualified_aliases: BTreeSet::new(),
        imported_modules: BTreeSet::new(),
    };
    let mut matched_import_edges = BTreeSet::new();
    for reference in typed
        .facts
        .references
        .iter()
        .filter(|reference| reference.kind == "imports" && reference.source == module.id)
    {
        let Some(targets) = import_edges.get(&(reference.line, reference.expression.clone()))
        else {
            continue;
        };
        if targets.unknown || (targets.module && targets.non_module) {
            return None;
        }
        let import_module = reference.module.as_deref()?;
        let alias = reference.alias.as_deref().unwrap_or(&reference.expression);
        imports.imported_names.insert(alias.to_owned());
        let is_typescript_namespace_import =
            reference.expression == "*" && alias != "*" && targets.module && !targets.non_module;
        let is_python_module_import = module.language == crate::models::tags::LanguageId::Python
            && targets.module
            && !targets.non_module;
        if is_typescript_namespace_import || is_python_module_import {
            imports.qualified_aliases.insert(alias.to_owned());
        }
        imports.imported_modules.insert(import_module.to_owned());
        matched_import_edges.insert((reference.line, reference.expression.clone()));
    }
    (matched_import_edges.len() == import_edges.len()).then_some(imports)
}

fn has_exported_provider_contract(
    typed: &TypedFacts,
    module: &crate::models::Node,
    exports: &[Value],
    imports: &ProviderImports,
) -> bool {
    let contracts = linker::model::contracts::Contracts::new_typed(typed);
    for node in typed
        .facts
        .nodes
        .iter()
        .filter(|node| matches!(node.kind.as_str(), "function" | "method"))
    {
        let exported = if module.language == crate::models::tags::LanguageId::Python {
            !node.name.starts_with('_')
        } else {
            exports.iter().any(|export| {
                export["local"].as_str() == Some(node.name.as_str())
                    || export["name"].as_str() == Some(node.name.as_str())
            })
        };
        if !exported {
            continue;
        }
        let details = contracts.details(node, None);
        let return_contract = &details["value_flow"]["return_contract"];
        if return_contract.is_null()
            || contract_mentions_import(
                return_contract,
                &imports.imported_names,
                &imports.qualified_aliases,
            )
        {
            return true;
        }
    }
    false
}

pub(super) fn module_exposes_provider_contract(
    session: &PipelineDbSession,
    owner: &str,
    upstream: &str,
    facts: &mut BTreeMap<String, TypedFacts>,
    loaded_fact_files: &mut usize,
) -> Result<bool> {
    if !facts.contains_key(owner) {
        let Some(blob) = session.load_local_facts_blob_opt(owner)? else {
            return Ok(true);
        };
        facts.insert(owner.to_owned(), decode_facts(&blob)?);
        *loaded_fact_files += 1;
    }
    let typed = facts.get(owner).expect("module facts were loaded");
    let Some(module) = typed
        .facts
        .nodes
        .iter()
        .find(|node| node.kind == crate::models::tags::NodeKind::Module)
    else {
        return Ok(true);
    };
    let mut import_edges: BTreeMap<(usize, String), ImportTargetKinds> = BTreeMap::new();
    for (line, expression, target_kind) in
        delta_queries::load_import_edges_for_owner_pair(session, owner, upstream)?
    {
        let targets = import_edges.entry((line, expression)).or_default();
        match target_kind.as_str() {
            "module" => targets.module = true,
            "unknown" | "" => targets.unknown = true,
            _ => targets.non_module = true,
        }
    }
    if import_edges.is_empty() {
        return Ok(true);
    }
    let Some(imports) = collect_provider_imports(typed, module, &import_edges) else {
        return Ok(true);
    };
    let Some(exports) = module
        .detail_get(NodeDetailKey::EXPORTS)
        .and_then(Value::as_array)
    else {
        return Ok(true);
    };
    let explicit_reexport = exports.iter().any(|export| {
        let export_module = export["module"].as_str();
        let local = export["local"].as_str();
        export_module.is_some_and(|source| imports.imported_modules.contains(source))
            || (export_module.is_none()
                && local.is_some_and(|local| imports.imported_names.contains(local)))
    });
    if explicit_reexport {
        return Ok(true);
    }
    Ok(has_exported_provider_contract(
        typed, module, exports, &imports,
    ))
}

pub(super) fn resolution_identity_changed_facts(
    old_facts: &TypedFacts,
    facts: &TypedFacts,
) -> Result<bool> {
    let old_contracts = linker::model::contracts::Contracts::new_typed(old_facts);
    let new_contracts = linker::model::contracts::Contracts::new_typed(facts);
    Ok(old_contracts.resolution_digest(&old_facts.facts)?
        != new_contracts.resolution_digest(&facts.facts)?)
}
