use crate::languages;
#[cfg(feature = "lang-rust")]
use crate::languages::ImportPath;
#[cfg(feature = "lang-rust")]
use crate::linker::profile::traits::ModulesByNamespace;
#[cfg(feature = "lang-rust")]
use crate::linker::semantic_context::{Context, Imported};
use crate::models::{Facts, Node, Reference};
#[cfg(feature = "lang-rust")]
use hashbrown::HashMap;
use rayon::prelude::*;

#[cfg(feature = "lang-rust")]
fn rust_crate_root_prefix(path: &str) -> Option<&str> {
    if path.starts_with("src/bin/") || path.contains("/src/bin/") {
        None
    } else if path.starts_with("src/") {
        Some("")
    } else {
        path.split_once("/src/").map(|(prefix, _)| prefix)
    }
}

#[cfg(feature = "lang-rust")]
fn register_rust_crate_anchors<'a>(
    context: &mut Context<'a>,
    rust_modules: &[(&'a Facts, &'a Node)],
) {
    let (module_by_qualname, crate_roots, crate_root_shadowed) =
        collect_crate_root_anchors(rust_modules);
    let zero_pos = crate::semantic::types::primitives::SourcePosition { line: 0, column: 0 };
    for &(facts, module) in rust_modules {
        let Some(module_id) = context.lookup_symbol(&module.id) else {
            continue;
        };
        if let Some(roots) =
            rust_crate_root_prefix(&module.path).and_then(|prefix| crate_root_shadowed.get(prefix))
        {
            for &root_name in roots {
                context.mark_root_shadowed(&module.path, root_name);
            }
        }
        for root_name in ["std", "core", "alloc"] {
            if shadows_root_name(facts, root_name) {
                context.mark_root_shadowed(&module.path, root_name);
            }
        }
        let crate_root = rust_crate_root_prefix(&module.path)
            .and_then(|prefix| crate_roots.get(prefix).copied());
        let super_module = module.qualname.rsplit_once('.').and_then(|(parent, _)| {
            module_by_qualname.get(parent).copied().or_else(|| {
                let prefix = rust_crate_root_prefix(&module.path)?;
                let src_ns = if prefix.is_empty() {
                    "src".to_owned()
                } else {
                    format!("{}.src", prefix.replace('/', "."))
                };
                (parent == src_ns).then_some(crate_root).flatten()
            })
        });
        let anchors = [
            ("self", Some(module)),
            ("crate", crate_root),
            ("super", super_module),
        ]
        .map(|(anchor, target)| {
            target.and_then(|node| context.lookup_symbol(anchor).map(|id| (id, node)))
        });
        let aliases = context.import_aliases_mut(module_id);
        for (anchor_id, target) in anchors.into_iter().flatten() {
            aliases
                .entry(anchor_id)
                .or_insert_with(|| Imported::Nodes(vec![target], zero_pos, false));
        }
    }
}

#[cfg(feature = "lang-rust")]
fn shadows_root_name(facts: &Facts, root_name: &str) -> bool {
    let file_is_test = facts
        .nodes
        .iter()
        .any(|node| node.kind == crate::models::tags::NodeKind::Module && node.is_test);
    facts.nodes.iter().any(|node| {
        (!node.is_test || file_is_test)
            && node.name == root_name
            && matches!(
                node.kind,
                crate::models::tags::NodeKind::Module
                    | crate::models::tags::NodeKind::ModuleDeclaration
            )
    }) || facts.references.iter().any(|reference| {
        reference.kind == "imports"
            && reference.alias.as_deref() == Some(root_name)
            && reference.expression != root_name
    })
}

#[cfg(feature = "lang-rust")]
type CrateRootAnchors<'a> = (
    HashMap<&'a str, &'a Node>,
    HashMap<&'a str, &'a Node>,
    HashMap<&'a str, Vec<&'static str>>,
);

#[cfg(feature = "lang-rust")]
fn collect_crate_root_anchors<'a>(rust_modules: &[(&'a Facts, &'a Node)]) -> CrateRootAnchors<'a> {
    let mut module_by_qualname: HashMap<&'a str, &'a Node> = HashMap::new();
    let mut crate_roots: HashMap<&'a str, &'a Node> = HashMap::new();
    let mut crate_root_shadowed: HashMap<&'a str, Vec<&'static str>> = HashMap::new();
    for &(facts, module) in rust_modules {
        module_by_qualname.insert(module.qualname.as_str(), module);
        let Some(prefix) = rust_crate_root_prefix(&module.path) else {
            continue;
        };
        let is_lib = module.path == "src/lib.rs" || module.path.ends_with("/src/lib.rs");
        let is_main = module.path == "src/main.rs" || module.path.ends_with("/src/main.rs");
        if is_lib {
            crate_roots.insert(prefix, module);
        } else if is_main {
            crate_roots.entry(prefix).or_insert(module);
        } else {
            continue;
        }
        for root_name in ["std", "core", "alloc"] {
            if shadows_root_name(facts, root_name) {
                crate_root_shadowed
                    .entry(prefix)
                    .or_default()
                    .push(root_name);
            }
        }
    }
    (module_by_qualname, crate_roots, crate_root_shadowed)
}

#[cfg(feature = "lang-rust")]
fn has_local_scope_member(
    facts: &Facts,
    scope_qualname: &str,
    name: &str,
    skip_mod_decl: bool,
) -> bool {
    facts.nodes.iter().any(|node| {
        (!skip_mod_decl || node.kind != crate::models::tags::NodeKind::ModuleDeclaration)
            && node
                .qualname
                .rsplit_once('.')
                .is_some_and(|(scope, candidate)| scope == scope_qualname && candidate == name)
    })
}

#[cfg(feature = "lang-rust")]
fn apply_forwarded_module_globs<'a>(
    context: &mut Context<'a>,
    rust_forwarding: &'a (dyn crate::linker::profile::import_context::LanguageImportState + 'a),
    rust_modules: &[(&'a Facts, &'a Node)],
) {
    for &(facts, module) in rust_modules {
        let Some(reference) = facts.references.iter().find(|reference| {
            reference.kind == "imports"
                && reference.source == module.id
                && reference.alias.as_deref() == Some("*")
        }) else {
            continue;
        };
        let glob_position = reference.position();
        let module_id = context
            .lookup_symbol(&module.id)
            .expect("Rust module id is interned");
        for (name, targets) in rust_forwarding.visible_bindings(module, &module.qualname) {
            let Some(name_id) = context.lookup_symbol(name) else {
                continue;
            };
            let aliases = context.import_aliases_mut(module_id);
            if has_local_scope_member(facts, &module.qualname, name, true) {
                aliases.remove(&name_id);
                continue;
            }
            if targets.is_empty() && matches!(aliases.get(&name_id), Some(Imported::External(..))) {
                continue;
            }
            let position = match aliases.get(&name_id) {
                Some(Imported::Nodes(_, position, _)) => *position,
                _ => glob_position,
            };
            aliases.insert(
                name_id,
                if targets.is_empty() {
                    Imported::Unknown
                } else {
                    Imported::Nodes(targets.to_vec(), position, false)
                },
            );
        }
    }
}

#[cfg(feature = "lang-rust")]
fn insert_nested_glob_binding<'a>(
    aliases: &mut HashMap<crate::models::interner::SymbolId, Imported<'a>>,
    name_id: crate::models::interner::SymbolId,
    targets: &[&'a Node],
    position: crate::semantic::types::primitives::SourcePosition,
) {
    match aliases.entry(name_id) {
        hashbrown::hash_map::Entry::Vacant(entry) => {
            entry.insert(if targets.is_empty() {
                Imported::Unknown
            } else {
                Imported::Nodes(targets.to_vec(), position, false)
            });
        }
        hashbrown::hash_map::Entry::Occupied(mut entry) => {
            if let Imported::Nodes(nodes, _, _) = entry.get_mut() {
                if targets.is_empty() {
                    entry.insert(Imported::Unknown);
                } else {
                    nodes.extend_from_slice(targets);
                    nodes.sort_by_key(|node| node.id.as_str());
                    nodes.dedup_by_key(|node| node.id.as_str());
                }
            } else {
                entry.insert(Imported::Unknown);
            }
        }
    }
}

#[cfg(feature = "lang-rust")]
fn resolve_single_glob_provider<'a>(
    imports: &RustGlobImports<'a, '_>,
    module: &Node,
    reference: &crate::models::Reference,
) -> Option<(&'a Node, String)> {
    let raw = reference.module.as_deref().unwrap_or(&reference.expression);
    let normalized = imports
        .normalized_imports
        .get(&(module.path.as_str(), raw))
        .and_then(Option::as_ref)?;
    let providers = super::forwarding::modules_at_import(
        imports.modules,
        languages::LanguageFamily("rust"),
        normalized,
        languages::workspace_path(&module.path).0,
        |namespace| {
            imports
                .rust_forwarding
                .module_path_visible(namespace, &module.qualname)
        },
    );
    let [(provider, tail)] = providers.as_slice() else {
        return None;
    };
    let (prefix, resolved_tail) = if reference.alias.as_deref() == Some("*") {
        let Some(prefix) = tail
            .strip_suffix(".*")
            .or_else(|| (!matches!(tail.as_str(), "" | "*")).then_some(tail.as_str()))
        else {
            return Some((*provider, tail.clone()));
        };
        (prefix, "*")
    } else if let Some((prefix, last)) = tail.rsplit_once('.') {
        (prefix, last)
    } else {
        return Some((*provider, tail.clone()));
    };
    let mods: Vec<_> = imports
        .rust_forwarding
        .resolve_path(provider, prefix, &module.qualname, None)
        .into_iter()
        .filter(|node| super::forwarding::is_module_scope(node))
        .collect();
    match mods.as_slice() {
        [target_mod] => Some((*target_mod, resolved_tail.to_owned())),
        _ => None,
    }
}

#[cfg(feature = "lang-rust")]
fn apply_nested_use_globs<'a>(context: &mut Context<'a>, imports: &RustGlobImports<'a, '_>) {
    for &(facts, module) in imports.rust_modules {
        for reference in facts.references.iter().filter(|reference| {
            reference.kind == "imports"
                && reference.source != module.id
                && reference.alias.as_deref() == Some("*")
        }) {
            let Some(owner) = context
                .lookup_symbol(&reference.source)
                .and_then(|id| imports.by_id.get(&id).copied())
            else {
                continue;
            };
            let Some((provider, tail)) = resolve_single_glob_provider(imports, module, reference)
            else {
                continue;
            };
            if !matches!(tail.as_str(), "" | "*") {
                continue;
            }
            let owner_id = context
                .lookup_symbol(&owner.id)
                .expect("Rust import owner id is interned");
            for (name, targets) in imports
                .rust_forwarding
                .visible_bindings(provider, &module.qualname)
            {
                if facts.references.iter().any(|candidate| {
                    candidate.kind == "imports"
                        && candidate.source == owner.id
                        && candidate.alias.as_deref() == Some(name)
                }) {
                    continue;
                }
                let Some(name_id) = context.lookup_symbol(name) else {
                    continue;
                };
                let aliases = context.import_aliases_mut(owner_id);
                if has_local_scope_member(facts, &owner.qualname, name, false) {
                    aliases.remove(&name_id);
                    continue;
                }
                insert_nested_glob_binding(aliases, name_id, targets, reference.position());
            }
        }
    }
}

#[cfg(feature = "lang-rust")]
fn apply_registered_cargo_aliases<'a>(context: &mut Context<'a>, all: &'a dyn crate::FactsLookup) {
    let alias_counts = collect_external_alias_counts(all);
    for facts in all.values_facts() {
        for reference in facts.references.iter().filter(|r| r.kind == "imports") {
            let expr = reference.module.as_deref().unwrap_or(&reference.expression);
            let first = expr.split("::").next().unwrap_or(expr);
            let has_local_module = facts.nodes.iter().any(|node| {
                (node.kind == crate::models::tags::NodeKind::Module
                    || node.kind == crate::models::tags::NodeKind::ModuleDeclaration)
                    && (node.name == first
                        || node
                            .qualname
                            .rsplit_once('.')
                            .is_some_and(|(_, n)| n == first))
            });
            if !has_local_module && super::forwarding::is_registered_cargo_crate(first) {
                register_cargo_import_aliases(context, reference, expr, &alias_counts);
            }
        }
    }
}

#[cfg(feature = "lang-rust")]
pub(in crate::linker) fn import_globs<'a>(
    context: &mut Context<'a>,
    all: &'a (dyn crate::FactsLookup + Sync),
    by_id: &'a HashMap<crate::models::interner::SymbolId, &'a Node>,
    normalized_imports: &'a HashMap<(&'a str, &'a str), Option<ImportPath>>,
    modules: &'a ModulesByNamespace<'a>,
) {
    let Some(rust_forwarding) = context.import_state("rust") else {
        return;
    };
    let rust_modules: Vec<_> = all
        .values_facts()
        .filter_map(|facts| {
            facts
                .nodes
                .iter()
                .find(|node| {
                    node.kind == crate::models::tags::NodeKind::Module
                        && node.language == crate::models::tags::LanguageId::Rust
                })
                .map(|module| (facts, module))
        })
        .collect();

    register_rust_crate_anchors(context, &rust_modules);
    apply_forwarded_module_globs(context, rust_forwarding, &rust_modules);

    let glob_imports = RustGlobImports {
        all,
        by_id,
        normalized_imports,
        modules,
        rust_forwarding,
        rust_modules: &rust_modules,
    };
    apply_nested_use_globs(context, &glob_imports);
    apply_registered_cargo_aliases(context, all);

    // Carry external provenance through ancestor imports independently of file order.
    // Only ancestor imports can expose private bindings; unrelated glob providers
    // continue to use the public forwarding projection above.
    propagate_ancestor_external_imports(context, &glob_imports);
}

#[cfg(feature = "lang-rust")]
struct RustGlobImports<'a, 'b> {
    all: &'a (dyn crate::FactsLookup + Sync),
    by_id: &'a HashMap<crate::models::interner::SymbolId, &'a Node>,
    normalized_imports: &'a HashMap<(&'a str, &'a str), Option<ImportPath>>,
    modules: &'a ModulesByNamespace<'a>,
    rust_forwarding: &'a (dyn crate::linker::profile::import_context::LanguageImportState + 'a),
    rust_modules: &'b [(&'a Facts, &'a Node)],
}

#[cfg(feature = "lang-rust")]
fn collect_external_alias_counts(
    all: &dyn crate::FactsLookup,
) -> hashbrown::HashMap<(&str, &str), usize> {
    let mut alias_counts = hashbrown::HashMap::new();
    for facts in all.values_facts() {
        for reference in facts.references.iter().filter(|r| r.kind == "imports") {
            let bound_alias = reference
                .alias
                .as_deref()
                .or_else(|| reference.expression.rsplit("::").next());
            if let Some(alias) = bound_alias.filter(|a| *a != "*") {
                *alias_counts
                    .entry((reference.source.as_str(), alias))
                    .or_default() += 1;
            }
        }
    }
    alias_counts
}

#[cfg(feature = "lang-rust")]
fn register_cargo_import_aliases<'a>(
    context: &mut Context<'a>,
    reference: &'a crate::models::Reference,
    expr: &str,
    alias_counts: &hashbrown::HashMap<(&str, &str), usize>,
) {
    let Some(owner_id) = context.lookup_symbol(&reference.source) else {
        return;
    };
    let Some(alias) = reference
        .alias
        .as_deref()
        .or_else(|| reference.expression.rsplit("::").next())
    else {
        return;
    };
    if alias == "*" {
        if expr.trim_end_matches("::*") == "rayon::prelude" {
            if let Some(namespace) = context.lookup_symbol(expr) {
                context.import_aliases_mut(owner_id).insert(
                    namespace,
                    Imported::External(expr.to_owned(), reference.position(), reference, true),
                );
            }
        }
        return;
    }
    if alias_counts
        .get(&(reference.source.as_str(), alias))
        .copied()
        .unwrap_or(0)
        > 1
    {
        return;
    }
    if let Some(alias_id) = context.lookup_symbol(alias) {
        let aliases = context.import_aliases_mut(owner_id);
        if matches!(aliases.get(&alias_id), None | Some(Imported::Unknown)) {
            aliases.insert(
                alias_id,
                Imported::External(expr.to_owned(), reference.position(), reference, true),
            );
        }
    }
}

#[cfg(feature = "lang-rust")]
fn find_owner_module<'a>(context: &Context<'a>, owner: &'a Node) -> Option<&'a Node> {
    let mut scope = owner.qualname.as_str();
    loop {
        if let Some(found) = context
            .nodes_in_path(scope, &owner.path)
            .find(|node| matches!(node.kind.as_str(), "module" | "module_declaration"))
        {
            return Some(found);
        }
        let (parent, _) = scope.rsplit_once('.')?;
        scope = parent;
    }
}

#[cfg(feature = "lang-rust")]
fn has_conflicting_local_binding(
    facts: &Facts,
    module_qualname: &str,
    reference: &crate::models::Reference,
    name: &str,
) -> bool {
    facts.references.iter().any(|candidate| {
        !std::ptr::eq(candidate, reference)
            && candidate.kind == "imports"
            && candidate.source == reference.source
            && candidate.alias.as_deref() == Some(name)
    }) || facts.nodes.iter().any(|node| {
        node.kind != crate::models::tags::NodeKind::ModuleDeclaration
            && node.kind != crate::models::tags::NodeKind::Impl
            && node
                .qualname
                .rsplit_once('.')
                .is_some_and(|(scope, candidate)| scope == module_qualname && candidate == name)
    })
}

#[cfg(feature = "lang-rust")]
type ExternalImportAddition<'a> = (
    crate::models::interner::SymbolId,
    crate::models::interner::SymbolId,
    String,
    crate::semantic::types::primitives::SourcePosition,
    &'a crate::models::Reference,
);

#[cfg(feature = "lang-rust")]
fn collect_super_glob_additions<'a>(
    context: &Context<'a>,
    imports: &RustGlobImports<'a, '_>,
    additions: &mut Vec<ExternalImportAddition<'a>>,
) {
    let files: Vec<_> = imports.all.values_facts().collect();
    additions.par_extend(files.par_iter().flat_map_iter(|&facts| {
        let mut found = Vec::new();
        super_glob_additions(context, imports, facts, &mut found);
        found
    }));
}

#[cfg(feature = "lang-rust")]
fn super_glob_additions<'a>(
    context: &Context<'a>,
    imports: &RustGlobImports<'a, '_>,
    facts: &'a Facts,
    additions: &mut Vec<ExternalImportAddition<'a>>,
) {
    for reference in facts.references.iter().filter(|reference| {
        reference.kind == "imports"
            && reference.alias.as_deref() == Some("*")
            && reference
                .module
                .as_deref()
                .unwrap_or(&reference.expression)
                .trim_end_matches("::*")
                == "super"
    }) {
        let Some(owner_id) = context.lookup_symbol(&reference.source) else {
            continue;
        };
        let Some(owner) = imports.by_id.get(&owner_id) else {
            continue;
        };
        let Some(module) = find_owner_module(context, owner) else {
            continue;
        };
        let namespace = if module.kind == crate::models::tags::NodeKind::Module {
            module
                .qualname
                .strip_suffix(".lib")
                .or_else(|| module.qualname.strip_suffix(".main"))
                .or_else(|| module.qualname.strip_suffix(".mod"))
                .unwrap_or(&module.qualname)
        } else {
            &module.qualname
        };
        let Some((parent, _)) = namespace.rsplit_once('.') else {
            continue;
        };
        let parent_lib = format!("{parent}.lib");
        let parent_main = format!("{parent}.main");
        let parent_mod = format!("{parent}.mod");
        let mut providers: Vec<_> = [
            parent,
            parent_lib.as_str(),
            parent_main.as_str(),
            parent_mod.as_str(),
        ]
        .into_iter()
        .flat_map(|scope| {
            context.nodes_in_path(scope, &owner.path).chain(
                imports
                    .modules
                    .get(&languages::LanguageFamily("rust"))
                    .and_then(|modules| modules.get(scope))
                    .into_iter()
                    .flatten()
                    .copied(),
            )
        })
        .filter(|node| matches!(node.kind.as_str(), "module" | "module_declaration"))
        .collect();
        providers.sort_by_key(|node| node.id.as_str());
        providers.dedup_by_key(|node| node.id.as_str());
        let [provider] = providers.as_slice() else {
            continue;
        };
        let Some(provider_id) = context.lookup_symbol(&provider.id) else {
            continue;
        };
        for (&name, imported) in context.imports.get(&provider_id).into_iter().flatten() {
            let Imported::External(origin, _, original, _) = imported else {
                continue;
            };
            if original.alias.as_deref() == Some("*")
                && origin.trim_end_matches("::*") == "rayon::prelude"
                && !context
                    .imports
                    .get(&owner_id)
                    .is_some_and(|aliases| aliases.contains_key(&name))
            {
                additions.push((
                    owner_id,
                    name,
                    origin.clone(),
                    reference.position(),
                    *original,
                ));
            }
        }
    }
}

#[cfg(feature = "lang-rust")]
fn collect_scoped_reexport_additions<'a>(
    context: &Context<'a>,
    imports: &RustGlobImports<'a, '_>,
    conflicts: &hashbrown::HashSet<(
        crate::models::interner::SymbolId,
        crate::models::interner::SymbolId,
    )>,
    additions: &mut Vec<ExternalImportAddition<'a>>,
) {
    additions.par_extend(
        imports
            .rust_modules
            .par_iter()
            .flat_map_iter(|&(facts, module)| {
                let mut found = Vec::new();
                module_reexport_additions(context, imports, (facts, module), conflicts, &mut found);
                found
            }),
    );
}

#[cfg(feature = "lang-rust")]
fn module_reexport_additions<'a>(
    context: &Context<'a>,
    imports: &RustGlobImports<'a, '_>,
    (facts, module): (&'a Facts, &'a Node),
    conflicts: &hashbrown::HashSet<(
        crate::models::interner::SymbolId,
        crate::models::interner::SymbolId,
    )>,
    additions: &mut Vec<ExternalImportAddition<'a>>,
) {
    for (reference, alias) in facts.references.iter().filter_map(|reference| {
        let alias = reference.alias.as_deref()?;
        (reference.kind == "imports").then_some((reference, alias))
    }) {
        let glob = alias == "*";
        let Some((provider, tail)) = resolve_single_glob_provider(imports, module, reference)
        else {
            continue;
        };
        let whole_module = matches!(tail.as_str(), "" | "*");
        if glob != whole_module || tail.contains('.') {
            continue;
        }
        let (Some(owner_id), Some(provider_id)) = (
            context.lookup_symbol(&reference.source),
            context.lookup_symbol(&provider.id),
        ) else {
            continue;
        };
        let requester_qual = imports
            .by_id
            .get(&owner_id)
            .map_or(module.qualname.as_str(), |owner| owner.qualname.as_str());
        collect_provider_reexport_additions(
            context,
            imports,
            (facts, module, reference, alias, glob),
            (owner_id, provider_id, provider, requester_qual, &tail),
            conflicts,
            additions,
        );
    }
}

#[cfg(feature = "lang-rust")]
fn collect_provider_reexport_additions<'a>(
    context: &Context<'a>,
    imports: &RustGlobImports<'a, '_>,
    (facts, module, reference, alias, glob): (&'a Facts, &'a Node, &'a Reference, &str, bool),
    (owner_id, provider_id, provider, requester_qual, tail): (
        crate::models::interner::SymbolId,
        crate::models::interner::SymbolId,
        &'a Node,
        &str,
        &str,
    ),
    conflicts: &hashbrown::HashSet<(
        crate::models::interner::SymbolId,
        crate::models::interner::SymbolId,
    )>,
    additions: &mut Vec<ExternalImportAddition<'a>>,
) {
    for (&provider_name_id, imported) in context.imports.get(&provider_id).into_iter().flatten() {
        let Imported::External(origin, _, original, _) = imported else {
            continue;
        };
        let provider_name = context.resolve_symbol(provider_name_id);
        if original.alias.as_deref() == Some("*")
            || (!glob && provider_name != tail)
            || !imports.rust_forwarding.external_binding_visible(
                provider,
                provider_name,
                requester_qual,
                original.source == provider.id,
            )
        {
            continue;
        }
        let name = if glob { provider_name } else { alias };
        let Some(name_id) = context.lookup_symbol(name) else {
            continue;
        };
        if conflicts.contains(&(owner_id, name_id))
            || has_conflicting_local_binding(facts, &module.qualname, reference, name)
        {
            continue;
        }
        let existing = context
            .imports
            .get(&owner_id)
            .and_then(|aliases| aliases.get(&name_id));
        if matches!(existing, None | Some(Imported::Unknown))
            || matches!(existing, Some(Imported::External(existing, ..)) if existing != origin)
        {
            let src_ref = if glob { *original } else { reference };
            additions.push((
                owner_id,
                name_id,
                origin.clone(),
                reference.position(),
                src_ref,
            ));
        }
    }
}

#[cfg(feature = "lang-rust")]
fn propagate_ancestor_external_imports<'a>(
    context: &mut Context<'a>,
    imports: &RustGlobImports<'a, '_>,
) {
    let mut conflicts = hashbrown::HashSet::new();
    for _ in 0..64 {
        let mut additions = Vec::new();
        collect_super_glob_additions(context, imports, &mut additions);
        collect_scoped_reexport_additions(context, imports, &conflicts, &mut additions);
        if additions.is_empty() {
            break;
        }
        for (owner, name, origin, position, reference) in additions {
            let aliases = context.import_aliases_mut(owner);
            if matches!(aliases.get(&name), Some(Imported::External(existing, ..)) if existing != &origin)
            {
                conflicts.insert((owner, name));
            }
            if conflicts.contains(&(owner, name)) {
                aliases.insert(name, Imported::Unknown);
            } else {
                aliases.insert(name, Imported::External(origin, position, reference, true));
            }
        }
        for &(owner, name) in &conflicts {
            context
                .import_aliases_mut(owner)
                .insert(name, Imported::Unknown);
        }
    }
}
