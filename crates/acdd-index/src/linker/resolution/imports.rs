use super::context::FileResolver;
use crate::languages::profile::ProfileLinker;
use crate::languages::types::dotted_any;
use crate::languages::{LanguageFamily, LanguageProfile};
use crate::linker::{
    semantic_context,
    traits::{
        import_provider_modules, ImportContext, ImportResolution, LanguageLinker, GENERIC_LINKER,
    },
};
use crate::models::tags::{CoverageStatus, EdgeKind, NodeKind};
use crate::models::{Node, ReceiverHint, Reference};
use acdd_core::contracts::facts::UnresolvedReason;
use std::borrow::Cow;

#[expect(
    clippy::struct_excessive_bools,
    reason = "independent facts about one import reference"
)]
struct ImportItem<'a, 'file, 'norm> {
    r: &'a Reference,
    profile: Option<&'static dyn LanguageProfile>,
    normalized: Option<&'norm crate::languages::ImportPath>,
    symbol: String,
    scope: &'file str,
    modules: Vec<&'a Node>,
    candidates: Vec<&'a Node>,
    imported_targets: Vec<&'a Node>,
    paired_stub: Option<&'a Node>,
    child_module: bool,
    stub_symbol: bool,
    reexport_symbol: bool,
    external: Option<String>,
    is_wildcard: bool,
    is_type_only: bool,
    unproven_guard: bool,
}

fn apply_wildcard_import<'a, 'file>(
    resolver: &mut FileResolver<'a, 'file>,
    language_linker: &dyn LanguageLinker,
    item: &ImportItem<'a, 'file, '_>,
) where
    'a: 'file,
{
    let mut state = resolver.import_scope_state();
    if language_linker.apply_wildcard_import(
        &mut state,
        item.r,
        item.profile,
        item.scope,
        &item.modules,
    ) {
        return;
    }
    let input = resolver.input;
    for &target_module in &item.modules {
        if let Some(module_nodes) = input.by_module.get(target_module.path.as_str()) {
            for n in module_nodes {
                if n.kind != crate::models::tags::NodeKind::Module && !n.name.is_empty() {
                    resolver.record_aliases(item.scope, n.name.as_str(), [*n]);
                }
            }
        }
        inherit_wildcard_external_aliases(resolver, target_module, item);
    }
}

fn inherit_wildcard_external_aliases<'a, 'file>(
    resolver: &mut FileResolver<'a, 'file>,
    target_module: &'a Node,
    item: &ImportItem<'a, 'file, '_>,
) where
    'a: 'file,
{
    let input = resolver.input;
    let Some(target_facts) = input.all.get_facts(&target_module.path) else {
        return;
    };
    for import_ref in target_facts.references.iter().filter(|import| {
        import.kind == EdgeKind::Imports.as_str() && import.source == target_module.id
    }) {
        let Some(name) = import_ref.alias.as_deref().filter(|alias| *alias != "*") else {
            continue;
        };
        let already_bound = resolver.declares_locally(item.scope, name)
            || resolver
                .aliases
                .get(item.scope)
                .is_some_and(|entries| entries.contains_key(name))
            || resolver.references.iter().any(|reference| {
                reference.kind == EdgeKind::Imports.as_str()
                    && reference.source == item.r.source
                    && reference.alias.as_deref() == Some(name)
            });
        if already_bound {
            continue;
        }
        if let Some(target_ext) =
            external_origin_at(input, target_module, name, item.scope, item.r.line, true)
        {
            resolver.record_aliases(item.scope, name, []);
            resolver.record_external_alias(item.scope, name, Some(target_ext));
        }
    }
}

fn external_origin_at<'a>(
    input: &super::ResolutionInput<'a>,
    module: &'a Node,
    name: &str,
    requester_qual: &str,
    line: usize,
    enforce_visibility: bool,
) -> Option<(String, usize)> {
    match input.semantic_context.imported_alias(module, name) {
        Some(semantic_context::Imported::External(origin, _, reference, _)) => {
            if enforce_visibility
                && input
                    .semantic_context
                    .import_state(module.language.as_str())
                    .is_some_and(|state| {
                        !state.external_binding_visible(
                            module,
                            name,
                            requester_qual,
                            reference.source == module.id,
                        )
                    })
            {
                return None;
            }
            Some((dotted_any(origin).into_owned(), line))
        }
        _ => None,
    }
}

fn apply_aliased_import<'a, 'file>(
    resolver: &mut FileResolver<'a, 'file>,
    language_linker: &dyn LanguageLinker,
    item: &mut ImportItem<'a, 'file, '_>,
    alias: &'a str,
) where
    'a: 'file,
{
    let local_declaration = resolver.declares_locally(item.scope, alias);
    let mut targets = if local_declaration {
        Vec::new()
    } else {
        item.candidates.clone()
    };
    let symbol_name = item.symbol.rsplit('.').next().unwrap_or(&item.symbol);
    if targets.is_empty() && !local_declaration {
        inherit_aliased_targets_and_external(resolver, item, symbol_name, alias, &mut targets);
    }
    if targets.is_empty() && !local_declaration {
        let mut state = resolver.import_scope_state();
        language_linker.apply_aliased_external_fallback(
            &mut state,
            item.r,
            item.normalized,
            item.scope,
            alias,
        );
    }
    let alias_taken = resolver
        .aliases
        .get(item.scope)
        .is_some_and(|entries| entries.contains_key(alias));
    if alias_taken {
        if let Some(provenance) = resolver
            .external_aliases
            .get_mut(item.scope)
            .and_then(|entries| entries.get_mut(alias))
        {
            *provenance = None;
        }
    } else if item.external.is_some() && !local_declaration {
        resolver.record_external_alias(item.scope, alias, Some((item.symbol.clone(), item.r.line)));
    }
    if item.is_type_only && !item.unproven_guard {
        resolver.record_type_only_alias(item.scope, alias);
    }
    if !item.unproven_guard {
        resolver.record_aliases(item.scope, alias, targets.iter().copied());
        item.imported_targets = targets;
    }
}

fn inherit_aliased_targets_and_external<'a, 'file>(
    resolver: &mut FileResolver<'a, 'file>,
    item: &ImportItem<'a, 'file, '_>,
    symbol_name: &str,
    alias: &'a str,
    targets: &mut Vec<&'a Node>,
) where
    'a: 'file,
{
    let input = resolver.input;
    let mut inherited_ext = None;
    for target_module in &item.modules {
        let target_scope = target_module.qualname.as_str();
        if let Some(target_alias) = resolver
            .aliases
            .get(target_scope)
            .and_then(|entries| entries.get(symbol_name))
        {
            targets.extend(target_alias.iter().copied());
        }
        if inherited_ext.is_none() {
            inherited_ext = resolver
                .external_aliases
                .get(target_scope)
                .and_then(|entries| entries.get(symbol_name))
                .and_then(Option::as_ref)
                .cloned()
                .or_else(|| {
                    external_origin_at(
                        input,
                        target_module,
                        symbol_name,
                        item.scope,
                        item.r.line,
                        true,
                    )
                });
        }
    }
    if targets.is_empty() && inherited_ext.is_none() {
        inherited_ext = input
            .interner
            .lookup_node(input.by_id, item.r.source.as_str())
            .and_then(|owner| {
                external_origin_at(input, owner, alias, item.scope, item.r.line, false)
            });
    }
    if targets.is_empty() {
        if let Some(target_ext) = inherited_ext {
            resolver.record_external_alias(item.scope, alias, Some(target_ext));
        }
    }
}

fn emit_import_coverage<'a, 'file>(
    resolver: &mut FileResolver<'a, 'file>,
    multi_file_allowed: bool,
    item: &ImportItem<'a, 'file, '_>,
) -> bool
where
    'a: 'file,
{
    let path = resolver.path;
    let r = item.r;
    let resolved = !item.unproven_guard
        && !item.modules.is_empty()
        && ((item.modules.len() == 1
            && (r.alias.is_none()
                || item.is_wildcard
                || item.candidates.len() == 1
                || item.imported_targets.len() == 1))
            || (multi_file_allowed
                && (item.candidates.len() == 1
                    || item.imported_targets.len() == 1
                    || item.is_wildcard
                    || r.alias.is_none()
                    || (item.normalized.is_some_and(|n| !n.symbol_path)
                        && item.candidates.len() == item.modules.len()))));
    let external_alias_origin = r.alias.as_deref().and_then(|a| {
        resolver
            .external_aliases
            .get(item.scope)
            .and_then(|e| e.get(a))
            .and_then(Option::as_ref)
            .map(|(origin, _)| origin.as_str())
    });
    let is_external_alias = external_alias_origin.is_some();
    let status = if item.unproven_guard {
        CoverageStatus::Unresolved.as_str()
    } else if resolved {
        CoverageStatus::Resolved.as_str()
    } else if (!multi_file_allowed && item.modules.len() > 1)
        || item.candidates.len() > 1
        || item.imported_targets.len() > 1
    {
        CoverageStatus::Ambiguous.as_str()
    } else if item.external.is_some() || is_external_alias {
        CoverageStatus::External.as_str()
    } else {
        CoverageStatus::Unresolved.as_str()
    };
    let (reason, evidence) = import_coverage_evidence(item, resolved, external_alias_origin);
    resolver
        .graph
        .reference_coverage_reason(path, r, status, reason, evidence);
    resolved
}

fn import_coverage_evidence(
    item: &ImportItem<'_, '_, '_>,
    resolved: bool,
    external_alias_origin: Option<&str>,
) -> (UnresolvedReason, Cow<'static, str>) {
    let untyped = |evidence: Cow<'static, str>| (UnresolvedReason::Unclassified, evidence);
    if item.unproven_guard {
        (UnresolvedReason::AnalysisGap, item.symbol.to_owned().into())
    } else if item.is_wildcard && resolved {
        untyped(
            format!(
                "wildcard import from {}: imported from {}",
                item.symbol, item.modules[0].path
            )
            .into(),
        )
    } else if item.reexport_symbol {
        untyped(format!("import {}: explicit local package re-export", item.symbol).into())
    } else if item.stub_symbol {
        untyped(
            format!(
                "import {}: declaration from paired type stub; runtime declaration not indexed",
                item.symbol
            )
            .into(),
        )
    } else if let Some(origin) =
        external_alias_origin.filter(|_| item.external.is_none() && !resolved)
    {
        // A workspace re-export of a dependency (`pub(super) use hashbrown::HashMap;`) is a known origin.
        (
            UnresolvedReason::ExternalImportCall,
            origin.to_owned().into(),
        )
    } else if item.external.is_some() || item.modules.is_empty() {
        (
            UnresolvedReason::MissingIndexedImport,
            item.symbol.to_owned().into(),
        )
    } else if item.modules.len() == 1 && item.candidates.is_empty() {
        (
            UnresolvedReason::AliasTargetMissing,
            item.symbol.to_owned().into(),
        )
    } else {
        // Multi-module imports without a unique alias target; the reason applies only when unresolved.
        (UnresolvedReason::AnalysisGap, item.symbol.to_owned().into())
    }
}

fn emit_import_edges<'a, 'file>(
    resolver: &mut FileResolver<'a, 'file>,
    language_linker: &dyn LanguageLinker,
    multi_file_allowed: bool,
    resolved: bool,
    item: &ImportItem<'a, 'file, '_>,
) where
    'a: 'file,
{
    let input = resolver.input;
    let path = resolver.path;
    let r = item.r;
    let import_owner = input
        .interner
        .lookup_node(input.by_id, r.source.as_str())
        .and_then(|owner| {
            language_linker.import_edge_owner(owner, input.by_id, input.interner, path)
        })
        .unwrap_or(r.source.as_str());
    if item.modules.len() == 1 {
        resolver.graph.push_edge(
            path,
            import_owner,
            &item.modules[0].id,
            EdgeKind::Imports,
            r.line,
            r.expression.as_str(),
        );
        if let [declaration] = item.candidates.as_slice() {
            if language_linker.admits_imported_declaration_edge(declaration, item.modules[0]) {
                resolver.graph.push_edge(
                    path,
                    import_owner,
                    &declaration.id,
                    EdgeKind::Imports,
                    r.line,
                    r.expression.as_str(),
                );
            }
        }
    } else if multi_file_allowed && resolved {
        let single_path = match item.candidates.as_slice() {
            [declaration] => Some(declaration.path.as_str()),
            _ => None,
        };
        for target_module in item
            .modules
            .iter()
            .copied()
            .filter(|m| single_path.is_none_or(|p| m.path == p))
        {
            resolver.graph.push_edge(
                path,
                import_owner,
                &target_module.id,
                EdgeKind::Imports,
                r.line,
                r.expression.as_str(),
            );
        }
    }
    if item.modules.len() == 1 || (multi_file_allowed && resolved) {
        emit_secondary_import_edges(resolver, language_linker, import_owner, item);
    }
}

fn emit_secondary_import_edges<'a, 'file>(
    resolver: &mut FileResolver<'a, 'file>,
    language_linker: &dyn LanguageLinker,
    import_owner: &str,
    item: &ImportItem<'a, 'file, '_>,
) where
    'a: 'file,
{
    let path = resolver.path;
    let r = item.r;
    if item.child_module {
        resolver.graph.push_edge(
            path,
            import_owner,
            &item.candidates[0].id,
            EdgeKind::Imports,
            r.line,
            r.expression.as_str(),
        );
    }
    if item.stub_symbol {
        if let Some(stub) = item.paired_stub {
            resolver.graph.push_edge(
                path,
                import_owner,
                &stub.id,
                EdgeKind::Imports,
                r.line,
                r.expression.as_str(),
            );
        }
    }
    if item.reexport_symbol {
        resolver.graph.push_edge(
            path,
            import_owner,
            &item.candidates[0].id,
            EdgeKind::Imports,
            r.line,
            r.expression.as_str(),
        );
    } else if language_linker.emits_single_imported_target_edge()
        && !item.child_module
        && !item.stub_symbol
        && item.imported_targets.len() == 1
    {
        resolver.graph.push_edge(
            path,
            import_owner,
            &item.imported_targets[0].id,
            EdgeKind::Imports,
            r.line,
            r.expression.as_str(),
        );
    }
}

pub(super) fn phase_imports<'a, 'file>(resolver: &mut FileResolver<'a, 'file>)
where
    'a: 'file,
{
    let input = resolver.input;
    let path = resolver.path;
    let facts = resolver.facts;
    let profile = input.profiles.get(path).copied();
    let language_linker = profile.map_or(&GENERIC_LINKER as &dyn LanguageLinker, |p| p.linker());
    let mut lookup_key = String::new();
    let language_package_exports = input
        .package_exports
        .get(profile.map_or("", |profile| profile.id()))
        .expect("package export index exists for every linked language");
    for r in facts
        .references
        .iter()
        .filter(|r| r.kind == EdgeKind::Imports.as_str())
    {
        let callable_path = input.semantic_context.callable_import_path(path, r);
        let normalized = callable_path.as_ref().or_else(|| {
            input
                .normalized_imports
                .get(&(path, r.module.as_deref().unwrap_or(&r.expression)))
                .expect("imports are normalized before parallel resolution")
                .as_ref()
        });
        let mut modules = Vec::new();
        let mut selected_namespace = "";
        if let (Some(profile), Some(normalized)) = (profile, normalized) {
            (modules, selected_namespace) = import_provider_modules(
                path,
                normalized,
                profile.family(),
                input.modules_by_namespace,
            );
        }
        let symbol = normalized
            .as_ref()
            .map_or_else(|| r.expression.clone(), |n| n.namespace.clone());
        let mut candidates = Vec::new();
        let ImportResolution {
            paired_stub,
            child_module,
            stub_symbol,
            reexport_symbol,
        } = language_linker.resolve_import(&mut ImportContext {
            path,
            interner: input.interner,
            dependencies: input.dependency_registry,
            reference: r,
            language_state: input
                .semantic_context
                .import_state(profile.map_or("", LanguageProfile::id)),
            normalized,
            selected_namespace,
            family: profile.map_or(LanguageFamily(""), |profile| profile.family()),
            modules: &mut modules,
            candidates: &mut candidates,
            modules_by_namespace: input.modules_by_namespace,
            by_module: input.by_module,
            by_qual: input.by_qual,
            package_exports: language_package_exports,
            lookup_key: &mut lookup_key,
        });
        candidates.sort_by(|a, b| a.id.cmp(&b.id));
        candidates.dedup_by_key(|n| &n.id);
        candidates.retain(|n| n.kind != NodeKind::Impl);
        crate::linker::traits::filter_stubs_and_overloads(&mut candidates);
        let external = if modules.is_empty() && normalized.as_ref().is_some_and(|n| !n.relative) {
            profile.and_then(|p| {
                input.dependency_registry.classification_for_path(
                    p,
                    r.module.as_deref().unwrap_or(&r.expression),
                    path,
                )
            })
        } else {
            None
        };
        let scope = input
            .interner
            .lookup_node(input.by_id, r.source.as_str())
            .map_or(resolver.file_module, |n| n.qualname.as_str());
        let is_wildcard = r.alias.as_deref() == Some("*")
            || (r.expression == "*" && r.alias.is_none())
            || r.module
                .as_deref()
                .is_some_and(|m| m.ends_with(".*") || m.ends_with("::*"));
        let export_type_only = modules.first().is_some_and(|m| {
            m.detail_entry(crate::models::details::NodeDetailKey::EXPORTS)
                .as_array()
                .is_some_and(|bindings| {
                    bindings.iter().any(|b| {
                        b["name"].as_str() == Some(r.expression.as_str()) && b["type_only"] == true
                    })
                })
        });
        let is_type_only = matches!(r.receiver_hint.as_ref(), Some(ReceiverHint::TypeOnlyImport))
            || export_type_only;
        let unproven_guard = is_type_only
            && profile.is_some_and(|profile| {
                language_linker.type_only_import_is_unproven(
                    profile,
                    path,
                    facts,
                    input.semantic_context,
                )
            });
        let mut item = ImportItem {
            r,
            profile,
            normalized,
            symbol,
            scope,
            modules,
            candidates,
            imported_targets: Vec::new(),
            paired_stub,
            child_module,
            stub_symbol,
            reexport_symbol,
            external,
            is_wildcard,
            is_type_only,
            unproven_guard,
        };
        if item.is_wildcard {
            apply_wildcard_import(resolver, language_linker, &item);
        } else if let Some(alias) = r.alias.as_deref() {
            apply_aliased_import(resolver, language_linker, &mut item, alias);
        }
        let multi_file_allowed = language_linker.allows_multi_file_modules();
        let resolved = emit_import_coverage(resolver, multi_file_allowed, &item);
        emit_import_edges(
            resolver,
            language_linker,
            multi_file_allowed,
            resolved,
            &item,
        );
    }
    let mut state = resolver.import_scope_state();
    language_linker.apply_module_star_reexports(&mut state);
}
