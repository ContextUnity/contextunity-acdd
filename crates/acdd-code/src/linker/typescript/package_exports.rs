//! TypeScript/JavaScript package-export table: export bindings, star re-exports, and their fixpoint.

pub(super) fn javascript(file: &Facts) -> bool {
    file.nodes
        .iter()
        .any(|node| matches!(node.language.as_str(), "typescript" | "javascript" | "vue"))
}
use crate::languages::{
    programming::typescript::commonjs::normalize_ts_import,
    types::{self as languages, LanguageFamily},
};
use crate::linker::indexing::prefer_runtime_module;
use crate::linker::profile::traits::{
    insert_package_export, package_export, ModulesByNamespace, PackageExports,
};
use crate::models::interner::LinkerInterner;
use crate::models::{Facts, Node};
use hashbrown::{HashMap, HashSet};

fn provider<'a>(path: &str, module: &str, modules: &ModulesByNamespace<'a>) -> Option<&'a Node> {
    let namespace = normalize_ts_import(path, module)?;
    let candidates = modules
        .get(&LanguageFamily("javascript"))?
        .get(&namespace.namespace)?;
    let owner = languages::workspace_path(path).0;
    let mut selected: Vec<_> = candidates
        .iter()
        .copied()
        .filter(|node| languages::workspace_path(&node.path).0 == owner)
        .collect();
    if selected.is_empty() && !namespace.relative {
        selected.clone_from(candidates);
    }
    prefer_runtime_module(&mut selected);
    match selected[..] {
        [node] => Some(node),
        _ => None,
    }
}

/// Runtime modules paired with their declaration files.
fn companion_modules<'a>(modules: &ModulesByNamespace<'a>) -> Vec<(&'a Node, &'a Node)> {
    modules
        .get(&LanguageFamily("javascript"))
        .into_iter()
        .flat_map(HashMap::values)
        .filter(|providers| providers.len() > 1)
        .filter_map(|providers| {
            let mut runtime = providers.clone();
            let declaration = prefer_runtime_module(&mut runtime)?;
            Some((runtime[0], declaration))
        })
        .collect()
}

/// Adds the exports only a declaration file resolves to its runtime module, and reports whether any were
/// added. Bindings the runtime module resolves, re-exports from another module, or stars into keep their
/// owner; `default` stays with the runtime module, whose CommonJS form may not be a named binding.
fn merge_companion_exports<'a>(
    state: &mut PackageExportBuildState<'a>,
    companions: &[(&'a Node, &'a Node)],
    reexported: &HashSet<(&'a str, &'a str)>,
) -> bool {
    let mut changed = false;
    for (runtime, declaration) in companions {
        let declared = state
            .interner
            .lookup_path(&declaration.path)
            .and_then(|path| state.exports.get(&path))
            .cloned()
            .unwrap_or_default();
        let path = state.interner.intern_path(&runtime.path);
        let exports = state.exports.entry(path).or_default();
        for (name_id, node) in declared.into_iter().filter(|(_, node)| node.is_some()) {
            let name = state.interner.resolve_symbol(name_id);
            let binding = (runtime.path.as_str(), name);
            let undeclared = match exports.get(&name_id) {
                None => true,
                Some(None) => state.seen.contains(&binding) && !reexported.contains(&binding),
                Some(Some(_)) => false,
            };
            if name != "default" && undeclared {
                exports.insert(name_id, node);
                changed = true;
            }
        }
    }
    changed
}

pub(super) fn target<'a>(
    exports: &PackageExports<'a>,
    interner: &LinkerInterner<'_>,
    module: &Node,
    name: &str,
) -> Option<&'a Node> {
    package_export(exports, interner, module.path.as_str(), name).flatten()
}

pub(super) fn type_position_kind(kind: &str) -> bool {
    matches!(kind, "type" | "interface" | "class" | "enum")
}

fn propagate_package_export_iterations<'a>(
    interner: &mut LinkerInterner<'a>,
    exports: &mut PackageExports<'a>,
    seen: &HashSet<(&'a str, &'a str)>,
    stars: &[(&'a str, &'a Node)],
    pending: &[(&'a str, &'a str, &'a Node, &'a str, bool)],
) {
    loop {
        let additions = collect_star_additions(interner, exports, seen, stars);
        let mut changed = false;
        for (owner_id, name_id, node) in additions {
            let existing = exports.entry(owner_id).or_default();
            if update_export_entry(existing, name_id, node, true) {
                changed = true;
            }
        }
        for (owner, name, provider, member, type_only) in pending {
            let mut node = target(exports, interner, provider, member);
            if *type_only && node.is_some_and(|n| !type_position_kind(n.kind.as_str())) {
                node = None;
            }
            let (Some(owner_id), Some(name_id)) =
                (interner.lookup_path(owner), interner.lookup_symbol(name))
            else {
                continue;
            };
            let existing = exports.get_mut(&owner_id).expect("export owner exists");
            if update_export_entry(existing, name_id, node, false) {
                changed = true;
            }
        }
        if !changed {
            break;
        }
    }
}

fn collect_star_additions<'a>(
    interner: &LinkerInterner<'a>,
    exports: &PackageExports<'a>,
    seen: &HashSet<(&'a str, &'a str)>,
    stars: &[(&'a str, &'a Node)],
) -> Vec<(
    crate::models::interner::PathId,
    crate::models::interner::SymbolId,
    Option<&'a Node>,
)> {
    let mut additions = HashMap::<
        (
            crate::models::interner::PathId,
            crate::models::interner::SymbolId,
        ),
        Option<&'a Node>,
    >::new();
    for (owner, provider) in stars {
        let (Some(owner_id), Some(provider_path)) = (
            interner.lookup_path(owner),
            interner.lookup_path(&provider.path),
        ) else {
            continue;
        };
        for (&name_id, &node) in exports.get(&provider_path).into_iter().flatten() {
            let name = interner.resolve_symbol(name_id);
            if name == "default" || seen.contains(&(*owner, name)) {
                continue;
            }
            let entry = additions.entry((owner_id, name_id)).or_insert(node);
            if entry.map(|node| node.id.as_str()) != node.map(|node| node.id.as_str()) {
                *entry = None;
            }
        }
    }
    additions
        .into_iter()
        .map(|((owner_id, name_id), node)| (owner_id, name_id, node))
        .collect()
}

fn update_export_entry<'a>(
    existing: &mut HashMap<crate::models::interner::SymbolId, Option<&'a Node>>,
    name_id: crate::models::interner::SymbolId,
    node: Option<&'a Node>,
    insert_missing: bool,
) -> bool {
    let differs = (insert_missing && !existing.contains_key(&name_id))
        || existing
            .get(&name_id)
            .copied()
            .flatten()
            .map(|n| n.id.as_str())
            != node.map(|n| n.id.as_str());
    if differs {
        existing.insert(name_id, node);
    }
    differs
}

struct PackageExportBuildState<'a> {
    interner: LinkerInterner<'a>,
    exports: PackageExports<'a>,
    pending: Vec<(&'a str, &'a str, &'a Node, &'a str, bool)>,
    seen: HashSet<(&'a str, &'a str)>,
    stars: Vec<(&'a str, &'a Node)>,
}

/// Whether writes can replace what `local` exports. A `const` value namespace keeps its
/// binding, so only a member write replaces what it owns.
fn export_replaced<'a>(
    module: &'a Node,
    local: &str,
    by_module: &HashMap<&'a str, Vec<&'a Node>>,
) -> bool {
    let mut rebound = false;
    let mut member_written = false;
    for name in module.rebinding_names() {
        rebound |= name == local;
        member_written |= name
            .strip_prefix(local)
            .is_some_and(|member| member.starts_with('.'));
    }
    if !rebound && !member_written {
        return false;
    }
    resolve_local_export_node(module, local, false, by_module)
        .filter(|node| node.kind == crate::models::tags::NodeKind::Object)
        .map_or(rebound, |_| member_written)
}

fn process_export_binding<'a>(
    state: &mut PackageExportBuildState<'a>,
    file: &'a Facts,
    module: &'a Node,
    binding: &'a serde_json::Value,
    by_module: &HashMap<&'a str, Vec<&'a Node>>,
    resolve_provider: &mut impl FnMut(&'a str, &'a str) -> Option<&'a Node>,
) {
    let path = module.path.as_str();
    if binding["star"] == true {
        if let Some(provider) = binding["module"]
            .as_str()
            .and_then(|source| resolve_provider(path, source))
        {
            state.stars.push((path, provider));
        }
        return;
    }
    let Some(name) = binding["name"].as_str() else {
        return;
    };
    let local = binding["local"].as_str();
    if local.is_some_and(|local| export_replaced(module, local, by_module)) {
        return;
    }
    if !state.seen.insert((path, name)) {
        insert_package_export(&mut state.exports, &mut state.interner, path, name, None);
        state
            .pending
            .retain(|(owner, alias, _, _, _)| *owner != path || *alias != name);
        return;
    }
    let type_only = binding["type_only"] == true;
    let (source, member) = resolve_export_source(file, module, binding, local);
    let owner_path = state.interner.intern_path(path);
    let name_id = state.interner.intern_symbol(name);
    let owner = state.exports.entry(owner_path).or_default();
    owner.insert(name_id, None);
    if let Some(source) = source {
        if let Some(provider) = resolve_provider(path, source) {
            if let Some(member) = member {
                state
                    .pending
                    .push((path, name, provider, member, type_only));
            } else if !type_only || type_position_kind(provider.kind.as_str()) {
                owner.insert(name_id, Some(provider));
            }
        }
    } else if let Some(node) =
        local.and_then(|local| resolve_local_export_node(module, local, type_only, by_module))
    {
        owner.insert(name_id, Some(node));
    }
}

fn resolve_export_source<'a>(
    file: &'a Facts,
    module: &'a Node,
    binding: &'a serde_json::Value,
    local: Option<&'a str>,
) -> (Option<&'a str>, Option<&'a str>) {
    if let Some(source) = binding["module"].as_str() {
        return (Some(source), local);
    }
    let Some(reference) = file.references.iter().find(|reference| {
        reference.kind == "imports"
            && reference.source == module.id
            && reference.alias.as_deref() == local
    }) else {
        return (None, local);
    };
    let source = reference.module.as_deref();
    let member = if reference.expression == "*" || source == Some(reference.expression.as_str()) {
        None
    } else {
        Some(reference.expression.as_str())
    };
    (source, member)
}

fn resolve_local_export_node<'a>(
    module: &Node,
    local: &str,
    type_only: bool,
    by_module: &HashMap<&'a str, Vec<&'a Node>>,
) -> Option<&'a Node> {
    let qualname = format!("{}.{}", module.qualname, local);
    let mut candidates = by_module
        .get(module.path.as_str())
        .into_iter()
        .flatten()
        .copied()
        .filter(|node| {
            node.qualname == qualname
                && if type_only {
                    type_position_kind(node.kind.as_str())
                } else {
                    !matches!(node.kind.as_str(), "type" | "interface")
                }
        });
    let node = candidates.next()?;
    candidates.next().is_none().then_some(node)
}

pub(super) fn package_exports<'a>(
    interner: &mut LinkerInterner<'a>,
    all: impl IntoIterator<Item = &'a Facts>,
    modules: &ModulesByNamespace<'a>,
    by_module: &HashMap<&'a str, Vec<&'a Node>>,
) -> PackageExports<'a> {
    let mut state = PackageExportBuildState {
        interner: std::mem::take(interner),
        exports: PackageExports::new(),
        pending: Vec::new(),
        seen: HashSet::new(),
        stars: Vec::new(),
    };
    let mut providers = HashMap::new();
    let mut resolve_provider = |path: &'a str, source: &'a str| {
        *providers
            .entry((path, source))
            .or_insert_with(|| provider(path, source, modules))
    };
    for file in all.into_iter().filter(|file| javascript(file)) {
        let Some(module) = file
            .nodes
            .iter()
            .find(|node| node.kind == crate::models::tags::NodeKind::Module)
        else {
            continue;
        };
        let Some(bindings) = module
            .detail_entry(crate::models::details::NodeDetailKey::EXPORTS)
            .as_array()
        else {
            continue;
        };
        for binding in bindings {
            process_export_binding(
                &mut state,
                file,
                module,
                binding,
                by_module,
                &mut resolve_provider,
            );
        }
    }
    let companions = companion_modules(modules);
    let reexported = state
        .pending
        .iter()
        .map(|(owner, name, ..)| (*owner, *name))
        .collect();
    loop {
        propagate_package_export_iterations(
            &mut state.interner,
            &mut state.exports,
            &state.seen,
            &state.stars,
            &state.pending,
        );
        if !merge_companion_exports(&mut state, &companions, &reexported) {
            break;
        }
    }
    *interner = state.interner;
    state.exports
}
