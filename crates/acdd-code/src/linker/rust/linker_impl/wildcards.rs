//! Glob (`*`) import expansion for Rust parent, scope, and module re-export bindings.

use crate::languages::{profile::language_profile::LanguageProfile, types as languages};
use crate::models::{tags::LanguageId, Node};

#[cfg(feature = "lang-rust")]
pub(super) fn apply_rust_parent_wildcard<'a, 'file>(
    state: &mut crate::linker::profile::traits::ImportScopeState<'a, '_, 'file>,
    r: &crate::models::Reference,
    profile: Option<&dyn LanguageProfile>,
    scope: &'file str,
    target_module: &'a Node,
) where
    'a: 'file,
{
    let input = state.input;
    let path = state.path;
    let file_module = state.file_module;
    let Some(target_facts) = input.all.get_facts(&target_module.path) else {
        return;
    };
    let workspace = languages::workspace_path(path).0;
    for parent_import in target_facts.references.iter().filter(|import| {
        import.kind == "imports"
            && import.source == target_module.id
            && import.alias.as_deref().is_some_and(|alias| alias != "*")
    }) {
        let module = parent_import
            .module
            .as_deref()
            .unwrap_or(&parent_import.expression);
        let Some(provider) = input
            .normalized_imports
            .get(&(target_module.path.as_str(), module))
            .and_then(Option::as_ref)
        else {
            continue;
        };
        let alias = parent_import.alias.as_deref().unwrap_or_default();
        if input
            .interner
            .lookup_node(input.by_id, r.source.as_str())
            .is_some_and(|owner| owner.kind != crate::models::tags::NodeKind::Module)
            && (state.references.iter().any(|reference| {
                reference.kind == "imports"
                    && reference.source == r.source
                    && reference.alias.as_deref() == Some(alias)
            }) || input
                .by_qual
                .get(crate::linker::model::types::qualified(
                    state.lookup_key,
                    scope,
                    alias,
                ))
                .is_some_and(|nodes| nodes.iter().any(|node| node.path == path)))
        {
            continue;
        }
        if target_facts
            .references
            .iter()
            .filter(|import| {
                import.kind == "imports"
                    && import.source == target_module.id
                    && import.alias.as_deref() == Some(alias)
            })
            .count()
            != 1
        {
            continue;
        }
        let mut local_providers: Vec<&Node> = input
            .by_qual
            .get(provider.namespace.as_str())
            .into_iter()
            .flatten()
            .copied()
            .filter(|node| {
                node.language == LanguageId::Rust
                    && languages::workspace_path(&node.path).0 == workspace
            })
            .collect();
        if local_providers.is_empty() {
            if let Some(import_state) = input.semantic_context.import_state("rust") {
                local_providers.extend(
                    import_state
                        .targets(target_module, alias, file_module)
                        .iter()
                        .copied(),
                );
            }
        }
        if !local_providers.is_empty() {
            state
                .aliases
                .entry(scope)
                .or_default()
                .entry(alias)
                .or_default()
                .extend(local_providers);
        } else if !provider.relative
            && !state
                .aliases
                .get(scope)
                .is_some_and(|entries| entries.contains_key(alias))
            && profile
                .and_then(|p| {
                    input.dependency_registry.classification_for_path(
                        p,
                        module,
                        &target_module.path,
                    )
                })
                .is_some()
        {
            state
                .aliases
                .entry(scope)
                .or_default()
                .entry(alias)
                .or_default();
            state
                .external_aliases
                .entry(scope)
                .or_default()
                .insert(alias, Some((provider.namespace.clone(), r.line)));
        }
    }
}

#[cfg(feature = "lang-rust")]
pub(super) fn apply_rust_scope_wildcard_bindings<'a, 'file>(
    state: &mut crate::linker::profile::traits::ImportScopeState<'a, '_, 'file>,
    r: &crate::models::Reference,
    scope: &'file str,
    target_module: &'a Node,
) where
    'a: 'file,
{
    let input = state.input;
    let Some(import_state) = input.semantic_context.import_state("rust") else {
        return;
    };
    for (name, targets) in import_state.visible_bindings(target_module, state.file_module) {
        if state.references.iter().any(|reference| {
            reference.kind == "imports"
                && reference.source == r.source
                && reference.alias.as_deref() == Some(name)
        }) {
            continue;
        }
        if input
            .by_qual
            .get(crate::linker::model::types::qualified(
                state.lookup_key,
                scope,
                name,
            ))
            .is_some_and(|nodes| nodes.iter().any(|node| node.path == state.path))
        {
            state.aliases.entry(scope).or_default().remove(name);
            continue;
        }
        match state.aliases.entry(scope).or_default().entry(name) {
            hashbrown::hash_map::Entry::Vacant(entry) => {
                entry.insert(targets.to_vec());
            }
            hashbrown::hash_map::Entry::Occupied(mut entry) => {
                if entry.get().is_empty() || targets.is_empty() {
                    entry.get_mut().clear();
                } else {
                    entry.get_mut().extend_from_slice(targets);
                    entry.get_mut().sort_by_key(|node| node.id.as_str());
                    entry.get_mut().dedup_by_key(|node| node.id.as_str());
                }
                if !targets.is_empty() {
                    if let Some(origin) = state
                        .external_aliases
                        .get_mut(scope)
                        .and_then(|bindings| bindings.get_mut(name))
                    {
                        *origin = None;
                    }
                }
            }
        }
    }
}

#[cfg(feature = "lang-rust")]
pub(super) fn apply_rust_module_star_reexports<'a, 'file>(
    state: &mut crate::linker::profile::traits::ImportScopeState<'a, '_, 'file>,
) where
    'a: 'file,
{
    let input = state.input;
    let Some(module) = state.facts.nodes.iter().find(|node| {
        node.kind == crate::models::tags::NodeKind::Module && node.language == LanguageId::Rust
    }) else {
        return;
    };
    if state.references.iter().any(|reference| {
        reference.kind == "imports"
            && reference.source == module.id
            && reference.alias.as_deref() == Some("*")
    }) {
        if let Some(import_state) = input.semantic_context.import_state("rust") {
            let bindings = state.aliases.entry(module.qualname.as_str()).or_default();
            for (name, targets) in import_state.visible_bindings(module, &module.qualname) {
                if input
                    .by_qual
                    .get(crate::linker::model::types::qualified(
                        state.lookup_key,
                        &module.qualname,
                        name,
                    ))
                    .is_some_and(|nodes| {
                        nodes.iter().any(|node| {
                            node.path == state.path
                                && node.kind != crate::models::tags::NodeKind::ModuleDeclaration
                        })
                    })
                {
                    bindings.remove(name);
                } else {
                    bindings.insert(name, targets.to_vec());
                }
            }
        }
    }
    apply_rust_module_external_aliases(state, module);
}

#[cfg(feature = "lang-rust")]
fn apply_rust_module_external_aliases<'a, 'file>(
    state: &mut crate::linker::profile::traits::ImportScopeState<'a, '_, 'file>,
    module: &'a Node,
) where
    'a: 'file,
{
    let input = state.input;
    let bindings = state.aliases.entry(module.qualname.as_str()).or_default();
    let Some(imports) = input
        .interner
        .lookup_symbol(&module.id)
        .and_then(|id| input.semantic_context.imports.get(&id))
    else {
        return;
    };
    for imported in imports.values() {
        let crate::linker::semantic_context::Imported::External(origin, position, reference, _) =
            imported
        else {
            continue;
        };
        let Some(name) = reference.alias.as_deref() else {
            continue;
        };
        if bindings.get(name).is_none_or(Vec::is_empty) {
            state
                .external_aliases
                .entry(module.qualname.as_str())
                .or_default()
                .entry(name)
                .or_insert_with(|| Some((origin.replace("::", "."), position.line)));
        }
    }
}
